//! `dots add bundle|pkg <source>:<name>`: reuse someone else's bundle or package.
//!
//! - **Follow** (the default): an `[[upstream]]` entry in `dots.toml` (`alias`, `url`, `follow`,
//!   `import`, `rename`), the pinned commit in `dots.lock` (`[[upstream]]`, plus one `[[content]]`
//!   row per followed item), and no files copied. The upstream is unpacked under
//!   `<data>/upstreams/<alias>/<rev>/` and joins the resolved set (`upstream.rs`, `Repo::follow`).
//! - **Copy** (`--copy`): the item's directories (and what it needs) are copied into the repo
//!   with `[origin]` (`repo`, `path`, `rev`, `tree`) and nothing refers to the source afterwards.
//!
//! Nothing from the source runs while `add` works out what to add (design D10): the source is
//! read from git objects, the model is loaded from the unpacked files, and scripts are only
//! counted. The code review (`dots-review`, shown in the preview and in `--json` as `review`)
//! comes first; the plain confirmation covers an add with no code to read (`--yes` skips both,
//! `--dry-run` stops before them). The real-machine preview (task 1.4) extends the preview block.

use std::path::{Path, PathBuf};

use dots_core::blocks::plural;
use dots_core::{
    Block, Cell, Diagnostic, ExitCode, Lead, Marker, Report, Row, Section, Style, Table, Tone,
};
use dots_engine::{Journal, JournalEntry, RunLock, new_run_id};
use dots_lock::{ContentRow, Lock, UpstreamRow};
use dots_model::{ItemKind, Repo, Upstream, closure_of};
use dots_review::{Decision, Policy, Review, ReviewRecord, Selection};
use dots_source::{Filter, Resolved, Source, Store, is_item_name, short, split_source_name};
use serde_json::{Value, json};
use toml_edit::{Array, ArrayOfTables, DocumentMut, InlineTable, Item, Table as TomlTable, value};

use crate::app::Context;
use crate::share::{open_store, parse_source};
use crate::upstream::{alias_of, default_alias};

pub struct Args<'a> {
    pub target: &'a [String],
    pub copy: bool,
    pub as_name: Option<&'a str>,
    /// `--category`: the folder a new copy is written under (default `flat`).
    pub category: Option<&'a str>,
    pub no_deps: bool,
    pub dry_run: bool,
    pub yes: bool,
    /// `--accept-skills`: accept the skills this run shows (and nothing else).
    pub accept_skills: bool,
    pub exclude: &'a [String],
    pub commit: bool,
    /// Work on this root instead of the active one (`dots try <pkg> --from <source>` adds to
    /// the trial's worktree).
    pub root: Option<&'a Path>,
}

/// Where a NEW package or bundle is written: `packages/<category|flat>/<name>` or
/// `bundles/<category|flat>/<name>.toml` (repo-relative).
pub fn new_item_path(kind: ItemKind, name: &str, category: Option<&str>) -> String {
    let cat = category.unwrap_or("flat");
    match kind {
        ItemKind::Package => format!("packages/{cat}/{name}"),
        ItemKind::Bundle => format!("bundles/{cat}/{name}.toml"),
    }
}

fn fail(errors: Vec<Diagnostic>) -> Report {
    Report::failure("add", ExitCode::Error, errors)
}

fn usage(detail: &str) -> Report {
    fail(vec![Diagnostic::from_code(
        "usage-error",
        &[("detail", detail), ("help", "dots add --help")],
    )])
}

fn unavailable(option: &str, detail: &str) -> Report {
    fail(vec![Diagnostic::from_code(
        "add-option-unavailable",
        &[("option", option), ("detail", detail)],
    )])
}

/// One item that the add brings in.
struct Added {
    kind: ItemKind,
    /// The name in the source.
    name: String,
    /// The name here (after `--as`/`rename`).
    key: String,
    description: Option<String>,
    explicit: bool,
    scripts: bool,
    hooks: bool,
}

impl Added {
    fn to_json(&self) -> Value {
        json!({
            "kind": self.kind.noun(),
            "name": self.name,
            "as": self.key,
            "description": self.description,
            "explicit": self.explicit,
            "scripts": self.scripts,
            "hooks": self.hooks,
        })
    }
}

/// What a package runs on this machine that a source wrote: a `script` provider, or hooks.
fn code_of(p: &dots_model::Package) -> (bool, bool) {
    let scripts = p.providers.contains_key("script");
    let h = &p.hooks;
    let hooks = h.pre_install.is_some()
        || h.post_install.is_some()
        || h.pre_files.is_some()
        || h.post_files.is_some();
    (scripts, hooks)
}

pub fn run(ctx: &Context, a: &Args<'_>) -> Report {
    let [word, target] = a.target else {
        return usage("`dots add` takes `bundle` or `pkg`, then `<source>:<name>`");
    };
    let kind = match word.as_str() {
        "bundle" => ItemKind::Bundle,
        "pkg" => ItemKind::Package,
        other => {
            return usage(&format!(
                "`{other}` is not a kind: write `dots add bundle ...` or `dots add pkg ...`"
            ));
        }
    };
    let (source_arg, name) = split_source_name(target);
    let Some(name) = name else {
        // `add bundle <name>`: turning on one of your own bundles.
        if kind == ItemKind::Bundle && is_item_name(source_arg) {
            return enable_own(ctx, a, source_arg);
        }
        if kind == ItemKind::Package && is_item_name(source_arg) {
            return usage(
                "`dots add pkg` takes `<source>:<name>`; your own packages come in through a bundle (`dots add bundle <name>`)",
            );
        }
        return usage(&format!(
            "`{source_arg}` has no item name: write `<source>:<name>`, or a bundle name of your own"
        ));
    };
    if a.copy && !a.exclude.is_empty() {
        return unavailable(
            "--exclude",
            "A copy takes whole files: delete the package from the copied bundle instead.",
        );
    }
    if a.no_deps && !a.copy {
        return unavailable(
            "--no-deps",
            "A followed item always brings what it requires; use `--copy --no-deps` to copy without them.",
        );
    }
    if let Some(n) = a.as_name
        && !is_item_name(n)
    {
        return usage(&format!("`{n}` is not a usable name for `--as`"));
    }

    let m = match crate::context::load_machine(ctx, a.root) {
        Ok(m) => m,
        Err(errors) => return fail(errors),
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
    let named = match parse_source(ctx, source_arg) {
        Ok(n) => n,
        Err(d) => return fail(vec![d]),
    };
    let store = match open_store(ctx) {
        Ok(s) => s,
        Err(d) => return fail(vec![d]),
    };
    let job = Job {
        ctx,
        a,
        kind,
        name: name.to_string(),
        source: named.source,
        source_input: source_arg.to_string(),
        store,
        base,
        lock,
        m,
    };
    if a.copy { job.copy() } else { job.follow() }
}

/// Everything one `add` works from.
struct Job<'a> {
    ctx: &'a Context,
    a: &'a Args<'a>,
    kind: ItemKind,
    name: String,
    source: Source,
    source_input: String,
    store: Store,
    base: Repo,
    lock: Lock,
    m: crate::context::MachineCtx,
}

