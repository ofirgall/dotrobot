//! `dots pull [<source|item>] [--dry-run] [--to <rev>] [--yes] [--commit]`.
//!
//! - **Followed** `[[upstream]]`: move the pinned rev (to the followed ref's head, or `--to`),
//!   re-resolve the repo at the new rev against a *candidate* lock, and stop when that is worse
//!   than today: an override that no longer applies (`stale-override`, whole-object or keyed), a
//!   name collision, a patch that does not apply. Then review only the code that changed since
//!   this machine last accepted it (design D7-D9), confirm, and write `dots.lock` (the
//!   `[[upstream]]` rev and the `[[content]]` rows). Nothing else is written, so reverting the
//!   lock commit undoes the pull.
//! - **Copies** (`[origin]`): a three-way merge per file between the copy's origin rev (base),
//!   the source's new rev (theirs) and the local files (ours), with `git merge-file`. Conflicts
//!   are left as standard markers; `[origin]` moves to the new rev either way (the markers are
//!   the unfinished work, and a later pull must not merge the same change twice).
//! - A source that cannot be reached is reported (`source-unreachable`); others carry on.
//!
//! Nothing from a source runs: trees come from the mirror's object database.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use dots_core::blocks::plural;
use dots_core::{
    Block, Cell, Diagnostic, ExitCode, Lead, Marker, Report, Row, Section, Style, Table, Tone,
};
use dots_engine::{Journal, JournalEntry, RunLock, new_run_id};
use dots_lock::{ContentRow, Lock, UpstreamRow};
use dots_model::{ItemKind, Repo, Upstream};
use dots_review::{Decision, Policy, Review, ReviewRecord, Selection};
use dots_source::{Filter, Resolved, Source, Store, short};
use serde_json::{Value, json};
use toml_edit::{DocumentMut, Item, Table as TomlTable, value};

use crate::app::Context;
use crate::context::{MachineCtx, RepoCtx};
use crate::share::open_store;
use crate::sources::{Copy, Kind, Reach, alias_for, copies_of, copy_source, source_of};

pub struct Args<'a> {
    pub target: Option<&'a str>,
    pub dry_run: bool,
    pub to: Option<&'a str>,
    pub yes: bool,
    /// `--accept-skills`: accept the skills this run shows (and nothing else).
    pub accept_skills: bool,
    pub commit: bool,
}

/// What stops a repo from resolving: the errors of loading it with `lock`, or, when it loads,
/// its stale keyed overrides. The loaded repo comes along when there is one. `sources` and
/// `pull` compare the answer for the current lock with the one for a candidate lock, so a repo
/// that was already broken does not block every pull.
pub fn problems(ctx: &Context, root: &Path, lock: &Lock) -> (Option<RepoCtx>, Vec<Diagnostic>) {
    match crate::context::load_repo_with(
        ctx,
        Some(root),
        &crate::context::Candidate {
            lock: Some(lock.clone()),
            ..Default::default()
        },
    ) {
        Err((errors, _)) => (None, errors),
        Ok(rc) => {
            let mut stale = rc
                .repo
                .effective
                .as_ref()
                .map(|i| i.lint().0)
                .unwrap_or_default();
            // A patch layer on followed content that no longer applies (no fuzz, never partial), or
            // a frontmatter edit that removes what is no longer there.
            let followed: Vec<String> = rc
                .repo
                .packages
                .iter()
                .filter(|(_, p)| p.followed.is_some())
                .map(|(n, _)| n.clone())
                .collect();
            if !followed.is_empty() {
                let none = dots_resolve::Resolution::default();
                let files = crate::files_phase::RepoFiles {
                    dirs: &ctx.dirs,
                    rc: &rc,
                    resolution: &none,
                };
                stale.extend(
                    files
                        .render_failures(&followed, &ctx.dirs)
                        .into_iter()
                        .filter(|d| {
                            matches!(d.code.as_str(), "patch-does-not-apply" | "stale-override")
                        }),
                );
            }
            // An author pin the new content no longer meets (`integrity-mismatch`).
            stale.extend(
                crate::integrity::check_pins(&rc.repo, None)
                    .into_iter()
                    .filter(crate::integrity::Finding::is_mismatch)
                    .map(|f| f.diagnostic()),
            );
            (Some(rc), stale)
        }
    }
}

fn is_new(d: &Diagnostic, baseline: &[Diagnostic]) -> bool {
    !baseline
        .iter()
        .any(|b| b.code == d.code && b.message == d.message)
}

fn write_err(path: &str, detail: &str) -> Diagnostic {
    Diagnostic::from_code("write-failed", &[("path", path), ("detail", detail)])
}

