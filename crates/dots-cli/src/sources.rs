//! `dots sources`: every `[[upstream]]` (alias, url, followed ref, pinned rev, how far behind
//! the source is, which of the followed items changed, what a pull would stop on) and every
//! copy that carries an `[origin]` (and whether its source moved).
//!
//! It reads the mirror cache and never the network, unless `--refresh` asks for a fetch
//! (`--offline` always wins). Nothing from a source runs: heads are resolved in the mirror and
//! compared by git tree id. `checked_at` is when the mirror was last cloned or fetched.
//!
//! The JSON (`dots/sources@1`, additive over the shape the TUI was coded against: `sources[]`
//! with `name`, `url` and `behind`) is described in `dots_core::commands::sources_data_schema`.
//! The helpers at the top are shared with `pull`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use dots_core::blocks::plural;
use dots_core::{
    Block, Cell, Diagnostic, ExitCode, Lead, Marker, Report, Row, Section, State, Style, Table,
    Tone,
};
use dots_lock::{ContentRow, Lock};
use dots_model::{ItemKind, Repo, Upstream};
use dots_source::{Base, Git, Resolved, Source, Store, short};
use serde_json::{Value, json};

use crate::app::Context;
use crate::upstream::alias_of;

// ------------------------------------------------------------------ shared

/// A package or bundle of the user's own repo that was copied from a source (`[origin]`).
#[derive(Debug, Clone)]
pub struct Copy {
    pub kind: ItemKind,
    /// The name here.
    pub key: String,
    /// Where it lives: the package directory, or the bundle file.
    pub path: PathBuf,
    /// Repo-relative, for messages and commits.
    pub rel: String,
    pub repo: String,
    /// The item's path in the source: `packages/<name>` or `bundles/<name>.toml`.
    pub origin_path: String,
    pub rev: String,
    pub tree: String,
}

impl Copy {
    pub fn name(&self) -> &str {
        let p = self.origin_path.trim_end_matches('/');
        let last = p.rsplit('/').next().unwrap_or(p);
        last.strip_suffix(".toml").unwrap_or(last)
    }

    pub fn address(&self) -> String {
        format!("{}:{}", self.kind.word(), self.key)
    }
}

/// The copies in the user's own repo, with a complete `[origin]`.
pub fn copies_of(root: &Path, repo: &Repo) -> Vec<Copy> {
    let mut out = Vec::new();
    for (key, p) in &repo.packages {
        let Some((repo_url, origin_path, rev, tree)) = p.origin.as_ref().and_then(|o| {
            Some((
                o.repo.clone()?,
                o.path.clone()?,
                o.rev.clone()?,
                o.tree.clone()?,
            ))
        }) else {
            continue;
        };
        let rel = p
            .dir
            .strip_prefix(root)
            .map_or_else(|_| p.dir.display().to_string(), dots_core::paths::slashed);
        out.push(Copy {
            kind: ItemKind::Package,
            key: key.clone(),
            path: p.dir.clone(),
            rel,
            repo: repo_url,
            origin_path,
            rev,
            tree,
        });
    }
    for (key, b) in &repo.bundles {
        let Some((repo_url, origin_path, rev, tree)) = b.origin.as_ref().and_then(|o| {
            Some((
                o.repo.clone()?,
                o.path.clone()?,
                o.rev.clone()?,
                o.tree.clone()?,
            ))
        }) else {
            continue;
        };
        let rel = if b.path.is_empty() {
            format!("bundles/{key}.toml")
        } else {
            b.path.clone()
        };
        out.push(Copy {
            kind: ItemKind::Bundle,
            key: key.clone(),
            path: root.join(&rel),
            rel,
            repo: repo_url,
            origin_path,
            rev,
            tree,
        });
    }
    out.sort_by(|a, b| (&a.repo, a.kind, &a.key).cmp(&(&b.repo, b.kind, &b.key)));
    out
}

/// `<alias>:pkg:<name>` or `<alias>:bundle:<name>` (a `[[content]]` item) as kind, name and the
/// flat path of the item in the source repo (resolve the real one with [`SourceIndex::path`]).
pub fn content_item(item: &str, alias: &str) -> Option<(ItemKind, String, String)> {
    let rest = item.strip_prefix(alias)?.strip_prefix(':')?;
    let (kind, name) = rest.split_once(':')?;
    match kind {
        "pkg" => Some((ItemKind::Package, name.into(), format!("packages/{name}"))),
        "bundle" => Some((
            ItemKind::Bundle,
            name.into(),
            format!("bundles/{name}.toml"),
        )),
        _ => None,
    }
}