/// `dots add pkg` for a name that is the other kind, or no item at all.
fn kind_error(
    source_label: &str,
    wanted: ItemKind,
    name: &str,
    address: &str,
    has_other: bool,
    candidates: Vec<&str>,
) -> Diagnostic {
    let other = match wanted {
        ItemKind::Bundle => ItemKind::Package,
        ItemKind::Package => ItemKind::Bundle,
    };
    if has_other {
        return Diagnostic::from_code(
            "add-wrong-kind",
            &[
                ("name", name),
                ("actual", other.noun()),
                ("wanted", wanted.noun()),
                ("source", source_label),
                ("actual_word", other.word()),
                ("address", address),
            ],
        );
    }
    let suggestion = dots_facts::suggest(name, candidates)
        .map(|s| format!("; did you mean `{s}`?"))
        .unwrap_or_default();
    Diagnostic::from_code(
        "add-item-not-found",
        &[
            ("source", source_label),
            ("kind", wanted.noun()),
            ("name", name),
            ("suggestion", &suggestion),
        ],
    )
}

/// Ask `question`. With `diffs` (files that would be replaced), `d` shows them all first.
fn confirm(ctx: &Context, question: &str, diffs: Option<&str>) -> Result<bool, Diagnostic> {
    let interactive = !ctx.opts.no_input
        && !ctx.opts.json
        && std::io::IsTerminal::is_terminal(&std::io::stdin())
        && std::io::IsTerminal::is_terminal(&std::io::stderr());
    if !interactive {
        return Err(Diagnostic::from_code("confirmation-required", &[]));
    }
    loop {
        eprint!(
            "{question} [y/N{}] ",
            if diffs.is_some() { "/d" } else { "" }
        );
        let mut line = String::new();
        if std::io::stdin().read_line(&mut line).is_err() {
            return Ok(false);
        }
        match line.trim().to_ascii_lowercase().as_str() {
            "y" | "yes" => return Ok(true),
            "d" if diffs.is_some() => eprintln!("{}", diffs.unwrap_or_default()),
            _ => return Ok(false),
        }
    }
}

fn write_err(path: &str, detail: &str) -> Diagnostic {
    Diagnostic::from_code("write-failed", &[("path", path), ("detail", detail)])
}