fn confirm(ctx: &Context, question: &str) -> Result<bool, Diagnostic> {
    let interactive = !ctx.opts.no_input
        && !ctx.opts.json
        && std::io::IsTerminal::is_terminal(&std::io::stdin())
        && std::io::IsTerminal::is_terminal(&std::io::stderr());
    if !interactive {
        return Err(Diagnostic::from_code("confirmation-required", &[]));
    }
    eprint!("{question} [y/N] ");
    let mut line = String::new();
    Ok(std::io::stdin().read_line(&mut line).is_ok()
        && matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes"))
}

/// What one `dots pull` may touch.
enum Target {
    Follow(Box<Upstream>),
    Copies(String, Vec<Copy>),
}

pub fn run(ctx: &Context, a: &Args<'_>) -> Report {
    let fail = |errors: Vec<Diagnostic>| Report::failure("pull", ExitCode::Error, errors);
    if a.to.is_some() && a.target.is_none() {
        return fail(vec![Diagnostic::from_code(
            "usage-error",
            &[
                (
                    "detail",
                    "`--to` needs the source or item to move: `dots pull <source> --to <rev>`",
                ),
                ("help", "dots pull --help"),
            ],
        )]);
    }
    let m = match crate::context::load_machine(ctx, None) {
        Ok(m) => m,
        Err(e) => return fail(e),
    };
    if !m.root.join("dots.toml").is_file() {
        let root = m.root.display().to_string();
        return fail(vec![Diagnostic::from_code(
            "not-initialized",
            &[("root", &root)],
        )]);
    }
    let base = match Repo::load(&m.root) {
        Ok(l) => l.value,
        Err(e) => return fail(e.errors),
    };
    let lock = match Lock::load(&crate::lock_cmd::path(&m.root)) {
        Ok(l) => l,
        Err(d) => return fail(vec![d]),
    };
    let store = match open_store(ctx) {
        Ok(s) => s,
        Err(d) => return fail(vec![d]),
    };
    let targets = match select(ctx, a, &m.root, &base, &lock) {
        Ok(t) => t,
        Err(d) => return fail(vec![d]),
    };
    let _run_lock = if a.dry_run {
        None
    } else {
        let _ = ctx.dirs.ensure_all();
        match RunLock::acquire(&ctx.dirs.run_lock()) {
            Ok(l) => Some(l),
            Err(d) => {
                let exit = if d.code == "lock-busy" {
                    ExitCode::LockBusy
                } else {
                    ExitCode::Error
                };
                return Report::failure("pull", exit, vec![d]);
            }
        }
    };

    let mut job = Job {
        ctx,
        a,
        store,
        m,
        lock,
        provider: base.manifest.provider.clone(),
        upstreams: base.manifest.upstream.clone(),
        skills: Vec::new(),
        warnings: Vec::new(),
        errors: Vec::new(),
        sources: Vec::new(),
        blocks: Vec::new(),
        files: Vec::new(),
        pulled: Vec::new(),
    };
    job.warnings.extend(job.m.warnings.clone());
    for t in &targets {
        let step = match t {
            Target::Follow(entry) => job.follow(entry),
            Target::Copies(url, items) => job.copies(url, items),
        };
        if let Err(d) = step {
            // Declined, or nothing to ask on: nothing more is pulled.
            job.errors.push(d);
            break;
        }
    }
    job.finish(targets.is_empty())
}

/// Which sources and copies the target names (all of them when it names none).
fn select(
    ctx: &Context,
    a: &Args<'_>,
    root: &Path,
    base: &Repo,
    lock: &Lock,
) -> Result<Vec<Target>, Diagnostic> {
    let copies = copies_of(root, base);
    let groups = |keep: &dyn Fn(&Copy) -> bool| -> Vec<Target> {
        let mut by: BTreeMap<String, Vec<Copy>> = BTreeMap::new();
        for c in copies.iter().filter(|c| keep(c)) {
            by.entry(c.repo.clone()).or_default().push(c.clone());
        }
        by.into_iter()
            .map(|(url, items)| Target::Copies(url, items))
            .collect()
    };
    let entries = &base.manifest.upstream;
    let Some(t) = a.target else {
        let mut out: Vec<Target> = entries
            .iter()
            .map(|e| Target::Follow(Box::new(e.clone())))
            .collect();
        out.extend(groups(&|_| true));
        return Ok(out);
    };
    // A source: its alias, or its address.
    let wanted = copy_source(ctx, t).ok().map(|s| s.canonical());
    for e in entries {
        if alias_for(ctx, e) == t || wanted.as_deref() == Some(&source_url(ctx, e)) {
            return Ok(vec![Target::Follow(Box::new(e.clone()))]);
        }
    }
    if copies.iter().any(|c| c.repo == t)
        || wanted
            .as_ref()
            .is_some_and(|w| copies.iter().any(|c| &c.repo == w))
    {
        let w = wanted.clone();
        return Ok(groups(&|c| c.repo == t || Some(&c.repo) == w.as_ref()));
    }
    // A copied item: `ghostty`, `pkg:ghostty`, `bundle:cli`.
    let items =
        groups(&|c| c.key == t || c.address() == t || format!("{}:{}", c.kind.noun(), c.key) == t);
    if !items.is_empty() {
        return Ok(items);
    }
    // A followed item: `<alias>:<name>`, or a bare name of the resolved repo.
    if let Some((alias, _)) = t.split_once(':')
        && let Some(e) = entries.iter().find(|e| alias_for(ctx, e) == alias)
    {
        return Ok(vec![Target::Follow(Box::new(e.clone()))]);
    }
    if !entries.is_empty()
        && let (Some(rc), _) = problems(ctx, root, lock)
    {
        let owner = rc
            .repo
            .packages
            .get(t)
            .and_then(|p| p.followed.as_ref())
            .or_else(|| rc.repo.bundles.get(t).and_then(|b| b.followed.as_ref()))
            .map(|f| f.alias.clone());
        if let Some(alias) = owner
            && let Some(e) = entries.iter().find(|e| alias_for(ctx, e) == alias)
        {
            return Ok(vec![Target::Follow(Box::new(e.clone()))]);
        }
    }
    let mut known: Vec<String> = entries.iter().map(|e| alias_for(ctx, e)).collect();
    known.extend(copies.iter().map(|c| c.key.clone()));
    let hint = if known.is_empty() {
        String::new()
    } else {
        format!(" (known: {})", known.join(", "))
    };
    Err(Diagnostic::from_code(
        "pull-target-unknown",
        &[("target", t), ("known", &hint)],
    ))
}

fn source_url(ctx: &Context, e: &Upstream) -> String {
    source_of(ctx, e).map(|s| s.canonical()).unwrap_or_default()
}

struct Job<'a> {
    ctx: &'a Context,
    a: &'a Args<'a>,
    store: Store,
    m: MachineCtx,
    /// The lock as it stands, updated after each followed pull (so the next one is checked
    /// against it).
    lock: Lock,
    /// The `[provider]` table of the user's `dots.toml` (agents it adds).
    provider: BTreeMap<String, Value>,
    /// The user's `[[upstream]]` entries, for finding a copy's skills.
    upstreams: Vec<Upstream>,
    /// The `skills[]` of the `--json`: what each source showed and what became of it.
    skills: Vec<Value>,
    warnings: Vec<Diagnostic>,
    errors: Vec<Diagnostic>,
    sources: Vec<Value>,
    blocks: Vec<Block>,
    /// Repo-relative files this pull wrote.
    files: Vec<String>,
    /// `(label, url, rev)` of what was pulled, for the journal and the commit message.
    pulled: Vec<(String, String, String)>,
}

/// Read the source for a pull: `Ok(resolved)`, or the reason it cannot be (already pushed to
/// `errors`) and `None`.
fn read_source(
    store: &Store,
    source: &Source,
    to: Option<&str>,
    errors: &mut Vec<Diagnostic>,
    warnings: &mut Vec<Diagnostic>,
) -> (Option<Resolved>, &'static str) {
    let (resolved, how, mut w) = crate::sources::reach(store, source, to);
    match (resolved, how) {
        (None, how) => {
            errors.append(&mut w);
            (
                None,
                if how == Reach::NotCached {
                    "not-cached"
                } else {
                    "unreachable"
                },
            )
        }
        (Some(_), Reach::Stale) => {
            // The fetch failed: the cached copy says nothing about what the source has now.
            errors.push(Diagnostic::from_code(
                "source-unreachable",
                &[
                    ("source", &source.to_string()),
                    (
                        "detail",
                        "the fetch failed, so only the copy cached earlier is left",
                    ),
                ],
            ));
            (None, "unreachable")
        }
        (Some(r), _) => {
            warnings.append(&mut w);
            (Some(r), "ok")
        }
    }
}