/// The `[[content]]` item id of a followed item.
pub fn content_id(alias: &str, kind: ItemKind, name: &str) -> String {
    let k = match kind {
        ItemKind::Package => "pkg",
        ItemKind::Bundle => "bundle",
    };
    format!("{alias}:{k}:{name}")
}

/// The flat path of an item in its source repo: `packages/<name>` or `bundles/<name>.toml`. It is
/// the fallback of [`SourceIndex::path`] for a name the index does not hold.
pub fn item_path(kind: ItemKind, name: &str) -> String {
    match kind {
        ItemKind::Package => format!("packages/{name}"),
        ItemKind::Bundle => format!("bundles/{name}.toml"),
    }
}

/// Where the items of a source repo live: name to the real source path, category folders of any
/// depth included. A name the index does not hold falls back to the flat path.
#[derive(Debug, Clone, Default)]
pub struct SourceIndex {
    packages: BTreeMap<String, String>,
    bundles: BTreeMap<String, String>,
}

impl SourceIndex {
    /// The index of an unpacked source tree.
    pub fn from_tree(root: &Path) -> Self {
        let (packages, bundles, _) = dots_model::index_tree(root);
        SourceIndex { packages, bundles }
    }

    /// The index of a commit in a bare mirror (`git ls-tree`); empty when git cannot say.
    pub fn from_commit(mirror: &Path, commit: &str) -> Self {
        let out = std::process::Command::new("git")
            .arg("--git-dir")
            .arg(mirror)
            .args([
                "ls-tree",
                "-r",
                "-z",
                "--name-only",
                commit,
                "--",
                "packages",
                "bundles",
            ])
            .output();
        let Ok(out) = out else {
            return SourceIndex::default();
        };
        let text = String::from_utf8_lossy(&out.stdout);
        Self::from_paths(text.split('\0').filter(|p| !p.is_empty()))
    }

    /// The index of a list of file paths of the source (`packages/term/ghostty/package.toml`).
    pub fn from_paths<'a>(paths: impl Iterator<Item = &'a str>) -> Self {
        let mut pk_dirs: Vec<String> = Vec::new();
        let mut bundles: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let hidden = |p: &str| p.split('/').any(|c| c.starts_with('.'));
        for p in paths {
            if hidden(p) {
                continue;
            }
            if let Some(dir) = p.strip_suffix("/package.toml")
                && dir.starts_with("packages/")
            {
                pk_dirs.push(dir.to_string());
            } else if p.starts_with("bundles/")
                && let Some(stem) = p.strip_suffix(".toml")
            {
                let name = stem.rsplit('/').next().unwrap_or(stem);
                bundles
                    .entry(name.to_string())
                    .or_default()
                    .push(p.to_string());
            }
        }
        pk_dirs.sort();
        let mut kept: Vec<String> = Vec::new();
        for d in pk_dirs {
            // A package is a leaf: a `package.toml` below another package's directory is content.
            if !kept.iter().any(|k| d.starts_with(&format!("{k}/"))) {
                kept.push(d);
            }
        }
        let mut packages: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for d in kept {
            let name = d.rsplit('/').next().unwrap_or(&d).to_string();
            packages.entry(name).or_default().push(d);
        }
        // A name found twice is ambiguous and dropped, as the loader does.
        let unique = |m: BTreeMap<String, Vec<String>>| -> BTreeMap<String, String> {
            m.into_iter()
                .filter_map(|(n, mut v)| (v.len() == 1).then(|| (n, v.remove(0))))
                .collect()
        };
        SourceIndex {
            packages: unique(packages),
            bundles: unique(bundles),
        }
    }

    /// The source path of an item (`packages/term/ghostty`, `bundles/desktop/mac.toml`).
    pub fn path(&self, kind: ItemKind, name: &str) -> String {
        let found = match kind {
            ItemKind::Package => self.packages.get(name),
            ItemKind::Bundle => self.bundles.get(name),
        };
        found.cloned().unwrap_or_else(|| item_path(kind, name))
    }
}