impl Job<'_> {
    fn label(&self) -> String {
        self.source.to_string()
    }

    /// `<source as typed>:<name>`, what `dots add` takes.
    fn address(&self) -> String {
        format!("{}:{}", self.source_input, self.name)
    }

    fn source_json(&self, alias: Option<&str>, rev: &str) -> Value {
        json!({
            "input": self.source_input,
            "url": self.source.canonical(),
            "kind": self.source.kind_name(),
            "ref": self.source.git_ref,
            "alias": alias,
            "rev": rev,
        })
    }

    /// Resolve the source (at `pin` when it is already followed), and check it is a dots repo.
    fn resolve(&self, pin: Option<&str>) -> Result<Resolved, Vec<Diagnostic>> {
        let r = self.store.resolve(&self.source, pin).map_err(|d| vec![d])?;
        if !self.store.has_file(&r, "dots.toml") {
            return Err(vec![Diagnostic::from_code(
                "source-not-dots-repo",
                &[("source", &self.label()), ("rev", short(&r.commit))],
            )]);
        }
        Ok(r)
    }

    /// The preview: what is added, and what it runs.
    fn preview(&self, mode: &str, rev: &str, added: &[Added], report: &mut Report) {
        let bundles = added.iter().filter(|i| i.kind == ItemKind::Bundle).count();
        let packages = added.len() - bundles;
        report.push(Block::Context {
            title: format!("dots add {} {}", self.kind.word(), self.address()),
            parts: vec![
                format!("{mode} {} @ {}", self.source.canonical(), short(rev)),
                format!(
                    "{} and {}",
                    plural(bundles, "bundle", "bundles"),
                    plural(packages, "package", "packages")
                ),
            ],
        });
        for (kind, title) in [
            (ItemKind::Bundle, "Bundles"),
            (ItemKind::Package, "Packages"),
        ] {
            let mut table = Table::new().styled_column("what", 3, Style::Muted);
            let mut n = 0;
            for i in added.iter().filter(|i| i.kind == kind) {
                n += 1;
                let mut shown = i.key.clone();
                if i.key != i.name {
                    shown = format!("{} (as {})", i.name, i.key);
                }
                let mut what = i.description.clone().unwrap_or_default();
                let mut code = Vec::new();
                if i.scripts {
                    code.push("script");
                }
                if i.hooks {
                    code.push("hooks");
                }
                if !code.is_empty() {
                    if !what.is_empty() {
                        what.push_str("  ");
                    }
                    what.push_str(&format!("runs code: {}", code.join(", ")));
                }
                table.push(Row::new(Lead::Marker(Marker::Add), shown).cell(Cell::muted(what)));
            }
            if n > 0 {
                report.push(Block::Section(
                    Section::new(title).block(Block::Table(table)),
                ));
            }
        }
    }

    /// Review the code of the item being added, against what this machine reviewed before.
    fn review(
        &self,
        raw: &Repo,
        resolved: &Resolved,
        policy: Policy,
        record: Option<&ReviewRecord>,
    ) -> Result<Review, Vec<Diagnostic>> {
        let mut selection = Selection::default();
        match self.kind {
            ItemKind::Bundle => selection.bundles.push(self.name.clone()),
            ItemKind::Package => selection.packages.push(self.name.clone()),
        }
        crate::review_glue::run(
            &crate::review_glue::Job {
                ctx: self.ctx,
                store: &self.store,
                resolved,
                repo: raw,
                selection: &selection,
                policy,
                facts: &self.m.facts,
                user_provider: &self.base.manifest.provider,
            },
            record,
        )
        .map_err(|d| vec![d])
    }

    /// The review decision, then (when it did not already settle things) the plain question.
    fn authorize(
        &self,
        review: &Review,
        question: &str,
        preview: &crate::preview::Preview,
    ) -> Result<(), Diagnostic> {
        match crate::review_glue::decide(self.ctx, review, self.a.yes)? {
            Decision::Declined => Err(dots_review::review_declined(review)),
            Decision::Accepted => Ok(()),
            Decision::NotNeeded => {
                let diffs = preview.has_replacements().then(|| preview.diff_text());
                if self.a.yes || confirm(self.ctx, question, diffs.as_deref())? {
                    Ok(())
                } else {
                    Err(Diagnostic::from_code("declined", &[]))
                }
            }
        }
    }

    // ------------------------------------------------------------------- follow

    fn follow(self) -> Report {
        let (ctx, a) = (self.ctx, self.a);
        let kind = self.kind;
        let manifest = &self.base.manifest;
        let cwd = std::env::current_dir().unwrap_or_else(|_| ctx.dirs.home.clone());
        let base_paths = dots_source::Base {
            home: &ctx.dirs.home,
            cwd: &cwd,
        };

        // Which `[[upstream]]` this is: the one with this url, else a new one.
        let canonical = self.source.canonical();
        let existing = manifest.upstream.iter().position(|u| {
            Source::parse(&u.url, &base_paths).is_ok_and(|s| s.canonical() == canonical)
        });
        let taken: Vec<String> = manifest
            .upstream
            .iter()
            .map(|u| alias_of(u, &base_paths))
            .collect();
        let (alias, pin) = match existing {
            Some(i) => {
                let u = &manifest.upstream[i];
                let alias = alias_of(u, &base_paths);
                let pin = self
                    .lock
                    .upstream
                    .iter()
                    .find(|r| r.alias == alias)
                    .map(|r| r.rev.clone());
                (alias, pin)
            }
            None => {
                let stem = default_alias(&self.source);
                let mut alias = stem.clone();
                let mut n = 2;
                while taken.contains(&alias) || self.base.bundles.contains_key(&alias) {
                    alias = format!("{stem}-{n}");
                    n += 1;
                }
                (alias, None)
            }
        };

        let resolved = match self.resolve(pin.as_deref()) {
            Ok(r) => r,
            Err(e) => return fail(e),
        };
        let rev = resolved.commit.clone();

        // The candidate state: this upstream pinned, with what it already imports.
        let mut entries: Vec<Upstream> = manifest.upstream.clone();
        if existing.is_none() {
            entries.push(Upstream {
                alias: Some(alias.clone()),
                url: canonical.clone(),
                follow: self.source.git_ref.clone(),
                ..Upstream::default()
            });
        }
        let mut lock = self.lock.clone();
        if !lock.upstream.iter().any(|r| r.alias == alias) {
            lock.upstream.push(UpstreamRow {
                alias: alias.clone(),
                rev: rev.clone(),
                extra: Default::default(),
            });
        }

        // Each upstream resolved on its own, this one included.
        let layers = match crate::upstream::resolve(ctx, &entries, &lock, &self.m.facts) {
            Ok(r) => r,
            Err((errors, _)) => return fail(errors),
        };
        let mut warnings = self.m.warnings.clone();
        warnings.extend(layers.warnings);
        let mut layers = layers.layers;
        let Some(at) = layers.iter().position(|l| l.alias == alias) else {
            return fail(vec![Diagnostic::from_code(
                "upstream-missing",
                &[
                    ("alias", &alias),
                    ("rev", short(&rev)),
                    ("detail", "it did not resolve"),
                ],
            )]);
        };

        // The kind check, on what the upstream offers (its own chain included).
        {
            let up = &layers[at].repo;
            let (has, has_other, candidates): (bool, bool, Vec<&str>) = match kind {
                ItemKind::Bundle => (
                    up.bundles.contains_key(&self.name),
                    up.packages.contains_key(&self.name),
                    up.bundles.keys().map(String::as_str).collect(),
                ),
                ItemKind::Package => (
                    up.packages.contains_key(&self.name),
                    up.bundles.contains_key(&self.name),
                    up.packages.keys().map(String::as_str).collect(),
                ),
            };
            if !has {
                return fail(vec![kind_error(
                    &self.label(),
                    kind,
                    &self.name,
                    &self.address(),
                    has_other,
                    candidates,
                )]);
            }
        }

        // Before and after: the same layers, with this import added.
        let before = match self.base.clone().follow(layers.clone()) {
            Ok(r) => r,
            Err(e) => return fail(e),
        };
        let import = format!("{}:{}", kind.word(), self.name);
        let rename_key = import.clone();
        let already = layers[at].entry.import.contains(&import);
        if !already {
            layers[at].entry.import.push(import.clone());
        }
        if let Some(n) = a.as_name {
            layers[at]
                .entry
                .rename
                .insert(rename_key.clone(), n.to_string());
        }
        let entry_after = layers[at].entry.clone();
        let after = match self.base.clone().follow(layers) {
            Ok(r) => r,
            Err(e) => return fail(e),
        };

        let added = collect_added(&before, &after, &alias, &self.name, kind);
        // `--exclude`: package names of the source (or their local names), kept in the entry.
        let mut exclude_changed = false;
        let mut entry_after = entry_after;
        for e in a.exclude {
            let n = e.strip_prefix("pkg:").unwrap_or(e);
            let hit = added
                .iter()
                .find(|i| i.kind == ItemKind::Package && (i.name == n || i.key == n));
            let Some(hit) = hit else {
                let names: Vec<&str> = added
                    .iter()
                    .filter(|i| i.kind == ItemKind::Package)
                    .map(|i| i.key.as_str())
                    .collect();
                return fail(vec![Diagnostic::from_code(
                    "add-exclude-unknown",
                    &[
                        ("name", n),
                        ("item", &self.address()),
                        ("candidates", &names.join(", ")),
                    ],
                )]);
            };
            if !entry_after.exclude.contains(&hit.name) {
                entry_after.exclude.push(hit.name.clone());
                exclude_changed = true;
            }
        }
        let nothing_new = already && a.as_name.is_none() && !exclude_changed;

        let policy = match Policy::from_upstream(&entry_after) {
            Ok(p) => p,
            Err(d) => return fail(vec![d]),
        };
        let record_path = ctx.dirs.review_record(&alias);
        let record = match ReviewRecord::load(&record_path) {
            Ok(r) => r,
            Err(e) => return fail(vec![write_err("the review record", &e)]),
        };
        let raw = match self.store.read_repo(&resolved) {
            Ok(r) => r,
            Err(e) => return fail(e),
        };
        let review = match self.review(&raw.repo, &resolved, policy, record.as_ref()) {
            Ok(r) => r,
            Err(e) => return fail(e),
        };

        // The real-machine preview: the repo as it would be after this add, on this machine.
        // It also hands back that repo, which the skills question reads its units from.
        let (preview, candidate_repo) = if nothing_new {
            (crate::preview::Preview::default(), None)
        } else {
            let mut cand_entries = entries.clone();
            match cand_entries
                .iter()
                .position(|u| alias_of(u, &base_paths) == alias)
            {
                Some(i) => cand_entries[i] = entry_after.clone(),
                None => cand_entries.push(entry_after.clone()),
            }
            let candidate = crate::context::Candidate {
                upstream: Some(cand_entries),
                lock: Some(lock.clone()),
                ..Default::default()
            };
            let packages = added
                .iter()
                .filter(|i| i.kind == ItemKind::Package)
                .map(|i| i.key.clone())
                .collect();
            match crate::preview::run_full(
                ctx,
                &self.m.root,
                &candidate,
                &crate::preview::Targets::Packages(packages),
            ) {
                Ok((p, rc, res)) => (p, Some((rc, res))),
                Err(e) => return fail(e),
            }
        };

        // The skills this add brings, from that same repo: what the gate will place.
        let mut skills = match &candidate_repo {
            Some((rc, resolution)) => {
                // A package left out with `--exclude` is not placed, so its skills are not asked.
                let keys: Vec<String> = added
                    .iter()
                    .filter(|i| {
                        i.kind == ItemKind::Package && !entry_after.exclude.contains(&i.name)
                    })
                    .map(|i| i.key.clone())
                    .collect();
                crate::skill_ask::Question::build(
                    &crate::skill_ask::Scope {
                        ctx,
                        root: &self.m.root,
                        rc,
                        resolution,
                        lock: &self.lock,
                        keep: &|u| u.alias == alias && keys.contains(&u.package),
                        prior: None,
                    },
                    Some(&keys),
                )
            }
            None => crate::skill_ask::Question::default(),
        };

        let mut report = Report::ok("add", Value::Null);
        self.preview("follow", &rev, &added, &mut report);
        for b in preview.blocks() {
            report.push(b);
        }
        for b in review.blocks() {
            report.push(b);
        }
        for b in skills.blocks() {
            report.push(b);
        }
        let data = |applied: bool, commit: Option<String>, files: &[&str], skills: Value| {
            json!({
                "mode": "follow",
                "kind": kind.noun(),
                "name": self.name,
                "as": a.as_name,
                "source": self.source_json(Some(&alias), &rev),
                "items": added.iter().map(Added::to_json).collect::<Vec<_>>(),
                "counts": counts(&added),
                "dry_run": a.dry_run,
                "applied": applied,
                "files": files,
                "not_copied": Vec::<String>::new(),
                "commit": commit,
                "review": review.to_json(),
                "preview": preview.to_json(),
                "skills": skills,
            })
        };
        report.warnings = warnings;
        report.warnings.extend(preview.warnings.iter().cloned());
        report.warnings.extend(review.warnings.iter().cloned());
        if nothing_new {
            report.data = data(false, None, &[], skills.to_json());
            return report.with_headline(
                Tone::Muted,
                format!("Already following {} {}", kind.noun(), self.address()),
            );
        }
        if a.dry_run {
            skills.dry_run = true;
            report.data = data(false, None, &[], skills.to_json());
            report.push(Block::Hint(
                "Dry run: nothing was changed. Run without --dry-run to add it.".to_string(),
            ));
            return report.with_headline(
                Tone::Info,
                format!("Would follow {} {}", kind.noun(), self.address()),
            );
        }

        if let Err(d) = self.authorize(&review, "Add and follow it?", &preview) {
            return fail(vec![d]);
        }
        // The skills question comes after the one about code and is not answered by `--yes`.
        crate::review_glue::ask_skills(ctx, &mut skills, a.accept_skills);
        report.warnings.extend(skills.warnings());

        // Write: dots.toml, then dots.lock.
        let _ = ctx.dirs.ensure_all();
        let _run_lock = match RunLock::acquire(&ctx.dirs.run_lock()) {
            Ok(l) => l,
            Err(d) => {
                let exit = if d.code == "lock-busy" {
                    ExitCode::LockBusy
                } else {
                    ExitCode::Error
                };
                return Report::failure("add", exit, vec![d]);
            }
        };
        let manifest_path = self.m.root.join("dots.toml");
        let edit = ManifestEdit {
            alias: &alias,
            url: &canonical,
            follow: entry_after.follow.as_deref(),
            import: &import,
            rename: a.as_name.map(|n| (rename_key.as_str(), n)),
            exclude: &entry_after.exclude,
        };
        if let Err(e) = edit_manifest(&manifest_path, &edit) {
            return fail(vec![write_err("dots.toml", &e)]);
        }
        for row in content_rows(&self.store, &resolved, &alias, &after, &added) {
            lock.set_content(row);
        }
        // What was accepted is written with the lock, the hash that was shown.
        crate::skill_ask::apply_rows(&mut lock, &skills, None);
        lock.normalize();
        let lock_path = crate::lock_cmd::path(&self.m.root);
        if let Err(d) = lock.save(&lock_path) {
            return fail(vec![d]);
        }

        // Remember what was reviewed (per machine), now that the add went through.
        if let Err(e) = review.accepted_record(record.as_ref()).save(&record_path) {
            report
                .warnings
                .push(write_err("the review record", &e.to_string()));
        }

        let files = ["dots.toml", dots_lock::FILE];
        let (commit, mut commit_warnings) = self.commit_and_journal(&rev, &alias, &files);
        report.warnings.append(&mut commit_warnings);
        report.data = data(true, commit, &files, skills.to_json());
        report.push(Block::Hint(
            "dots plan   shows what applying it would do".to_string(),
        ));
        report.with_headline(
            Tone::Ok,
            format!(
                "Following {} {} @ {} ({} added)",
                kind.noun(),
                self.address(),
                short(&rev),
                plural(added.len(), "item", "items")
            ),
        )
    }

    /// Journal the add, and commit `files` when `--commit` was passed.
    fn commit_and_journal(
        &self,
        rev: &str,
        label: &str,
        files: &[&str],
    ) -> (Option<String>, Vec<Diagnostic>) {
        let ctx = self.ctx;
        let run_id = new_run_id();
        let meta = dots_engine::JournalMeta {
            host: self.m.facts.hostname.clone(),
            root: self.m.ident.name.clone(),
            repo_rev: crate::lock_cmd::repo_rev(&self.m.root),
            repo_dirty: true,
            upstream_rev: Some(short(rev).to_string()),
            dots_version: env!("CARGO_PKG_VERSION").into(),
        };
        let journal = Journal::new(&ctx.dirs.journal(), &run_id, meta);
        let _ = journal.append(&JournalEntry {
            op: "add".into(),
            pkg: self.name.clone(),
            provider: None,
            from: None,
            to: Some(format!("{label} @ {}", short(rev))),
            exit: 0,
            dur_ms: 0,
            log: None,
            reason: None,
        });
        let mut warnings = Vec::new();
        let mut commit = None;
        if self.a.commit {
            let message = format!(
                "dots: add {} {}\n\nDots-Op: add\nDots-Package: {}\nDots-Origin: {}@{}\n",
                self.kind.word(),
                self.address(),
                self.name,
                self.source.canonical(),
                rev.get(..12).unwrap_or(rev)
            );
            match crate::lock_cmd::commit(&self.m.root, files, &message) {
                Ok(sha) => commit = Some(sha),
                Err(d) => warnings.push(d),
            }
        }
        (commit, warnings)
    }

    // --------------------------------------------------------------------- copy

    fn copy(self) -> Report {
        let (ctx, a) = (self.ctx, self.a);
        let kind = self.kind;
        let resolved = match self.resolve(None) {
            Ok(r) => r,
            Err(e) => return fail(e),
        };
        let rev = resolved.commit.clone();

        // Unpack everything, read the source's own files: a copy takes what is in that repo.
        let tmp = match tempfile::Builder::new().prefix("dots-add-").tempdir() {
            Ok(t) => t,
            Err(e) => return fail(vec![write_err("temporary directory", &e.to_string())]),
        };
        let mut warnings = self.m.warnings.clone();
        warnings.extend(resolved.warnings.clone());
        match self.store.materialize(&resolved, tmp.path(), Filter::All) {
            Ok(w) => warnings.extend(w),
            Err(d) => return fail(vec![d]),
        }
        let up = match Repo::load(tmp.path()) {
            Ok(l) => {
                warnings.extend(l.warnings);
                l.value
            }
            Err(e) => return fail(e.errors),
        };
        let (has, has_other, candidates): (bool, bool, Vec<&str>) = match kind {
            ItemKind::Bundle => (
                up.bundles.contains_key(&self.name),
                up.packages.contains_key(&self.name),
                up.bundles.keys().map(String::as_str).collect(),
            ),
            ItemKind::Package => (
                up.packages.contains_key(&self.name),
                up.bundles.contains_key(&self.name),
                up.packages.keys().map(String::as_str).collect(),
            ),
        };
        if !has {
            return fail(vec![kind_error(
                &self.label(),
                kind,
                &self.name,
                &self.address(),
                has_other,
                candidates,
            )]);
        }

        // What comes along: everything the item needs that the source itself holds.
        let roots = [(kind, self.name.clone())];
        let closure = if a.no_deps {
            members_only(&up, &roots[0])
        } else {
            closure_of(&up, &roots)
        };
        let missing = missing_refs(&up, &closure);
        if kind == ItemKind::Bundle && !a.no_deps && !missing.is_empty() {
            return fail(vec![Diagnostic::from_code(
                "add-copy-blocked",
                &[
                    ("item", &self.address()),
                    (
                        "detail",
                        &format!(
                            "it lists {} that {} does not hold itself",
                            missing.join(", "),
                            self.source.canonical()
                        ),
                    ),
                ],
            )]);
        }
        for (k, n) in &closure {
            if *k == ItemKind::Package
                && let Some(p) = up.packages.get(n)
                && !p.escape_hatch_paths.is_empty()
            {
                return fail(vec![Diagnostic::from_code(
                    "add-copy-blocked",
                    &[
                        ("item", &format!("{}:{n}", self.source_input)),
                        (
                            "detail",
                            &format!(
                                "it uses `//` paths outside its own directory ({})",
                                p.escape_hatch_paths.join(", ")
                            ),
                        ),
                    ],
                )]);
            }
        }

        // Where each lands, and what it would collide with.
        let key_of = |k: ItemKind, n: &str| -> String {
            if (k, n.to_string()) == roots[0] {
                a.as_name.map_or_else(|| n.to_string(), str::to_string)
            } else {
                n.to_string()
            }
        };
        let mut errors = Vec::new();
        for (k, n) in &closure {
            let key = key_of(*k, n);
            let (local, file) = match k {
                ItemKind::Package => (
                    self.base.packages.contains_key(&key),
                    self.base.package_file(&key),
                ),
                ItemKind::Bundle => (
                    self.base.bundles.contains_key(&key),
                    self.base.bundle_file(&key),
                ),
            };
            if local {
                let who = format!("{} (copy)", self.source.canonical());
                let mut d = Diagnostic::from_code(
                    "name-collision",
                    &[("name", &key), ("left", &file), ("right", &who)],
                );
                d.hint = format!(
                    "Copy it under another name with `dots add {} {} --copy --as <name>`.",
                    k.word(),
                    self.address()
                );
                errors.push(d);
            }
        }
        if !errors.is_empty() {
            return fail(errors);
        }

        let added: Vec<Added> = closure
            .iter()
            .map(|(k, n)| {
                let (description, scripts, hooks) = match k {
                    ItemKind::Package => {
                        let p = &up.packages[n];
                        let (s, h) = code_of(p);
                        (p.description.clone(), s, h)
                    }
                    ItemKind::Bundle => (up.bundles[n].description.clone(), false, false),
                };
                Added {
                    kind: *k,
                    name: n.clone(),
                    key: key_of(*k, n),
                    description,
                    explicit: (*k, n.clone()) == roots[0],
                    scripts,
                    hooks,
                }
            })
            .collect();
        let review = match self.review(&up, &resolved, Policy::default(), None) {
            Ok(r) => r,
            Err(e) => return fail(e),
        };

        // A copy is the user's own afterwards and nothing gates it, so its skills are shown and
        // accepted first. They are found as if the copy were followed from this source at this
        // rev (a copy has no `followed`).
        let mut skills = {
            let names: Vec<String> = added
                .iter()
                .filter(|i| i.kind == ItemKind::Package)
                .map(|i| i.name.clone())
                .collect();
            if names.is_empty() {
                crate::skill_ask::Question::default()
            } else {
                match crate::skill_ask::followed_as_copy(
                    ctx,
                    &self.m.root,
                    &self.base.manifest.upstream,
                    &self.lock,
                    &self.source,
                    &rev,
                    &names,
                ) {
                    Ok(c) => crate::skill_ask::Question::build(
                        &crate::skill_ask::Scope {
                            ctx,
                            root: &self.m.root,
                            rc: &c.rc,
                            resolution: &c.resolution,
                            lock: &self.lock,
                            keep: &|u| u.alias == c.alias && names.contains(&u.source_package),
                            prior: None,
                        },
                        None,
                    ),
                    Err(e) => {
                        let detail = format!(
                            "its skills could not be checked: {}",
                            e.first().map_or("", |d| d.message.as_str())
                        );
                        return fail(vec![Diagnostic::from_code(
                            "add-copy-blocked",
                            &[("item", &self.address()), ("detail", &detail)],
                        )]);
                    }
                }
            }
        };

        // The real-machine preview: the copy as if it were already in the repo and selected.
        let preview = {
            let mut cand = crate::context::Candidate::default();
            let mut packages = Vec::new();
            for it in &added {
                match it.kind {
                    ItemKind::Package => {
                        let mut p = up.packages[&it.name].clone();
                        p.name = it.key.clone();
                        cand.packages.insert(it.key.clone(), p);
                        packages.push(it.key.clone());
                    }
                    ItemKind::Bundle => {
                        let mut b = up.bundles[&it.name].clone();
                        b.name = it.key.clone();
                        cand.bundles.insert(it.key.clone(), b);
                    }
                }
            }
            if let Some(root) = added.iter().find(|i| i.explicit) {
                if root.kind == ItemKind::Bundle {
                    cand.select.push(root.key.clone());
                } else {
                    let name = "add-preview".to_string();
                    cand.bundles.insert(
                        name.clone(),
                        dots_model::Bundle {
                            schema: 1,
                            name: name.clone(),
                            packages: vec![dots_model::BundleMember::Name(root.key.clone())],
                            ..Default::default()
                        },
                    );
                    cand.select.push(name);
                }
            }
            match crate::preview::run(
                ctx,
                &self.m.root,
                &cand,
                &crate::preview::Targets::Packages(packages),
            ) {
                Ok(p) => p,
                Err(e) => return fail(e),
            }
        };

        let mut report = Report::ok("add", Value::Null);
        self.preview("copy", &rev, &added, &mut report);
        for b in preview.blocks() {
            report.push(b);
        }
        for b in review.blocks() {
            report.push(b);
        }
        for b in skills.blocks() {
            report.push(b);
        }
        if !missing.is_empty() {
            report.push(Block::text(format!(
                "Not copied (not in {}): {}",
                self.source.canonical(),
                missing.join(", ")
            )));
        }
        let data = |applied: bool, commit: Option<String>, files: &[String], skills: Value| {
            json!({
                "mode": "copy",
                "kind": kind.noun(),
                "name": self.name,
                "as": a.as_name,
                "source": self.source_json(None, &rev),
                "items": added.iter().map(Added::to_json).collect::<Vec<_>>(),
                "counts": counts(&added),
                "dry_run": a.dry_run,
                "applied": applied,
                "files": files,
                "not_copied": missing,
                "commit": commit,
                "review": review.to_json(),
                "preview": preview.to_json(),
                "skills": skills,
            })
        };
        report.warnings = warnings;
        report.warnings.extend(preview.warnings.iter().cloned());
        report.warnings.extend(review.warnings.iter().cloned());
        if a.dry_run {
            skills.dry_run = true;
            report.data = data(false, None, &[], skills.to_json());
            report.push(Block::Hint(
                "Dry run: nothing was changed. Run without --dry-run to copy it.".to_string(),
            ));
            return report.with_headline(
                Tone::Info,
                format!("Would copy {} {}", kind.noun(), self.address()),
            );
        }

        if let Err(d) = self.authorize(&review, "Copy it into your repo?", &preview) {
            return fail(vec![d]);
        }
        // Then the skills, which `--yes` does not answer. One that is not accepted stops the
        // copy before anything is written.
        crate::review_glue::ask_skills(ctx, &mut skills, a.accept_skills);
        let again = format!(
            "dots add {} {} --copy --dry-run --json",
            kind.word(),
            self.address()
        );
        if let Some(d) = skills.stop_error(crate::skill_ask::Flow::Copy, &again) {
            return fail(vec![d]);
        }

        let _ = ctx.dirs.ensure_all();
        let _run_lock = match RunLock::acquire(&ctx.dirs.run_lock()) {
            Ok(l) => l,
            Err(d) => {
                let exit = if d.code == "lock-busy" {
                    ExitCode::LockBusy
                } else {
                    ExitCode::Error
                };
                return Report::failure("add", exit, vec![d]);
            }
        };
        let mut written: Vec<String> = Vec::new();
        let mut made: Vec<PathBuf> = Vec::new();
        for it in &added {
            let (dst_rel, ignored) = self.destination(it.kind, &it.key, a.category);
            if ignored {
                let detail = format!(
                    "--category was ignored for {} {}: it already lives at {dst_rel}",
                    it.kind.word(),
                    it.key
                );
                report.warnings.push(Diagnostic::from_code(
                    "usage-error",
                    &[("detail", &detail), ("help", "dots add --help")],
                ));
            }
            let result = self.copy_item(&resolved, tmp.path(), &up, it, &dst_rel);
            match result {
                Ok((rel, path)) => {
                    written.push(rel);
                    made.push(path);
                }
                Err(d) => {
                    // Leave nothing half-copied behind.
                    for p in &made {
                        if p.is_dir() {
                            let _ = std::fs::remove_dir_all(p);
                        } else {
                            let _ = std::fs::remove_file(p);
                        }
                    }
                    return fail(vec![d]);
                }
            }
        }
        let rels: Vec<&str> = written.iter().map(String::as_str).collect();
        let (commit, mut commit_warnings) = self.commit_and_journal(&rev, "copy", &rels);
        report.warnings.append(&mut commit_warnings);
        report.data = data(true, commit, &written, skills.to_json());
        report.push(Block::Hint(
            "dots plan   shows what applying it would do".to_string(),
        ));
        report.with_headline(
            Tone::Ok,
            format!(
                "Copied {} {} @ {} into your repo ({} added)",
                kind.noun(),
                self.address(),
                short(&rev),
                plural(added.len(), "item", "items")
            ),
        )
    }

    /// The repo-relative destination of an item: where it already lives in the repo, else the
    /// category (`flat` by default). The flag says an explicit `--category` was ignored for it.
    fn destination(&self, kind: ItemKind, key: &str, category: Option<&str>) -> (String, bool) {
        let existing = match kind {
            ItemKind::Package => self
                .base
                .packages
                .get(key)
                .map(|p| p.rel.clone())
                .filter(|p| !p.is_empty()),
            ItemKind::Bundle => self
                .base
                .bundles
                .get(key)
                .map(|b| b.path.clone())
                .filter(|p| !p.is_empty()),
        };
        match existing {
            Some(p) => (p, category.is_some()),
            None => (new_item_path(kind, key, category), false),
        }
    }

    /// Copy one item from the unpacked source into the repo and write its `[origin]`. Returns
    /// the repo-relative path and the absolute one.
    fn copy_item(
        &self,
        resolved: &Resolved,
        unpacked: &Path,
        up: &Repo,
        it: &Added,
        dst_rel: &str,
    ) -> Result<(String, PathBuf), Diagnostic> {
        let src_rel = match it.kind {
            ItemKind::Package => up.packages.get(&it.name).map(|p| p.rel.clone()),
            ItemKind::Bundle => up.bundles.get(&it.name).map(|b| b.path.clone()),
        }
        .filter(|p| !p.is_empty())
        .unwrap_or_else(|| crate::sources::item_path(it.kind, &it.name));
        let dst_rel = dst_rel.to_string();
        let from = unpacked.join(&src_rel);
        let to = self.m.root.join(&dst_rel);
        let fail = |e: std::io::Error| write_err(&dst_rel, &e.to_string());
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(fail)?;
        }
        match it.kind {
            ItemKind::Package => copy_dir(&from, &to).map_err(fail)?,
            ItemKind::Bundle => {
                std::fs::copy(&from, &to).map_err(fail)?;
            }
        }
        let file = match it.kind {
            ItemKind::Package => to.join("package.toml"),
            ItemKind::Bundle => to.clone(),
        };
        let tree = self
            .store
            .tree_id(resolved, &resolved.commit, &src_rel)
            .unwrap_or_default();
        let origin = Origin {
            repo: self.source.canonical(),
            path: src_rel,
            rev: resolved.commit.clone(),
            tree,
        };
        let rename = (it.key != it.name && it.kind == ItemKind::Package).then_some(it.key.as_str());
        write_origin(&file, &origin, rename).map_err(|e| write_err(&dst_rel, &e))?;
        Ok((dst_rel, to))
    }
}