impl Job<'_> {
    // ------------------------------------------------------------------ follow

    fn follow(&mut self, entry: &Upstream) -> Result<(), Diagnostic> {
        let (ctx, a) = (self.ctx, self.a);
        let alias = alias_for(ctx, entry);
        let pinned = self
            .lock
            .upstream
            .iter()
            .find(|r| r.alias == alias)
            .map(|r| r.rev.clone());
        let mut node = json!({
            "name": alias,
            "mode": "follow",
            "url": entry.url,
            "from": pinned,
            "to": Value::Null,
            "behind": Value::Null,
            "status": "error",
            "items": [],
            "blockers": [],
            "review": Value::Null,
        });
        let source = match source_of(ctx, entry) {
            Ok(s) => s,
            Err(d) => {
                self.errors.push(d);
                self.sources.push(node);
                return Ok(());
            }
        };
        let (resolved, how) = read_source(
            &self.store,
            &source,
            a.to,
            &mut self.errors,
            &mut self.warnings,
        );
        let Some(resolved) = resolved else {
            node["status"] = json!(how);
            self.sources.push(node);
            return Ok(());
        };
        let commit = resolved.commit.clone();
        node["to"] = json!(commit);
        if pinned.as_deref() == Some(commit.as_str()) {
            node["status"] = json!("up-to-date");
            self.sources.push(node);
            return Ok(());
        }
        node["behind"] = json!(
            pinned
                .as_deref()
                .and_then(|p| self.store.count_between(&resolved, p, &commit))
        );

        // A force-push: the pinned commit and the new one are not on one line of history.
        if let Some(p) = pinned.as_deref() {
            let git = self.store.git();
            let mirror = Some(resolved.mirror.as_path());
            let on_line =
                |a: &str, b: &str| git.succeeds(mirror, &["merge-base", "--is-ancestor", a, b]);
            if !on_line(p, &commit) && !on_line(&commit, p) {
                self.warnings.push(Diagnostic::from_code(
                    "upstream-history-rewritten",
                    &[
                        ("alias", &alias),
                        ("pinned", short(p)),
                        ("head", short(&commit)),
                    ],
                ));
            }
        }

        // The repo at the new rev, against what is wrong today.
        let mut candidate = self.lock.clone();
        match candidate.upstream.iter_mut().find(|r| r.alias == alias) {
            Some(r) => r.rev = commit.clone(),
            None => candidate.upstream.push(UpstreamRow {
                alias: alias.clone(),
                rev: commit.clone(),
                extra: Default::default(),
            }),
        }
        let (old_rc, baseline) = problems(ctx, &self.m.root, &self.lock);
        let (rc, found) = problems(ctx, &self.m.root, &candidate);
        let blockers: Vec<Diagnostic> =
            found.into_iter().filter(|d| is_new(d, &baseline)).collect();
        let rc = match rc {
            Some(rc) if blockers.is_empty() => rc,
            _ => {
                let stale = blockers
                    .iter()
                    .filter(|d| d.code == "stale-override")
                    .count();
                let pinned = blockers
                    .iter()
                    .filter(|d| d.code == "integrity-mismatch")
                    .count();
                let detail = if pinned > 0 {
                    format!(
                        "{} no longer {} the content",
                        plural(pinned, "pin", "pins"),
                        if pinned == 1 { "matches" } else { "match" }
                    )
                } else if stale > 0 {
                    format!(
                        "{} no longer {} to anything",
                        plural(stale, "override", "overrides"),
                        if stale == 1 { "applies" } else { "apply" }
                    )
                } else {
                    "the repo does not resolve at that revision".to_string()
                };
                self.errors.push(Diagnostic::from_code(
                    "pull-stopped",
                    &[
                        ("source", &alias),
                        ("rev", short(&commit)),
                        ("detail", &detail),
                    ],
                ));
                node["blockers"] = json!(
                    blockers
                        .iter()
                        .map(|d| json!({ "code": d.code, "message": d.message }))
                        .collect::<Vec<_>>()
                );
                node["status"] = json!("blocked");
                self.errors.extend(blockers);
                self.sources.push(node);
                return Ok(());
            }
        };
        self.warnings.extend(
            rc.m.warnings
                .iter()
                .filter(|w| !self.m.warnings.iter().any(|x| x.message == w.message))
                .cloned(),
        );

        // What moves.
        let followed = followed_items(&rc.repo, &alias);
        let mut rows: Vec<ContentRow> = Vec::new();
        let mut changes: Vec<(ItemKind, String, Kind)> = Vec::new();
        let mut keep: BTreeSet<String> = BTreeSet::new();
        let index = crate::sources::SourceIndex::from_commit(&resolved.mirror, &commit);
        for (kind, name) in &followed {
            let path = index.path(*kind, name);
            let Some(tree) = self.store.tree_id(&resolved, &commit, &path) else {
                // Held through the upstream's own upstream: its lock records it.
                continue;
            };
            let id = crate::sources::content_id(&alias, *kind, name);
            let change = match self.lock.content_for(&id).and_then(|r| r.tree.as_ref()) {
                None => Kind::Added,
                Some(t) if *t == tree => Kind::Same,
                Some(_) => Kind::Changed,
            };
            changes.push((*kind, name.clone(), change));
            keep.insert(id.clone());
            let mut row = ContentRow::new(&id);
            row.rev = Some(commit.clone());
            row.tree = Some(tree);
            rows.push(row);
        }
        // What was unpacked for the new rev must be what the mirror has: the hash of the
        // checkout against the tree id the lock is about to record.
        let row_refs: Vec<&ContentRow> = rows.iter().collect();
        let tampered: Vec<Diagnostic> =
            crate::integrity::check_rows(&ctx.dirs, &alias, &commit, &row_refs, None)
                .into_iter()
                .filter(crate::integrity::Finding::is_mismatch)
                .map(|f| f.diagnostic())
                .collect();
        if !tampered.is_empty() {
            self.errors.push(Diagnostic::from_code(
                "pull-stopped",
                &[
                    ("source", &alias),
                    ("rev", short(&commit)),
                    ("detail", "the unpacked content does not match its hash"),
                ],
            ));
            self.errors.extend(tampered);
            node["status"] = json!("blocked");
            self.sources.push(node);
            return Ok(());
        }
        for row in crate::sources::rows_of(&self.lock, &alias) {
            if !keep.contains(&row.item)
                && let Some((kind, name, _)) = crate::sources::content_item(&row.item, &alias)
            {
                changes.push((kind, name, Kind::Removed));
            }
        }
        node["items"] = json!(
            changes
                .iter()
                .map(|(k, n, c)| json!({ "kind": k.noun(), "name": n, "change": c.word() }))
                .collect::<Vec<_>>()
        );

        // The code that changed since this machine last accepted it.
        let policy = match Policy::from_upstream(entry) {
            Ok(p) => p,
            Err(d) => {
                self.errors.push(d);
                node["status"] = json!("error");
                self.sources.push(node);
                return Ok(());
            }
        };
        let record_path = ctx.dirs.review_record(&alias);
        let record = match ReviewRecord::load(&record_path) {
            Ok(r) => r,
            Err(e) => {
                self.errors.push(write_err("the review record", &e));
                self.sources.push(node);
                return Ok(());
            }
        };
        let raw = match self.store.read_repo(&resolved) {
            Ok(r) => r,
            Err(e) => {
                self.errors.extend(e);
                self.sources.push(node);
                return Ok(());
            }
        };
        let mut selection = Selection::default();
        for (kind, name) in &followed {
            match kind {
                ItemKind::Bundle => selection.bundles.push(name.clone()),
                ItemKind::Package => selection.packages.push(name.clone()),
            }
        }
        let review = crate::review_glue::run(
            &crate::review_glue::Job {
                ctx,
                store: &self.store,
                resolved: &resolved,
                repo: &raw.repo,
                selection: &selection,
                policy,
                facts: &rc.m.facts,
                user_provider: &rc.repo.manifest.provider,
            },
            record.as_ref(),
        )?;
        node["review"] = review.to_json();
        self.warnings.extend(review.warnings.iter().cloned());
        self.blocks.push(follow_block(
            &alias,
            pinned.as_deref(),
            &commit,
            node["behind"].as_u64(),
            &changes,
        ));
        if !review.is_unchanged() || !review.blocked_packages.is_empty() {
            self.blocks.extend(review.blocks());
        }

        // The skills of the new revision against what is in force now: a skill the pull does
        // not touch asks nothing; one it changes shows what changed since it was accepted.
        let resolution = crate::preview::offline_resolution(&rc);
        let prior: Vec<crate::skill_units::SkillUnit> = old_rc
            .as_ref()
            .map(|o| {
                crate::skill_ask::units_of(ctx, o, &crate::preview::offline_resolution(o), None)
            })
            .unwrap_or_default()
            .into_iter()
            .filter(|u| u.alias == alias)
            .collect();
        let mut skills = crate::skill_ask::Question::build(
            &crate::skill_ask::Scope {
                ctx,
                root: &self.m.root,
                rc: &rc,
                resolution: &resolution,
                lock: &self.lock,
                keep: &|u| u.alias == alias,
                prior: Some(&prior),
            },
            None,
        );
        self.blocks.extend(skills.blocks());

        if a.dry_run {
            skills.dry_run = true;
            self.skills
                .extend(skills.to_json().as_array().cloned().unwrap_or_default());
            node["status"] = json!("would-pull");
            self.sources.push(node);
            return Ok(());
        }
        self.authorize(&review, &format!("Pull {alias} to {}?", short(&commit)))?;
        // Then the skills, which `--yes` does not answer. A skill that was accepted and that
        // this pull would change stops the pull; the lock is not touched.
        crate::review_glue::ask_skills(ctx, &mut skills, a.accept_skills);
        self.skills
            .extend(skills.to_json().as_array().cloned().unwrap_or_default());
        let again = format!("dots pull {alias} --dry-run --json");
        if let Some(d) = skills.stop_error(crate::skill_ask::Flow::Pull, &again) {
            return Err(d);
        }
        self.warnings.extend(skills.warnings());

        // Write: dots.lock only.
        self.lock = candidate;
        self.lock
            .content
            .retain(|c| !c.item.starts_with(&format!("{alias}:")));
        for r in rows {
            self.lock.set_content(r);
        }
        // The skills accepted now (the hash that was shown), and the acceptances of skills the
        // source no longer has: chained items have no `[[content]]` row, so they go by item.
        let present: BTreeSet<String> =
            skills.entries.iter().map(|e| e.unit.item.clone()).collect();
        crate::skill_ask::apply_rows(&mut self.lock, &skills, Some((&alias, &present)));
        self.lock.normalize();
        self.lock.save(&crate::lock_cmd::path(&self.m.root))?;
        if let Err(e) = review.accepted_record(record.as_ref()).save(&record_path) {
            self.warnings
                .push(write_err("the review record", &e.to_string()));
        }
        if !self.files.iter().any(|f| f == dots_lock::FILE) {
            self.files.push(dots_lock::FILE.to_string());
        }
        self.pulled
            .push((alias.clone(), source.canonical(), commit.clone()));
        node["status"] = json!("pulled");
        self.sources.push(node);
        Ok(())
    }

    /// The review decision, then (when it did not already settle things) the plain question.
    fn authorize(&self, review: &Review, question: &str) -> Result<(), Diagnostic> {
        match crate::review_glue::decide(self.ctx, review, self.a.yes)? {
            Decision::Declined => Err(dots_review::review_declined(review)),
            Decision::Accepted => Ok(()),
            Decision::NotNeeded => {
                if self.a.yes || confirm(self.ctx, question)? {
                    Ok(())
                } else {
                    Err(Diagnostic::from_code("declined", &[]))
                }
            }
        }
    }

    // ------------------------------------------------------------------ copies

    fn copies(&mut self, url: &str, items: &[Copy]) -> Result<(), Diagnostic> {
        let (ctx, a) = (self.ctx, self.a);
        let mut node = json!({
            "name": url,
            "mode": "copy",
            "url": url,
            "from": Value::Null,
            "to": Value::Null,
            "behind": Value::Null,
            "status": "error",
            "items": [],
            "blockers": [],
            "review": Value::Null,
        });
        let source = match copy_source(ctx, url) {
            Ok(s) => s,
            Err(d) => {
                self.errors.push(d);
                self.sources.push(node);
                return Ok(());
            }
        };
        let (resolved, how) = read_source(
            &self.store,
            &source,
            a.to,
            &mut self.errors,
            &mut self.warnings,
        );
        let Some(resolved) = resolved else {
            node["status"] = json!(how);
            node["items"] = json!(
                items
                    .iter()
                    .map(|c| json!({ "kind": c.kind.noun(), "name": c.key, "status": how }))
                    .collect::<Vec<_>>()
            );
            self.sources.push(node);
            return Ok(());
        };
        let commit = resolved.commit.clone();
        node["to"] = json!(commit);

        // Unpacked trees and raw repos by commit: the base of each item, and theirs.
        let mut trees: BTreeMap<String, (tempfile::TempDir, Resolved)> = BTreeMap::new();
        let mut plans: Vec<ItemPlan> = Vec::new();
        let mut item_json: Vec<Value> = Vec::new();
        for c in items {
            let mut j = json!({
                "kind": c.kind.noun(), "name": c.key, "from": c.rev, "to": commit,
                "status": "up-to-date", "files": { "updated": [], "merged": [], "conflicts": [], "added": [], "removed": [] },
            });
            let Some(new_tree) = self.store.tree_id(&resolved, &commit, &c.origin_path) else {
                j["status"] = json!("removed-upstream");
                self.warnings.push(Diagnostic::from_code(
                    "pull-gone-upstream",
                    &[
                        ("item", &c.address()),
                        ("path", &c.origin_path),
                        ("rev", short(&commit)),
                    ],
                ));
                item_json.push(j);
                continue;
            };
            if new_tree == c.tree {
                item_json.push(j);
                continue;
            }
            // Base: the source as it was when this copy was made.
            let base_resolved = match self.store.resolve(&source, Some(&c.rev)) {
                Ok(r) => r,
                Err(_) => {
                    self.errors.push(Diagnostic::from_code(
                        "pull-base-missing",
                        &[
                            ("item", &c.address()),
                            ("rev", short(&c.rev)),
                            ("source", url),
                        ],
                    ));
                    j["status"] = json!("base-missing");
                    item_json.push(j);
                    continue;
                }
            };
            for r in [&base_resolved, &resolved] {
                if !trees.contains_key(&r.commit) {
                    let dir = tempfile::Builder::new()
                        .prefix("dots-pull-")
                        .tempdir()
                        .map_err(|e| write_err("a temporary directory", &e.to_string()))?;
                    let w = self.store.materialize(r, dir.path(), Filter::All)?;
                    self.warnings.extend(w);
                    trees.insert(r.commit.clone(), (dir, r.clone()));
                }
            }
            let base_files = read_item(&trees[&base_resolved.commit].0, &c.origin_path);
            let their_files = read_item(&trees[&commit].0, &c.origin_path);
            let our_files = read_local(c);
            let git = self.store.git();
            let plan = match merge_item(git, c, base_files, their_files, our_files) {
                Ok(p) => p,
                Err(e) => {
                    self.errors.push(write_err(&c.rel, &e));
                    item_json.push(j);
                    continue;
                }
            };
            j["status"] = json!(if plan.conflicts.is_empty() {
                "merged"
            } else {
                "conflicts"
            });
            j["files"] = json!({
                "updated": plan.updated, "merged": plan.merged, "conflicts": plan.conflicts,
                "added": plan.added, "removed": plan.removed,
            });
            let idx = item_json.len();
            item_json.push(j);
            plans.push(ItemPlan {
                copy: c.clone(),
                plan,
                new_tree,
                base: base_resolved,
                json_at: idx,
            });
        }

        // The code that changed upstream since this copy's origin rev, per item.
        let mut reviews: Vec<Review> = Vec::new();
        for p in &plans {
            if let Some(r) = self.review_copy(&resolved, &p.base, &p.copy) {
                item_json[p.json_at]["review"] = r.to_json();
                reviews.push(r);
            }
        }
        node["items"] = json!(item_json);
        self.blocks.push(copy_block(url, &commit, &plans));
        for r in &reviews {
            if !r.is_unchanged() || !r.blocked_packages.is_empty() {
                self.blocks.extend(r.blocks());
            }
        }
        // A skill the merge would bring or change: a copy is not gated afterwards, so the
        // user accepts it before anything is written.
        let mut skills = match self.copy_skills(&source, &commit, &plans) {
            Ok(q) => q,
            Err(d) => {
                self.errors.push(d);
                node["status"] = json!("blocked");
                self.sources.push(node);
                return Ok(());
            }
        };
        self.blocks.extend(skills.blocks());
        if plans.is_empty() {
            node["status"] = json!(if self.errors.is_empty() {
                "up-to-date"
            } else {
                "error"
            });
            self.sources.push(node);
            return Ok(());
        }
        let conflicted = plans.iter().any(|p| !p.plan.conflicts.is_empty());
        if a.dry_run {
            skills.dry_run = true;
            self.skills
                .extend(skills.to_json().as_array().cloned().unwrap_or_default());
            node["status"] = json!(if conflicted {
                "would-conflict"
            } else {
                "would-pull"
            });
            self.sources.push(node);
            return Ok(());
        }
        for r in &reviews {
            self.authorize(r, &format!("Pull {url} into your copies?"))?;
        }
        if reviews.is_empty() && !a.yes && !confirm(ctx, &format!("Merge {url} into your copies?"))?
        {
            return Err(Diagnostic::from_code("declined", &[]));
        }
        crate::review_glue::ask_skills(ctx, &mut skills, a.accept_skills);
        self.skills
            .extend(skills.to_json().as_array().cloned().unwrap_or_default());
        let again = format!("dots pull {url} --dry-run --json");
        if let Some(d) = skills.stop_error(crate::skill_ask::Flow::Copy, &again) {
            return Err(d);
        }

        // Write every item; an item's failure stops that item only.
        let mut wrote = false;
        for p in &plans {
            match apply_item(&p.copy, &p.plan, url, &commit, &p.new_tree) {
                Ok(()) => {
                    wrote = true;
                    self.files.push(p.copy.rel.clone());
                    if !p.plan.conflicts.is_empty() {
                        self.errors.push(Diagnostic::from_code(
                            "pull-merge-conflicts",
                            &[
                                ("item", &p.copy.address()),
                                ("count", &p.plan.conflicts.len().to_string()),
                                ("files", &p.plan.conflicts.join(", ")),
                            ],
                        ));
                    }
                }
                Err(e) => self.errors.push(write_err(&p.copy.rel, &e)),
            }
        }
        // The review record is per alias; copies have none, so there is nothing to save.
        if wrote {
            self.pulled
                .push((url.to_string(), url.to_string(), commit.clone()));
        }
        node["status"] = json!(if conflicted { "conflicts" } else { "pulled" });
        self.sources.push(node);
        Ok(())
    }

    /// The skills the merge of `plans` brings or changes, found as if each copy were followed
    /// from the source: at the new rev (theirs) against the rev each copy came from (base).
    fn copy_skills(
        &self,
        source: &Source,
        commit: &str,
        plans: &[ItemPlan],
    ) -> Result<crate::skill_ask::Question, Diagnostic> {
        let ctx = self.ctx;
        let blocked = |detail: String| {
            Diagnostic::from_code(
                "pull-stopped",
                &[
                    ("source", &source.canonical()),
                    ("rev", short(commit)),
                    (
                        "detail",
                        &format!("its skills could not be checked: {detail}"),
                    ),
                ],
            )
        };
        let packages: Vec<&ItemPlan> = plans
            .iter()
            .filter(|p| p.copy.kind == ItemKind::Package)
            .collect();
        if packages.is_empty() {
            return Ok(crate::skill_ask::Question::default());
        }
        let first = |e: Vec<Diagnostic>| e.first().map_or(String::new(), |d| d.message.clone());
        // What each copy had at its origin rev.
        let mut by_base: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for p in &packages {
            by_base
                .entry(p.base.commit.clone())
                .or_default()
                .push(p.copy.name().to_string());
        }
        let mut prior = Vec::new();
        for (rev, names) in &by_base {
            let c = crate::skill_ask::followed_as_copy(
                ctx,
                &self.m.root,
                &self.upstreams,
                &self.lock,
                source,
                rev,
                names,
            )
            .map_err(|e| blocked(first(e)))?;
            let res = &c.resolution;
            prior.extend(
                crate::skill_ask::units_of(ctx, &c.rc, res, None)
                    .into_iter()
                    .filter(|u| u.alias == c.alias && names.contains(&u.source_package)),
            );
        }
        let names: Vec<String> = packages.iter().map(|p| p.copy.name().to_string()).collect();
        let c = crate::skill_ask::followed_as_copy(
            ctx,
            &self.m.root,
            &self.upstreams,
            &self.lock,
            source,
            commit,
            &names,
        )
        .map_err(|e| blocked(first(e)))?;
        Ok(crate::skill_ask::Question::build(
            &crate::skill_ask::Scope {
                ctx,
                root: &self.m.root,
                rc: &c.rc,
                resolution: &c.resolution,
                lock: &self.lock,
                keep: &|u| u.alias == c.alias && names.contains(&u.source_package),
                prior: Some(&prior),
            },
            None,
        ))
    }

    /// Review the theirs side of one copy against the code at its origin rev.
    fn review_copy(&self, theirs: &Resolved, base: &Resolved, c: &Copy) -> Option<Review> {
        let mut selection = Selection::default();
        match c.kind {
            ItemKind::Bundle => selection.bundles.push(c.name().to_string()),
            ItemKind::Package => selection.packages.push(c.name().to_string()),
        }
        let run = |resolved: &Resolved, record: Option<&ReviewRecord>| {
            let raw = self.store.read_repo(resolved).ok()?;
            crate::review_glue::run(
                &crate::review_glue::Job {
                    ctx: self.ctx,
                    store: &self.store,
                    resolved,
                    repo: &raw.repo,
                    selection: &selection,
                    policy: Policy::default(),
                    facts: &self.m.facts,
                    user_provider: &self.provider,
                },
                record,
            )
            .ok()
        };
        // What was there when the copy was made counts as reviewed.
        let before = run(base, None).map(|r| r.accepted_record(None));
        run(theirs, before.as_ref())
    }

    // ------------------------------------------------------------------ report

    fn finish(self, nothing_selected: bool) -> Report {
        let pulled = self
            .sources
            .iter()
            .filter(|s| s["status"] == "pulled")
            .count();
        let would = self
            .sources
            .iter()
            .filter(|s| matches!(s["status"].as_str(), Some("would-pull" | "would-conflict")))
            .count();
        let mut commit: Option<String> = None;
        let mut warnings = self.warnings;
        let mut errors = self.errors;
        if !self.a.dry_run && !self.pulled.is_empty() {
            // Unresolved conflict markers are not committed.
            let hold = errors.iter().any(|e| e.code == "pull-merge-conflicts");
            let (c, mut w) =
                journal_and_commit(self.ctx, self.a, &self.m, &self.pulled, &self.files, hold);
            commit = c;
            warnings.append(&mut w);
        }
        let data = json!({
            "dry_run": self.a.dry_run,
            "to": self.a.to,
            "sources": self.sources,
            "skills": self.skills,
            "applied": pulled > 0,
            "files": self.files,
            "commit": commit,
        });
        let mut report = Report::ok("pull", data);
        report.warnings = warnings;
        report.blocks = self.blocks;
        let (tone, text) = if nothing_selected {
            (
                Tone::Muted,
                "Nothing to pull: no source is followed or copied".to_string(),
            )
        } else if self.a.dry_run && would > 0 {
            (
                Tone::Info,
                format!("Would pull {}", plural(would, "source", "sources")),
            )
        } else if pulled > 0 {
            (
                Tone::Ok,
                format!("Pulled {}", plural(pulled, "source", "sources")),
            )
        } else if !errors.is_empty() {
            (Tone::Err, "Nothing was pulled".to_string())
        } else {
            (Tone::Ok, "Everything is up to date".to_string())
        };
        report = report.with_headline(tone, text);
        if self.a.dry_run && would > 0 {
            report.push(Block::Hint(
                "Dry run: nothing was changed. Run without --dry-run to pull.".to_string(),
            ));
        }
        if pulled > 0 {
            report.push(Block::Hint(
                "dots plan   shows what applying the new revisions would do".to_string(),
            ));
        }
        if !errors.is_empty() {
            report.errors = std::mem::take(&mut errors);
            report.exit = ExitCode::Error;
        }
        report
    }
}