/// The `[[upstream]]` entry as a [`Source`] (its followed ref applied).
pub fn source_of(ctx: &Context, entry: &Upstream) -> Result<Source, Diagnostic> {
    let cwd = std::env::current_dir().unwrap_or_else(|_| ctx.dirs.home.clone());
    let base = Base {
        home: &ctx.dirs.home,
        cwd: &cwd,
    };
    Ok(Source::parse(&entry.url, &base)?.with_ref(entry.follow.clone()))
}

/// A copy's origin repo as a [`Source`] (no ref: the remote's default branch).
pub fn copy_source(ctx: &Context, url: &str) -> Result<Source, Diagnostic> {
    let cwd = std::env::current_dir().unwrap_or_else(|_| ctx.dirs.home.clone());
    let base = Base {
        home: &ctx.dirs.home,
        cwd: &cwd,
    };
    Source::parse(url, &base)
}

pub fn alias_for(ctx: &Context, entry: &Upstream) -> String {
    let cwd = std::env::current_dir().unwrap_or_else(|_| ctx.dirs.home.clone());
    let base = Base {
        home: &ctx.dirs.home,
        cwd: &cwd,
    };
    alias_of(entry, &base)
}

/// How a source could be read this time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    Ok,
    /// The fetch failed; the mirror from an earlier run was used.
    Stale,
    NotCached,
    Unreachable,
    Error,
}

impl Reach {
    pub fn word(self) -> &'static str {
        match self {
            Reach::Ok => "ok",
            Reach::Stale => "stale",
            Reach::NotCached => "not-cached",
            Reach::Unreachable => "unreachable",
            Reach::Error => "error",
        }
    }

    pub fn of_error(d: &Diagnostic) -> Reach {
        match d.code.as_str() {
            "source-not-cached" => Reach::NotCached,
            "source-unreachable" => Reach::Unreachable,
            _ => Reach::Error,
        }
    }
}

/// Resolve `source` (at `git_ref`) and say how it went: the commit when something could be
/// read, and why not otherwise.
pub fn reach(
    store: &Store,
    source: &Source,
    git_ref: Option<&str>,
) -> (Option<Resolved>, Reach, Vec<Diagnostic>) {
    match store.resolve(source, git_ref) {
        Ok(r) => {
            let how = if r.sync == dots_source::SyncState::Stale {
                Reach::Stale
            } else {
                Reach::Ok
            };
            let warnings = r.warnings.clone();
            (Some(r), how, warnings)
        }
        Err(d) => {
            let how = Reach::of_error(&d);
            (None, how, vec![d])
        }
    }
}

/// Seconds since `t`, as "just now", "5m ago", "3h ago" or "2d ago".
pub fn ago(t: SystemTime) -> String {
    let secs = SystemTime::now()
        .duration_since(t)
        .map_or(0, |d| d.as_secs());
    match secs {
        0..=59 => "just now".to_string(),
        60..=3599 => format!("{}m ago", secs / 60),
        3600..=86399 => format!("{}h ago", secs / 3600),
        _ => format!("{}d ago", secs / 86400),
    }
}

/// One followed item as `sources` and `pull` list it.
#[derive(Debug, Clone)]
pub struct ItemChange {
    pub item: String,
    pub kind: ItemKind,
    pub name: String,
    pub change: Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Same,
    Changed,
    Added,
    Removed,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Kind::Same => "same",
            Kind::Changed => "changed",
            Kind::Added => "added",
            Kind::Removed => "removed",
        }
    }
}

/// The `[[content]]` rows the lock holds for `alias`.
pub fn rows_of<'a>(lock: &'a Lock, alias: &str) -> Vec<&'a ContentRow> {
    let prefix = format!("{alias}:");
    lock.content
        .iter()
        .filter(|c| c.item.starts_with(&prefix))
        .collect()
}