/// `dots add bundle <name>`: turn on one of your own bundles on this machine. The preview shows
/// what applying would do for the packages that become active; the bundle is added to
/// `bundles` in the machine's `machine.toml` (a per-machine choice, never committed).
fn enable_own(ctx: &Context, a: &Args<'_>, name: &str) -> Report {
    if a.copy || a.as_name.is_some() || a.no_deps {
        return usage(
            "`--copy`, `--as` and `--no-deps` need a source: `dots add bundle <source>:<name>`",
        );
    }
    if !a.exclude.is_empty() {
        return unavailable(
            "--exclude",
            "To keep a package off this machine, add it to `exclude` in machine.toml.",
        );
    }
    let m = match crate::context::load_machine(ctx, None) {
        Ok(m) => m,
        Err(errors) => return fail(errors),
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
    let Some(bundle) = base.bundles.get(name) else {
        return fail(vec![kind_error(
            "your repo",
            ItemKind::Bundle,
            name,
            name,
            base.packages.contains_key(name),
            base.bundles.keys().map(String::as_str).collect(),
        )]);
    };
    let description = bundle.description.clone();
    let machine_path = ctx.dirs.machine_toml(ctx.opts.machine_config.as_deref());
    let already = m.machine.bundles.iter().any(|b| b == name);
    let candidate = crate::context::Candidate {
        select: vec![name.to_string()],
        ..Default::default()
    };
    let preview = if already {
        crate::preview::Preview::default()
    } else {
        match crate::preview::run(
            ctx,
            &m.root,
            &candidate,
            &crate::preview::Targets::NewlyActive,
        ) {
            Ok(p) => p,
            Err(e) => return fail(e),
        }
    };
    let added = [Added {
        kind: ItemKind::Bundle,
        name: name.to_string(),
        key: name.to_string(),
        description,
        explicit: true,
        scripts: false,
        hooks: false,
    }];
    let data = |applied: bool, files: &[String]| {
        json!({
            "mode": "enable",
            "kind": "bundle",
            "name": name,
            "as": Value::Null,
            // Enabling your own bundle has no source: the keys stay (the schema is additive),
            // empty, with the all-zero rev.
            "source": {
                "input": "", "url": "", "kind": "local", "ref": Value::Null,
                "alias": Value::Null, "rev": "0".repeat(40),
            },
            "items": added.iter().map(Added::to_json).collect::<Vec<_>>(),
            "counts": counts(&added),
            "dry_run": a.dry_run,
            "applied": applied,
            "files": files,
            "not_copied": Vec::<String>::new(),
            "commit": Value::Null,
            "review": {
                "source": "", "rev": "0".repeat(40), "previous_rev": Value::Null,
                "policy": { "trust": "review", "scripts": "allow" },
                "packages": Vec::<String>::new(), "complete": true, "needs_confirmation": false,
                "summary": { "new": 0, "changed": 0, "unchanged": 0, "removed": 0, "blocked": 0, "lines": 0 },
                "items": Vec::<Value>::new(), "removed": Vec::<Value>::new(),
                "blocked_packages": Vec::<Value>::new(), "unread_plugins": Vec::<Value>::new(),
            },
            "preview": preview.to_json(),
        })
    };
    let mut report = Report::ok("add", Value::Null);
    report.warnings = m.warnings.clone();
    report.warnings.extend(preview.warnings.iter().cloned());
    if already {
        report.data = data(false, &[]);
        return report.with_headline(
            Tone::Muted,
            format!("Bundle {name} is already enabled on this machine"),
        );
    }
    report.push(Block::Context {
        title: format!("dots add bundle {name}"),
        parts: vec!["enable".to_string(), "your own bundle".to_string()],
    });
    for b in preview.blocks() {
        report.push(b);
    }
    if a.dry_run {
        report.data = data(false, &[]);
        report.push(Block::Hint(
            "Dry run: nothing was changed. Run without --dry-run to enable it.".to_string(),
        ));
        return report.with_headline(Tone::Info, format!("Would enable bundle {name}"));
    }
    let diffs = preview.has_replacements().then(|| preview.diff_text());
    if !a.yes {
        match confirm(ctx, "Enable it on this machine?", diffs.as_deref()) {
            Ok(true) => {}
            Ok(false) => return fail(vec![Diagnostic::from_code("declined", &[])]),
            Err(d) => return fail(vec![d]),
        }
    }
    let _ = ctx.dirs.ensure_all();
    let _run_lock = match RunLock::acquire(&ctx.dirs.run_lock()) {
        Ok(l) => l,
        Err(d) => {
            let exit = if d.code == "lock-busy" {
                ExitCode::LockBusy
            } else {
                ExitCode::Error
            };
            return Report::failure("add", exit, vec![d]);
        }
    };
    if let Err(e) = enable_in_machine_toml(&machine_path, name) {
        return fail(vec![write_err("machine.toml", &e)]);
    }
    let meta = dots_engine::JournalMeta {
        host: m.facts.hostname.clone(),
        root: m.ident.name.clone(),
        repo_rev: crate::lock_cmd::repo_rev(&m.root),
        repo_dirty: true,
        upstream_rev: None,
        dots_version: env!("CARGO_PKG_VERSION").into(),
    };
    let _ = Journal::new(&ctx.dirs.journal(), &new_run_id(), meta).append(&JournalEntry {
        op: "add".into(),
        pkg: name.to_string(),
        provider: None,
        from: None,
        to: Some("enable".into()),
        exit: 0,
        dur_ms: 0,
        log: None,
        reason: None,
    });
    let shown = machine_path.display().to_string();
    report.data = data(true, std::slice::from_ref(&shown));
    report.push(Block::Hint(
        "dots plan   shows what applying it would do".to_string(),
    ));
    report.with_headline(Tone::Ok, format!("Enabled bundle {name} on this machine"))
}

/// Add `name` to `bundles` in the machine's `machine.toml` (creating the file when it is not
/// there). A `bundles = { add, remove }` table is edited through its `add` list.
fn enable_in_machine_toml(path: &Path, name: &str) -> Result<(), String> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => "schema = 1\n".to_string(),
        Err(e) => return Err(e.to_string()),
    };
    let mut doc: DocumentMut = text
        .parse()
        .map_err(|x: toml_edit::TomlError| x.to_string())?;
    if doc.get("bundles").is_none() {
        doc.insert("bundles", value(Array::new()));
    }
    let item = doc.get_mut("bundles").expect("just inserted");
    let list = if item.is_array() {
        item.as_array_mut()
    } else {
        // `{ add = [...], remove = [...] }`
        if item.get("add").is_none() {
            item["add"] = value(Array::new());
        }
        item.get_mut("add").and_then(Item::as_array_mut)
    }
    .ok_or("`bundles` in machine.toml is not a list")?;
    if !list.iter().any(|v| v.as_str() == Some(name)) {
        list.push(name);
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    dots_config::write_atomic(path, &doc.to_string(), false).map_err(|e| e.to_string())
}