/// Journal the pull, and commit what it wrote when `--commit` was passed.
fn journal_and_commit(
    ctx: &Context,
    a: &Args<'_>,
    m: &MachineCtx,
    pulled: &[(String, String, String)],
    files: &[String],
    hold_commit: bool,
) -> (Option<String>, Vec<Diagnostic>) {
    let run_id = new_run_id();
    let meta = dots_engine::JournalMeta {
        host: m.facts.hostname.clone(),
        root: m.ident.name.clone(),
        repo_rev: crate::lock_cmd::repo_rev(&m.root),
        repo_dirty: true,
        upstream_rev: pulled.first().map(|p| short(&p.2).to_string()),
        dots_version: env!("CARGO_PKG_VERSION").into(),
    };
    let journal = Journal::new(&ctx.dirs.journal(), &run_id, meta);
    for (label, _, rev) in pulled {
        let _ = journal.append(&JournalEntry {
            op: "pull".into(),
            pkg: label.clone(),
            provider: None,
            from: None,
            to: Some(format!("{label} @ {}", short(rev))),
            exit: 0,
            dur_ms: 0,
            log: None,
            reason: None,
        });
    }
    let mut warnings = Vec::new();
    let mut commit = None;
    if a.commit && hold_commit {
        warnings.push(Diagnostic::from_code(
            "commit-failed",
            &[(
                "detail",
                "merge conflicts are left to resolve first; nothing was committed",
            )],
        ));
    } else if a.commit {
        let names: Vec<&str> = pulled.iter().map(|p| p.0.as_str()).collect();
        let mut message = format!("dots: pull {}\n\nDots-Op: pull\n", names.join(", "));
        for (_, url, rev) in pulled {
            message.push_str(&format!(
                "Dots-Origin: {url}@{}\n",
                rev.get(..12).unwrap_or(rev)
            ));
        }
        let paths: Vec<&str> = files.iter().map(String::as_str).collect();
        match crate::lock_cmd::commit(&m.root, &paths, &message) {
            Ok(sha) => commit = Some(sha),
            Err(d) => warnings.push(d),
        }
    }
    (commit, warnings)
}