/// Compare the locked rows of `alias` with the git trees at `resolved`: which items changed or
/// vanished. (Items an upstream holds only through its own upstream have no row.)
pub fn changes_since_lock(
    store: &Store,
    resolved: &Resolved,
    lock: &Lock,
    alias: &str,
) -> Vec<ItemChange> {
    let mut out = Vec::new();
    let index = SourceIndex::from_commit(&resolved.mirror, &resolved.commit);
    for row in rows_of(lock, alias) {
        let Some((kind, name, _)) = content_item(&row.item, alias) else {
            continue;
        };
        let path = index.path(kind, &name);
        let now = store.tree_id(resolved, &resolved.commit, &path);
        let change = match now {
            None => Kind::Removed,
            Some(t) if Some(&t) == row.tree.as_ref() => Kind::Same,
            Some(_) => Kind::Changed,
        };
        out.push(ItemChange {
            item: row.item.clone(),
            kind,
            name,
            change,
        });
    }
    out
}

// ------------------------------------------------------------------ sources

pub fn run(ctx: &Context, refresh: bool) -> Report {
    let fail = |errors: Vec<Diagnostic>| Report::failure("sources", ExitCode::Error, errors);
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
    // Without `--refresh` the mirrors are read as they are: cheap enough for the TUI to ask.
    let offline = ctx.opts.offline || !refresh;
    let store = match Git::find() {
        Ok(g) => Store::new(g, ctx.dirs.remotes(), offline),
        Err(d) => return fail(vec![d]),
    };

    let mut warnings = m.warnings.clone();
    let copies = copies_of(&m.root, &base);
    // What would stop a pull is the same check `pull` makes; the baseline is what is already
    // wrong today.
    let baseline = if base.manifest.upstream.is_empty() {
        Vec::new()
    } else {
        crate::pull::problems(ctx, &m.root, &lock).1
    };

    let mut sources: Vec<Value> = Vec::new();
    for entry in &base.manifest.upstream {
        let alias = alias_for(ctx, entry);
        let (json, mut w) = source_json(
            ctx, &store, &m.root, entry, &alias, &lock, &baseline, refresh,
        );
        warnings.append(&mut w);
        sources.push(json);
    }

    // Copies, grouped by the repo they came from (one resolve each).
    let mut heads: BTreeMap<String, (Option<Resolved>, Reach, Option<SystemTime>)> =
        BTreeMap::new();
    let mut copy_json: Vec<Value> = Vec::new();
    for c in &copies {
        let entry = heads.entry(c.repo.clone()).or_insert_with(|| {
            match copy_source(ctx, &c.repo) {
                Ok(src) => {
                    let (r, how, mut w) = reach(&store, &src, None);
                    // A source that cannot be read is a state of its entry, not a failure of
                    // `sources`; the reason is a warning once per source.
                    warnings.append(&mut w);
                    (r, how, store.checked_at(&src))
                }
                Err(d) => {
                    warnings.push(d);
                    (None, Reach::Error, None)
                }
            }
        });
        let (resolved, how, checked) = (&entry.0, entry.1, entry.2);
        let head = resolved.as_ref().map(|r| r.commit.clone());
        let head_tree = resolved
            .as_ref()
            .and_then(|r| store.tree_id(r, &r.commit, &c.origin_path));
        let moved = resolved
            .as_ref()
            .map(|_| head_tree.as_deref() != Some(&c.tree));
        let behind = resolved
            .as_ref()
            .and_then(|r| store.count_between(r, &c.rev, &r.commit));
        copy_json.push(json!({
            "kind": c.kind.noun(),
            "name": c.name(),
            "key": c.key,
            "url": c.repo,
            "path": c.origin_path,
            "rev": c.rev,
            "head": head,
            "behind": behind,
            "moved": moved,
            "removed_upstream": resolved.as_ref().map(|_| head_tree.is_none()),
            "state": how.word(),
            "checked_at": checked.map(dots_engine::rfc3339),
        }));
    }

    let behind_n = sources
        .iter()
        .filter(|s| s["behind"].as_u64().unwrap_or(0) > 0)
        .count();
    let moved_n = copy_json
        .iter()
        .filter(|c| c["moved"].as_bool() == Some(true))
        .count();
    let unreachable_n = sources
        .iter()
        .chain(copy_json.iter())
        .filter(|s| {
            matches!(
                s["state"].as_str(),
                Some("unreachable" | "not-cached" | "error")
            )
        })
        .count();
    let data = json!({
        "refreshed": refresh && !ctx.opts.offline,
        "offline": ctx.opts.offline,
        "sources": sources,
        "copies": copy_json,
    });
    let mut report = Report::ok("sources", data.clone());
    report.warnings = warnings;

    if sources.is_empty() && copy_json.is_empty() {
        report.blocks.push(Block::Headline {
            tone: Tone::Muted,
            text: "No sources: nothing is followed or copied".to_string(),
        });
        report.headline = Some("No sources: nothing is followed or copied".into());
        report.push(Block::Hint(
            "dots add bundle <owner/repo>:<name>   follow a bundle from someone's repo".into(),
        ));
        return report;
    }

    let (tone, text) = if behind_n + moved_n > 0 {
        let mut parts = Vec::new();
        if behind_n > 0 {
            parts.push(format!("{} behind", plural(behind_n, "source", "sources")));
        }
        if moved_n > 0 {
            parts.push(format!("{} moved", plural(moved_n, "copy", "copies")));
        }
        (Tone::Warn, parts.join(", "))
    } else if unreachable_n > 0 {
        (
            Tone::Warn,
            format!(
                "{} could not be read",
                plural(unreachable_n, "source", "sources")
            ),
        )
    } else {
        (Tone::Ok, "Every source is up to date".to_string())
    };
    report = report.with_headline(tone, text);

    if !sources.is_empty() {
        let mut table = Table::new()
            .styled_column("at", 2, Style::Muted)
            .styled_column("status", 1, Style::Plain)
            .styled_column("checked", 3, Style::Muted);
        for s in &sources {
            let alias = s["name"].as_str().unwrap_or("").to_string();
            let at = format!(
                "{} @ {}",
                s["follow"].as_str().unwrap_or("HEAD"),
                short(s["rev"].as_str().unwrap_or("-"))
            );
            let (lead, status) = status_cell(s);
            let checked = s["checked_at"]
                .as_str()
                .and_then(dots_engine::parse_rfc3339)
                .map_or_else(|| "never".to_string(), |t| ago(to_time(t)));
            table.push(
                Row::named(lead, Cell::accent(alias))
                    .cell(Cell::muted(at))
                    .cell(status)
                    .cell(Cell::muted(checked)),
            );
            for b in s["pull_blockers"].as_array().into_iter().flatten() {
                table.push(
                    Row::new(Lead::Marker(Marker::Blocked), "  a pull would stop")
                        .cell(Cell::muted(""))
                        .cell(Cell::tone(
                            b["message"].as_str().unwrap_or("").to_string(),
                            Tone::Warn,
                        ))
                        .cell(Cell::muted("")),
                );
            }
        }
        report.push(Block::Section(
            Section::new("Followed").block(Block::Table(table)),
        ));
    }
    if !copy_json.is_empty() {
        let mut table = Table::new()
            .styled_column("from", 2, Style::Muted)
            .styled_column("status", 1, Style::Plain);
        for c in &copy_json {
            let (lead, status) = if c["state"] == "ok" || c["state"] == "stale" {
                match (c["moved"].as_bool(), c["removed_upstream"].as_bool()) {
                    (_, Some(true)) => (Lead::Marker(Marker::Remove), Cell::muted("gone upstream")),
                    (Some(true), _) => (
                        Lead::State(State::Outdated),
                        Cell::tone("source moved", Tone::Warn),
                    ),
                    _ => (Lead::State(State::Ok), Cell::muted("up to date")),
                }
            } else {
                (
                    Lead::Marker(Marker::Blocked),
                    Cell::tone(c["state"].as_str().unwrap_or("").to_string(), Tone::Warn),
                )
            };
            table.push(
                Row::named(
                    lead,
                    Cell::accent(c["key"].as_str().unwrap_or("").to_string()),
                )
                .cell(Cell::muted(format!(
                    "{} @ {}",
                    c["url"].as_str().unwrap_or(""),
                    short(c["rev"].as_str().unwrap_or(""))
                )))
                .cell(status),
            );
        }
        report.push(Block::Section(
            Section::new("Copies").block(Block::Table(table)),
        ));
    }
    if behind_n + moved_n > 0 {
        report.push(Block::Hint(
            "dots pull --dry-run   what pulling would change, scripts first".into(),
        ));
    }
    report
}