fn counts(added: &[Added]) -> Value {
    let bundles = added.iter().filter(|i| i.kind == ItemKind::Bundle).count();
    json!({ "bundles": bundles, "packages": added.len() - bundles })
}

/// The items `alias` contributes after the add that it did not before.
fn collect_added(
    before: &Repo,
    after: &Repo,
    alias: &str,
    name: &str,
    kind: ItemKind,
) -> Vec<Added> {
    let mut out = Vec::new();
    for (key, b) in &after.bundles {
        let Some(f) = b.followed.as_ref().filter(|f| f.alias == alias) else {
            continue;
        };
        if key.starts_with("upstream:") || before.bundles.contains_key(key) {
            continue;
        }
        out.push(Added {
            kind: ItemKind::Bundle,
            name: f.name.clone(),
            key: key.clone(),
            description: b.description.clone(),
            explicit: kind == ItemKind::Bundle && f.name == name,
            scripts: false,
            hooks: false,
        });
    }
    for (key, p) in &after.packages {
        let Some(f) = p.followed.as_ref().filter(|f| f.alias == alias) else {
            continue;
        };
        if before.packages.contains_key(key) {
            continue;
        }
        let (scripts, hooks) = code_of(p);
        out.push(Added {
            kind: ItemKind::Package,
            name: f.name.clone(),
            key: key.clone(),
            description: p.description.clone(),
            explicit: kind == ItemKind::Package && f.name == name,
            scripts,
            hooks,
        });
    }
    // The imported item first, then bundles before packages, then by name.
    out.sort_by(|a, b| (!a.explicit, a.kind, &a.name).cmp(&(!b.explicit, b.kind, &b.name)));
    out
}