// ------------------------------------------------------------------ followed

/// The items a followed upstream contributes to `repo`, by their name in the upstream.
fn followed_items(repo: &Repo, alias: &str) -> Vec<(ItemKind, String)> {
    let mut out: BTreeSet<(ItemKind, String)> = BTreeSet::new();
    for (key, b) in &repo.bundles {
        if let Some(f) = b.followed.as_ref().filter(|f| f.alias == alias)
            && !key.starts_with("upstream:")
        {
            out.insert((ItemKind::Bundle, f.name.clone()));
        }
    }
    for p in repo.packages.values() {
        if let Some(f) = p.followed.as_ref().filter(|f| f.alias == alias) {
            out.insert((ItemKind::Package, f.name.clone()));
        }
    }
    out.into_iter().collect()
}

fn follow_block(
    alias: &str,
    from: Option<&str>,
    to: &str,
    behind: Option<u64>,
    changes: &[(ItemKind, String, Kind)],
) -> Block {
    let title = format!(
        "{alias}  {} -> {}{}",
        from.map_or("(unpinned)", short),
        short(to),
        behind.map_or(String::new(), |n| format!(
            "  ({})",
            plural(n as usize, "commit", "commits")
        ))
    );
    let mut table = Table::new().styled_column("what", 3, Style::Muted);
    let mut n = 0;
    for (kind, name, change) in changes {
        let marker = match change {
            Kind::Same => continue,
            Kind::Changed => Marker::Change,
            Kind::Added => Marker::Add,
            Kind::Removed => Marker::Remove,
        };
        n += 1;
        table.push(
            Row::new(Lead::Marker(marker), name.clone()).cell(Cell::muted(format!(
                "{} {}",
                kind.noun(),
                change.word()
            ))),
        );
    }
    let mut section = Section::new(&title);
    if n == 0 {
        section = section.block(Block::text("No imported item changed"));
    } else {
        section = section.block(Block::Table(table));
    }
    Block::Section(section)
}