fn to_time(secs: i64) -> SystemTime {
    SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(secs.max(0) as u64)
}

fn status_cell(s: &Value) -> (Lead, Cell) {
    match s["state"].as_str().unwrap_or("") {
        "ok" | "stale" => {
            let behind = s["behind"].as_u64();
            let changed = s["changed"].as_u64().unwrap_or(0);
            match behind {
                Some(n) if n > 0 => (
                    Lead::State(State::Outdated),
                    Cell::tone(format!("{n} behind · {changed} changed"), Tone::Warn),
                ),
                Some(_) => (Lead::State(State::Ok), Cell::muted("up to date")),
                None => (Lead::State(State::Ok), Cell::muted("pinned rev not cached")),
            }
        }
        other => (
            Lead::Marker(Marker::Blocked),
            Cell::tone(other.to_string(), Tone::Warn),
        ),
    }
}

/// One `[[upstream]]` as JSON, and the warnings reading it raised.
#[allow(clippy::too_many_arguments)]
fn source_json(
    ctx: &Context,
    store: &Store,
    root: &Path,
    entry: &Upstream,
    alias: &str,
    lock: &Lock,
    baseline: &[Diagnostic],
    refreshed: bool,
) -> (Value, Vec<Diagnostic>) {
    let pinned = lock
        .upstream
        .iter()
        .find(|r| r.alias == alias)
        .map(|r| r.rev.clone());
    let mut json = json!({
        "name": alias,
        "alias": alias,
        "url": entry.url,
        "follow": entry.follow,
        "rev": pinned,
        "head": Value::Null,
        "behind": Value::Null,
        "changed": Value::Null,
        "state": "error",
        "detail": Value::Null,
        "checked_at": Value::Null,
        "imports": entry.import,
        "trust": entry.trust,
        "scripts": entry.scripts,
        "items": [],
        "pull_blockers": [],
        "refreshed": refreshed,
    });
    let source = match source_of(ctx, entry) {
        Ok(s) => s,
        Err(d) => {
            json["detail"] = json!(d.message);
            return (json, vec![d]);
        }
    };
    json["kind"] = json!(source.kind_name());
    json["checked_at"] = json!(store.checked_at(&source).map(dots_engine::rfc3339));
    let (resolved, how, mut warnings) = reach(store, &source, None);
    json["state"] = json!(how.word());
    let Some(resolved) = resolved else {
        json["detail"] = json!(warnings.first().map(|d| d.message.clone()));
        return (json, warnings);
    };
    // A fetch that failed is told once, as the state; the warning stays for the record.
    json["head"] = json!(resolved.commit);
    if how == Reach::Stale {
        json["detail"] = json!(warnings.first().map(|d| d.message.clone()));
    }
    json["checked_at"] = json!(store.checked_at(&source).map(dots_engine::rfc3339));
    if let Some(pin) = &pinned {
        json["behind"] = json!(store.count_between(&resolved, pin, &resolved.commit));
    }
    let changes = changes_since_lock(store, &resolved, lock, alias);
    let moved = pinned.as_deref().is_some_and(|p| p != resolved.commit);
    json["changed"] = json!(if moved {
        changes.iter().filter(|c| c.change != Kind::Same).count()
    } else {
        0
    });
    json["items"] = json!(
        changes
            .iter()
            .map(|c| json!({
                "item": c.item,
                "kind": c.kind.noun(),
                "name": c.name,
                "change": if moved { c.change.word() } else { "same" },
            }))
            .collect::<Vec<_>>()
    );
    // What a pull to the head would stop on.
    if moved {
        let mut candidate = lock.clone();
        if let Some(r) = candidate.upstream.iter_mut().find(|r| r.alias == alias) {
            r.rev = resolved.commit.clone();
        }
        let (_, found) = crate::pull::problems(ctx, root, &candidate);
        let new: Vec<&Diagnostic> = found
            .iter()
            .filter(|d| {
                !baseline
                    .iter()
                    .any(|b| b.code == d.code && b.message == d.message)
            })
            .collect();
        json["pull_blockers"] = json!(
            new.iter()
                .map(|d| json!({ "code": d.code, "message": d.message }))
                .collect::<Vec<_>>()
        );
    }
    warnings.retain(|d| d.code == "source-cache-stale" || d.code == "source-entry-skipped");
    (json, warnings)
}