/// One `[[content]]` row per followed item that is a file or directory of the source repo:
/// `<alias>:pkg:<name>` and `<alias>:bundle:<name>`, with the git tree (or blob) id at the rev.
fn content_rows(
    store: &Store,
    resolved: &Resolved,
    alias: &str,
    after: &Repo,
    added: &[Added],
) -> Vec<ContentRow> {
    let _ = after;
    let index = crate::sources::SourceIndex::from_commit(&resolved.mirror, &resolved.commit);
    let mut rows = Vec::new();
    for it in added {
        let item = crate::sources::content_id(alias, it.kind, &it.name);
        let path = index.path(it.kind, &it.name);
        let Some(tree) = store.tree_id(resolved, &resolved.commit, &path) else {
            // Held by one of the upstream's own upstreams: its own lock records it.
            continue;
        };
        let mut row = ContentRow::new(&item);
        row.rev = Some(resolved.commit.clone());
        row.tree = Some(tree);
        rows.push(row);
    }
    rows
}

/// Names that the closure refers to and the source does not define.
fn missing_refs(
    up: &Repo,
    closure: &std::collections::BTreeSet<(ItemKind, String)>,
) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (k, n) in closure {
        match k {
            ItemKind::Bundle => {
                let b = &up.bundles[n];
                out.extend(
                    b.include
                        .iter()
                        .filter(|i| !up.bundles.contains_key(*i))
                        .map(|i| format!("bundle:{i}")),
                );
                out.extend(
                    b.packages
                        .iter()
                        .filter(|m| !up.packages.contains_key(m.name()))
                        .map(|m| format!("pkg:{}", m.name())),
                );
            }
            ItemKind::Package => {
                out.extend(
                    up.packages[n]
                        .requires
                        .iter()
                        .filter(|r| !up.packages.contains_key(r.name()))
                        .map(|r| format!("pkg:{}", r.name())),
                );
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

// ------------------------------------------------------------------ file edits

pub(crate) struct ManifestEdit<'a> {
    pub alias: &'a str,
    pub url: &'a str,
    pub follow: Option<&'a str>,
    pub import: &'a str,
    pub rename: Option<(&'a str, &'a str)>,
    pub exclude: &'a [String],
}

/// Add or extend the `[[upstream]]` entry in `dots.toml`, keeping the rest of the file as is.
pub(crate) fn edit_manifest(path: &Path, e: &ManifestEdit<'_>) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|x| x.to_string())?;
    let mut doc: DocumentMut = text
        .parse()
        .map_err(|x: toml_edit::TomlError| x.to_string())?;
    if doc.get("upstream").is_none() {
        doc.insert("upstream", Item::ArrayOfTables(ArrayOfTables::new()));
    }
    let tables = doc
        .get_mut("upstream")
        .and_then(Item::as_array_of_tables_mut)
        .ok_or("`upstream` in dots.toml is not written as `[[upstream]]` tables; add the entry by hand")?;
    let found = tables.iter_mut().find(|t| {
        t.get("alias").and_then(Item::as_str) == Some(e.alias)
            || (t.get("alias").is_none() && t.get("url").and_then(Item::as_str) == Some(e.url))
    });
    let table: &mut TomlTable = match found {
        Some(t) => t,
        None => {
            let mut t = TomlTable::new();
            t.insert("alias", value(e.alias));
            t.insert("url", value(e.url));
            if let Some(f) = e.follow {
                t.insert("follow", value(f));
            }
            tables.push(t);
            tables.iter_mut().last().expect("just pushed")
        }
    };
    if table.get("import").is_none() {
        table.insert("import", value(Array::new()));
    }
    let list = table
        .get_mut("import")
        .and_then(Item::as_array_mut)
        .ok_or("`import` in the `[[upstream]]` entry is not a list")?;
    if !list.iter().any(|v| v.as_str() == Some(e.import)) {
        list.push(e.import);
    }
    if !e.exclude.is_empty() {
        if table.get("exclude").is_none() {
            table.insert("exclude", value(Array::new()));
        }
        let list = table
            .get_mut("exclude")
            .and_then(Item::as_array_mut)
            .ok_or("`exclude` in the `[[upstream]]` entry is not a list")?;
        for n in e.exclude {
            if !list.iter().any(|v| v.as_str() == Some(n)) {
                list.push(n.as_str());
            }
        }
    }
    if let Some((k, v)) = e.rename {
        if table.get("rename").is_none() {
            table.insert("rename", value(InlineTable::new()));
        }
        let map = table
            .get_mut("rename")
            .and_then(Item::as_inline_table_mut)
            .ok_or("`rename` in the `[[upstream]]` entry is not an inline table")?;
        map.insert(k, v.into());
    }
    std::fs::write(path, doc.to_string()).map_err(|x| x.to_string())
}

pub(crate) struct Origin {
    pub repo: String,
    pub path: String,
    pub rev: String,
    pub tree: String,
}

/// Write `[origin]` into a copied `package.toml` or bundle file (replacing one that came with
/// the source), and `name` when the package was renamed.
pub(crate) fn write_origin(path: &Path, o: &Origin, rename: Option<&str>) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|x| x.to_string())?;
    let mut doc: DocumentMut = text
        .parse()
        .map_err(|x: toml_edit::TomlError| x.to_string())?;
    if let Some(n) = rename {
        doc.insert("name", value(n));
    }
    doc.remove("origin");
    let mut t = TomlTable::new();
    t.insert("repo", value(&o.repo));
    t.insert("path", value(&o.path));
    t.insert("rev", value(&o.rev));
    t.insert("tree", value(&o.tree));
    doc.insert("origin", Item::Table(t));
    std::fs::write(path, doc.to_string()).map_err(|x| x.to_string())
}