// ------------------------------------------------------------------ copies

/// One file of an item: its bytes and whether it is executable.
pub(crate) type Files = BTreeMap<String, (Vec<u8>, bool)>;

pub(crate) fn read_dir_files(root: &Path, rel: &str, out: &mut Files) {
    let Ok(rd) = std::fs::read_dir(root.join(rel)) else {
        return;
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name == ".git" {
            continue;
        }
        let r = if rel.is_empty() {
            name
        } else {
            format!("{rel}/{name}")
        };
        let Ok(ty) = e.file_type() else { continue };
        if ty.is_dir() {
            read_dir_files(root, &r, out);
        } else if ty.is_file()
            && let Ok(bytes) = std::fs::read(e.path())
        {
            out.insert(r, (bytes, is_exec(&e.path())));
        }
    }
}

#[cfg(unix)]
pub(crate) fn is_exec(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
pub(crate) fn is_exec(_: &Path) -> bool {
    false
}

/// An item of an unpacked source: a package directory (files keyed by relative path) or a
/// bundle file (one entry, keyed `""`).
pub(crate) fn read_item(tree: &tempfile::TempDir, origin_path: &str) -> Files {
    let p = tree.path().join(origin_path);
    let mut out = Files::new();
    if p.is_dir() {
        read_dir_files(&p, "", &mut out);
    } else if let Ok(bytes) = std::fs::read(&p) {
        out.insert(String::new(), (bytes, false));
    }
    out
}

pub(crate) fn read_local(c: &Copy) -> Files {
    let mut out = Files::new();
    if c.kind == ItemKind::Package {
        read_dir_files(&c.path, "", &mut out);
    } else if let Ok(bytes) = std::fs::read(&c.path) {
        out.insert(String::new(), (bytes, false));
    }
    out
}

/// The file that carries `[origin]` (and the renamed `name`).
fn is_main(c: &Copy, rel: &str) -> bool {
    match c.kind {
        ItemKind::Package => rel == "package.toml",
        ItemKind::Bundle => rel.is_empty(),
    }
}

/// The text without the keys dots wrote itself (`origin`, and `name` of a renamed copy), so
/// they take no part in the merge.
fn strip_own_keys(bytes: &[u8], drop_name: bool) -> Vec<u8> {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return bytes.to_vec();
    };
    let Ok(mut doc) = text.parse::<DocumentMut>() else {
        return bytes.to_vec();
    };
    doc.remove("origin");
    if drop_name {
        doc.remove("name");
    }
    doc.to_string().into_bytes()
}

/// Put `[origin]` (and the rename) back into the merged main file. A file with conflict
/// markers is not TOML: the block is appended and the rename left for whoever resolves it.
fn with_origin(
    bytes: &[u8],
    url: &str,
    path: &str,
    rev: &str,
    tree: &str,
    rename: Option<&str>,
) -> Vec<u8> {
    let text = String::from_utf8_lossy(bytes).into_owned();
    let mut origin = TomlTable::new();
    origin.insert("repo", value(url));
    origin.insert("path", value(path));
    origin.insert("rev", value(rev));
    origin.insert("tree", value(tree));
    match text.parse::<DocumentMut>() {
        Ok(mut doc) => {
            if let Some(n) = rename {
                doc.insert("name", value(n));
            }
            doc.remove("origin");
            doc.insert("origin", Item::Table(origin));
            doc.to_string().into_bytes()
        }
        Err(_) => {
            let mut t = text;
            if !t.ends_with('\n') {
                t.push('\n');
            }
            t.push_str(&format!(
                "\n[origin]\nrepo = \"{url}\"\npath = \"{path}\"\nrev = \"{rev}\"\ntree = \"{tree}\"\n"
            ));
            t.into_bytes()
        }
    }
}

struct MergePlan {
    /// The files to write: relative path, bytes, executable. `None` bytes: delete the file.
    writes: Vec<(String, Option<Vec<u8>>, bool)>,
    updated: Vec<String>,
    merged: Vec<String>,
    conflicts: Vec<String>,
    added: Vec<String>,
    removed: Vec<String>,
    /// Is the copy to be renamed in its main file (`name = <key>`)?
    rename: Option<String>,
}