/// Recursive copy that keeps symlinks as links and permissions as they are.
pub(crate) fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let (src, dst) = (entry.path(), to.join(entry.file_name()));
        let ty = entry.file_type()?;
        if ty.is_dir() {
            copy_dir(&src, &dst)?;
        } else if ty.is_symlink() {
            #[cfg(unix)]
            std::os::unix::fs::symlink(std::fs::read_link(&src)?, &dst)?;
            #[cfg(not(unix))]
            {
                std::fs::copy(&src, &dst)?;
            }
        } else {
            std::fs::copy(&src, &dst)?;
        }
    }
    Ok(())
}

/// `--no-deps` for a copy: a bundle with its included bundles and their members, a package
/// alone. A package's `requires` stay behind.
fn members_only(
    up: &Repo,
    root: &(ItemKind, String),
) -> std::collections::BTreeSet<(ItemKind, String)> {
    let mut out = std::collections::BTreeSet::new();
    out.insert(root.clone());
    if root.0 != ItemKind::Bundle {
        return out;
    }
    let mut queue = vec![root.1.clone()];
    while let Some(b) = queue.pop() {
        let Some(bundle) = up.bundles.get(&b) else {
            continue;
        };
        for i in &bundle.include {
            if out.insert((ItemKind::Bundle, i.clone())) {
                queue.push(i.clone());
            }
        }
        for m in &bundle.packages {
            if up.packages.contains_key(m.name()) {
                out.insert((ItemKind::Package, m.name().to_string()));
            }
        }
    }
    out
}