struct ItemPlan {
    copy: Copy,
    plan: MergePlan,
    new_tree: String,
    base: Resolved,
    json_at: usize,
}

/// Three-way merge of one item, file by file, in memory.
fn merge_item(
    git: &dots_source::Git,
    c: &Copy,
    base: Files,
    theirs: Files,
    ours: Files,
) -> Result<MergePlan, String> {
    // A copy renamed with `--as` carries `name = <key>` that the source does not have.
    let rename = (c.kind == ItemKind::Package && c.key != c.name()).then(|| c.key.clone());
    let mut plan = MergePlan {
        writes: Vec::new(),
        updated: Vec::new(),
        merged: Vec::new(),
        conflicts: Vec::new(),
        added: Vec::new(),
        removed: Vec::new(),
        rename: rename.clone(),
    };
    let mut names: BTreeSet<&String> = BTreeSet::new();
    names.extend(base.keys());
    names.extend(theirs.keys());
    names.extend(ours.keys());
    for rel in names {
        let main = is_main(c, rel);
        let renamed = main && rename.is_some();
        let norm = |f: Option<&(Vec<u8>, bool)>| -> Option<Vec<u8>> {
            f.map(|(b, _)| {
                if main {
                    strip_own_keys(b, renamed)
                } else {
                    b.clone()
                }
            })
        };
        let (b, t, o) = (
            norm(base.get(rel)),
            norm(theirs.get(rel)),
            norm(ours.get(rel)),
        );
        let exec = theirs
            .get(rel)
            .map_or_else(|| ours.get(rel).is_some_and(|f| f.1), |f| f.1);
        let shown = if rel.is_empty() {
            c.rel.clone()
        } else {
            rel.clone()
        };
        // What the file should be, and how that came about.
        enum How {
            Keep,
            Updated,
            Added,
            Removed,
            Merged,
            Conflict,
        }
        let (result, how): (Option<Vec<u8>>, How) = if t == b {
            (o.clone(), How::Keep)
        } else if o == b {
            match &t {
                Some(_) if o.is_none() => (t.clone(), How::Added),
                Some(_) => (t.clone(), How::Updated),
                None => (None, How::Removed),
            }
        } else if o == t {
            (o.clone(), How::Keep)
        } else {
            // Both sides changed it, differently.
            match (&o, &t) {
                (Some(ob), Some(tb)) => {
                    let binary = |x: &[u8]| x.contains(&0);
                    let bb = b.clone().unwrap_or_default();
                    if binary(ob) || binary(tb) || binary(&bb) {
                        (o.clone(), How::Conflict)
                    } else {
                        let (bytes, n) = git.merge_file(ob, &bb, tb)?;
                        (
                            Some(bytes),
                            if n == 0 { How::Merged } else { How::Conflict },
                        )
                    }
                }
                // Changed on one side, deleted on the other: keep what is here.
                _ => (o.clone(), How::Conflict),
            }
        };
        match how {
            How::Keep => {}
            How::Updated => plan.updated.push(shown.clone()),
            How::Added => plan.added.push(shown.clone()),
            How::Removed => plan.removed.push(shown.clone()),
            How::Merged => plan.merged.push(shown.clone()),
            How::Conflict => plan.conflicts.push(shown.clone()),
        }
        let original = ours.get(rel).map(|f| f.0.clone());
        // The main file is always written: `apply_item` puts `[origin]` back with the new rev.
        let bytes = result;
        if bytes != original || main {
            plan.writes.push((rel.clone(), bytes, exec));
        }
    }
    Ok(plan)
}

/// Write one item's merged files and move its `[origin]` to the new rev.
fn apply_item(c: &Copy, plan: &MergePlan, url: &str, rev: &str, tree: &str) -> Result<(), String> {
    for (rel, bytes, exec) in &plan.writes {
        let path: PathBuf = if rel.is_empty() {
            c.path.clone()
        } else {
            c.path.join(rel)
        };
        let main = is_main(c, rel);
        let Some(bytes) = bytes else {
            let _ = std::fs::remove_file(&path);
            // An emptied directory goes with its last file.
            let mut dir = path.parent().map(Path::to_path_buf);
            while let Some(d) = dir {
                if d == c.path || std::fs::remove_dir(&d).is_err() {
                    break;
                }
                dir = d.parent().map(Path::to_path_buf);
            }
            continue;
        };
        let bytes = if main {
            with_origin(
                bytes,
                url,
                &c.origin_path,
                rev,
                tree,
                plan.rename.as_deref(),
            )
        } else {
            bytes.clone()
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        if std::fs::read(&path).ok().as_deref() == Some(bytes.as_slice()) {
            continue;
        }
        std::fs::write(&path, &bytes).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        if *exec {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
        }
        #[cfg(not(unix))]
        let _ = exec;
    }
    Ok(())
}

fn copy_block(url: &str, to: &str, plans: &[ItemPlan]) -> Block {
    let mut table = Table::new().styled_column("what", 3, Style::Muted);
    for p in plans {
        let pl = &p.plan;
        let mut parts = Vec::new();
        for (n, word) in [
            (pl.updated.len(), "updated"),
            (pl.added.len(), "added"),
            (pl.removed.len(), "removed"),
            (pl.merged.len(), "merged"),
        ] {
            if n > 0 {
                parts.push(format!("{n} {word}"));
            }
        }
        if !pl.conflicts.is_empty() {
            parts.push(format!("{} conflicting", pl.conflicts.len()));
        }
        let lead = if pl.conflicts.is_empty() {
            Marker::Change
        } else {
            Marker::Blocked
        };
        table.push(
            Row::new(Lead::Marker(lead), p.copy.key.clone()).cell(Cell::muted(parts.join(", "))),
        );
    }
    let title = format!("{url}  -> {}  (copies)", short(to));
    let mut section = Section::new(&title);
    if plans.is_empty() {
        section = section.block(Block::text("No copy changed upstream"));
    } else {
        section = section.block(Block::Table(table));
    }
    Block::Section(section)
}
