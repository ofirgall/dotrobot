//! `dots edit <target> [--kind <kind>] [--machine] [--write --expect <sha|none>]`.
//!
//! A target (a package, `<pkg>:<relpath>`, a bundle, an override address, a todo id or
//! `machine`) resolves to one file ([`resolve`], design D1). Then one of three modes runs on it:
//! `--json` reads it, no flag opens an editor, `--write` replaces it ([`write`]).

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use dots_core::report::Diagnostic;
use dots_core::{ExitCode, Report, Tone};
use dots_facts::suggest;
use dots_model::{Address, Package, Scope};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::app::Context;
use crate::cli::EditKind;
use crate::context::{RepoCtx, load_repo};
use crate::override_files::{override_target, scaffold};

/// The largest file `dots edit` reads or writes.
pub const MAX_BYTES: u64 = 1024 * 1024;

/// The parsed arguments of `dots edit`.
#[derive(Debug)]
pub struct EditArgs<'a> {
    pub target: &'a str,
    pub kind: Option<EditKind>,
    pub machine: bool,
    pub write: bool,
    pub expect: Option<&'a str>,
}

/// Prefixes that make a target an override address (D1 rule 3).
const ADDRESS_PREFIXES: [&str; 6] = ["pkg", "bundle", "provider", "priority", "repo", "upstream"];

pub fn kind_name(k: EditKind) -> &'static str {
    match k {
        EditKind::Package => "package",
        EditKind::File => "file",
        EditKind::Bundle => "bundle",
        EditKind::Override => "override",
        EditKind::Todo => "todo",
        EditKind::Machine => "machine",
    }
}

fn fail(d: Diagnostic) -> Box<Report> {
    Box::new(Report::failure("edit", ExitCode::Error, vec![d]))
}

/// One file a target can mean.
#[derive(Debug, Clone)]
pub struct Resolved {
    pub kind: EditKind,
    /// The absolute path; the only path a write may touch.
    pub path: PathBuf,
    /// What a missing override file starts with.
    pub scaffold: Option<String>,
    /// In a followed upstream's checkout: readable, not editable.
    pub read_only: bool,
    /// The override address that edits the same object (for `edit-followed-item`).
    pub hint_address: String,
    /// How the match is named in `edit-ambiguous-target`.
    pub label: String,
    /// Missing parent folders of `path` may be created, but only below this folder (the
    /// package directory, or the overrides folder). `None`: the parent must already exist.
    pub create_root: Option<PathBuf>,
}

// ------------------------------------------------------------------ resolution

/// Where one package lives, and its parsed form when the repo loaded.
type PackageLoc<'a> = (PathBuf, Option<&'a Package>);

/// The names a target can refer to: built from the loaded repo, or (when the repo does not
/// load) from the folders alone, so a broken `package.toml` can still be opened (design D10).
/// A name maps to a list so that duplicate directories on disk stay visible as ambiguity.
pub struct Lookup<'a> {
    /// The repo root.
    pub root: PathBuf,
    /// The loaded repo; `None` when it failed to load.
    rc: Option<&'a RepoCtx>,
    packages: BTreeMap<String, Vec<PackageLoc<'a>>>,
    bundles: BTreeMap<String, Vec<PathBuf>>,
    /// Followed upstream aliases (always empty without a loaded repo).
    aliases: Vec<String>,
    /// Why the repo does not load; empty for a loaded repo.
    pub load_errors: Vec<Diagnostic>,
}

impl<'a> Lookup<'a> {
    /// From the loaded repo.
    pub fn loaded(ctx: &Context, rc: &'a RepoCtx) -> Lookup<'a> {
        let mut packages: BTreeMap<String, Vec<PackageLoc<'a>>> = BTreeMap::new();
        for (name, p) in &rc.repo.packages {
            packages
                .entry(name.clone())
                .or_default()
                .push((p.dir.clone(), Some(p)));
        }
        let mut bundles: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
        for (name, b) in &rc.repo.bundles {
            let path = match &b.followed {
                Some(f) => upstream_dir(ctx, &f.alias, &f.rev).join(&b.path),
                None => rc.m.root.join(&b.path),
            };
            bundles.entry(name.clone()).or_default().push(path);
        }
        Lookup {
            root: rc.m.root.clone(),
            rc: Some(rc),
            packages,
            bundles,
            aliases: rc
                .repo
                .follows
                .upstreams
                .iter()
                .map(|u| u.alias.clone())
                .collect(),
            load_errors: Vec::new(),
        }
    }

    /// From the folders under `root`, with the same discovery rules as loading (any depth, a
    /// directory with `package.toml` is a package, `*.toml` under `bundles/` is a bundle),
    /// without parsing anything.
    pub fn scan(root: &Path, load_errors: Vec<Diagnostic>) -> Lookup<'a> {
        let mut packages: BTreeMap<String, Vec<PackageLoc<'a>>> = BTreeMap::new();
        for (name, dir) in dots_model::walk_packages(&root.join("packages")).packages {
            packages.entry(name).or_default().push((dir, None));
        }
        let mut bundles: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
        for (name, path) in dots_model::walk_bundles(&root.join("bundles")) {
            bundles.entry(name).or_default().push(path);
        }
        Lookup {
            root: root.to_path_buf(),
            rc: None,
            packages,
            bundles,
            aliases: Vec::new(),
            load_errors,
        }
    }

    fn is_broken(&self) -> bool {
        self.rc.is_none()
    }

    fn package(&self, ctx: &Context, name: &str) -> Vec<Resolved> {
        let Some(list) = self.packages.get(name) else {
            return Vec::new();
        };
        list.iter()
            .map(|(dir, _)| {
                let label = if list.len() > 1 {
                    format!("package `{name}` ({})", self.rel(dir))
                } else {
                    format!("package `{name}`")
                };
                resolved(
                    ctx,
                    EditKind::Package,
                    dir.join("package.toml"),
                    format!("pkg:{name}"),
                    label,
                )
            })
            .collect()
    }

    fn bundle(&self, ctx: &Context, name: &str) -> Vec<Resolved> {
        let Some(list) = self.bundles.get(name) else {
            return Vec::new();
        };
        list.iter()
            .map(|path| {
                let label = if list.len() > 1 {
                    format!("bundle `{name}` ({})", self.rel(path))
                } else {
                    format!("bundle `{name}`")
                };
                resolved(
                    ctx,
                    EditKind::Bundle,
                    path.clone(),
                    format!("bundle:{name}"),
                    label,
                )
            })
            .collect()
    }

    fn rel(&self, p: &Path) -> String {
        p.strip_prefix(&self.root)
            .unwrap_or(p)
            .display()
            .to_string()
    }

    /// The loaded repo, or `edit-repo-broken` for `target` (overrides and todo ids need it).
    fn need_repo(&self, target: &str) -> Result<&'a RepoCtx, Box<Report>> {
        self.rc.ok_or_else(|| {
            let detail = self.load_errors.first().map_or_else(
                || "an unknown problem".to_string(),
                |d| d.message.trim_end_matches('.').to_string(),
            );
            let d = Diagnostic::from_code(
                "edit-repo-broken",
                &[("target", target), ("detail", &detail)],
            );
            let mut errors = vec![d];
            errors.extend(self.load_errors.iter().cloned());
            Box::new(Report::failure("edit", ExitCode::Error, errors))
        })
    }
}

/// Resolve `target` (D1). `Err` is the finished failure report.
pub fn resolve(
    ctx: &Context,
    lookup: &Lookup<'_>,
    args: &EditArgs<'_>,
) -> Result<Resolved, Box<Report>> {
    let target = args.target;
    let allows = |k: EditKind| args.kind.is_none_or(|w| w == k);
    let mut found: Vec<Resolved> = Vec::new();
    let mut suggestion: Option<String> = None;

    let head_of = |t: &str| t.split_once(':').map(|(h, _)| h.to_string());
    let head = head_of(target);
    let prefix = head
        .as_deref()
        .is_some_and(|h| ADDRESS_PREFIXES.contains(&h));
    let alias = head
        .as_deref()
        .is_some_and(|h| lookup.aliases.iter().any(|a| a == h));

    if lookup.is_broken() && matches!(args.kind, Some(EditKind::Override | EditKind::Todo)) {
        lookup.need_repo(target)?;
    }

    if target == "machine"
        && args
            .kind
            .is_none_or(|k| matches!(k, EditKind::Machine | EditKind::Package | EditKind::Bundle))
    {
        // Rule 2: the machine file, unless a package or bundle is also named `machine`.
        if allows(EditKind::Machine) {
            found.push(machine_file(ctx));
        }
        if allows(EditKind::Package) {
            found.extend(lookup.package(ctx, "machine"));
        }
        if allows(EditKind::Bundle) {
            found.extend(lookup.bundle(ctx, "machine"));
        }
    } else if head.is_some() && (prefix || alias) || args.kind == Some(EditKind::Override) {
        // Rule 3 (and `--kind override`, which also takes `<pkg>/<part>` and bare names).
        if allows(EditKind::Override) {
            let rc = lookup.need_repo(target)?;
            match override_for(ctx, rc, target, args.machine)? {
                Ok(r) => found.push(r),
                Err(s) => suggestion = s,
            }
        }
        // Rule 4 still applies when the alias is also a package name.
        if !prefix
            && head
                .as_deref()
                .is_some_and(|h| lookup.packages.contains_key(h))
            && allows(EditKind::File)
        {
            found.extend(file_in_package(ctx, lookup, target)?);
        }
    } else if let Some((pkg, rest)) = target.split_once(':') {
        // Rule 4: a file of a package.
        if allows(EditKind::File) && lookup.packages.contains_key(pkg) {
            found.extend(file_in_package(ctx, lookup, &format!("{pkg}:{rest}"))?);
        } else if let Some(s) = suggest(pkg, lookup.packages.keys().map(String::as_str)) {
            suggestion = Some(format!("{s}:{rest}"));
        }
    } else if let Some((pkg, id)) = target.split_once('/') {
        // Rule 5: a manual action.
        if allows(EditKind::Todo) {
            let rc = lookup.need_repo(target)?;
            if let Some(p) = rc.repo.packages.get(pkg)
                && let Some(a) = p.manual.iter().find(|a| a.id == id)
                && a.path.is_file()
            {
                found.push(resolved(
                    ctx,
                    EditKind::Todo,
                    a.path.clone(),
                    format!("pkg:{pkg}"),
                    format!("todo `{pkg}/{id}`"),
                ));
            } else {
                let ids: Vec<String> = rc
                    .repo
                    .packages
                    .values()
                    .flat_map(|p| p.manual.iter().map(|a| a.full_id()))
                    .collect();
                suggestion = suggest(target, ids.iter().map(String::as_str));
            }
        }
    } else {
        // Rule 6: a bare name is a package or a bundle.
        if allows(EditKind::Package) {
            found.extend(lookup.package(ctx, target));
        }
        if allows(EditKind::Bundle) {
            found.extend(lookup.bundle(ctx, target));
        }
        if found.is_empty() {
            suggestion = suggest(
                target,
                lookup
                    .packages
                    .keys()
                    .chain(lookup.bundles.keys())
                    .map(String::as_str),
            );
        }
    }

    match found.len() {
        1 => Ok(found.remove(0)),
        0 => {
            let sug = suggestion
                .map(|s| format!(" Did you mean `{s}`?"))
                .unwrap_or_default();
            Err(fail(Diagnostic::from_code(
                "edit-unknown-target",
                &[("target", target), ("suggestion", &sug)],
            )))
        }
        _ => {
            let matches: Vec<&str> = found.iter().map(|r| r.label.as_str()).collect();
            let mut choices: Vec<&str> = found.iter().map(|r| kind_name(r.kind)).collect();
            choices.dedup();
            Err(fail(Diagnostic::from_code(
                "edit-ambiguous-target",
                &[
                    ("target", target),
                    ("matches", &matches.join(", ")),
                    ("choices", &choices.join("|")),
                ],
            )))
        }
    }
}

fn upstreams_root(ctx: &Context) -> PathBuf {
    ctx.dirs.data.join("upstreams")
}

fn upstream_dir(ctx: &Context, alias: &str, rev: &str) -> PathBuf {
    upstreams_root(ctx).join(alias).join(rev)
}

/// A followed item's files live under `<data>/upstreams/`.
fn in_upstreams(ctx: &Context, path: &Path) -> bool {
    let root = upstreams_root(ctx);
    if path.starts_with(&root) {
        return true;
    }
    match (path.canonicalize(), root.canonicalize()) {
        (Ok(p), Ok(r)) => p.starts_with(r),
        _ => false,
    }
}

fn resolved(
    ctx: &Context,
    kind: EditKind,
    path: PathBuf,
    hint_address: String,
    label: String,
) -> Resolved {
    Resolved {
        kind,
        read_only: in_upstreams(ctx, &path),
        path,
        scaffold: None,
        hint_address,
        label,
        create_root: None,
    }
}

fn machine_file(ctx: &Context) -> Resolved {
    let path = ctx.dirs.machine_toml(ctx.opts.machine_config.as_deref());
    resolved(
        ctx,
        EditKind::Machine,
        path,
        "machine".into(),
        "the machine file".into(),
    )
}

/// An override address as the file `dots override edit` would use. The outer `Err` is a hard
/// failure (a malformed address); the inner one is "nothing there", with a suggestion.
#[allow(clippy::type_complexity)]
fn override_for(
    ctx: &Context,
    rc: &RepoCtx,
    target: &str,
    machine: bool,
) -> Result<Result<Resolved, Option<String>>, Box<Report>> {
    let addr = crate::show::parse_in("edit", target, &rc.repo)?;
    let Some(info) = rc.repo.effective.clone() else {
        return Ok(Err(None));
    };
    // `<alias>:<name>` is an item of a followed upstream; its overrides sit under the local key.
    let addr = match addr {
        Address::Item { alias, name, sub } => {
            let key = format!("{alias}:{name}");
            if let Some(k) = rc.repo.followed_package(&key) {
                Address::Pkg {
                    name: k.to_string(),
                    sub,
                }
            } else if let Some(k) = rc.repo.followed_bundle(&key) {
                Address::Bundle {
                    name: k.to_string(),
                    sub,
                }
            } else {
                Address::Item { alias, name, sub }
            }
        }
        a => a,
    };
    let Some((scope, path)) = override_target(ctx, &rc.m.root, &info, &addr, machine) else {
        return Ok(Err(info.suggest_object(&addr.object())));
    };
    let _: Scope = scope;
    let mut r = resolved(
        ctx,
        EditKind::Override,
        path,
        addr.object(),
        format!("override `{addr}`"),
    );
    r.scaffold = Some(scaffold(&addr));
    r.create_root = r
        .path
        .ancestors()
        .skip(1)
        .find(|a| a.file_name().is_some_and(|n| n == "overrides"))
        .map(Path::to_path_buf);
    Ok(Ok(r))
}

/// `<pkg>:<relpath>`: a file inside the package's own directory.
fn file_in_package(
    ctx: &Context,
    lookup: &Lookup<'_>,
    target: &str,
) -> Result<Vec<Resolved>, Box<Report>> {
    let Some((pkg, rel)) = target.split_once(':') else {
        return Ok(Vec::new());
    };
    let Some(list) = lookup.packages.get(pkg) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for (dir, parsed) in list {
        let path = contained_path(dir, rel, target)?;
        let mut r = resolved(
            ctx,
            EditKind::File,
            path,
            file_hint(*parsed, pkg, rel),
            format!("file `{target}`"),
        );
        if list.len() > 1 {
            r.label = format!("file `{target}` ({})", lookup.rel(dir));
        }
        r.create_root = Some(dir.clone());
        out.push(r);
    }
    Ok(out)
}

/// The override address for a package file: `pkg:<name>/file:<dst>` when a `files` entry uses
/// it as its source, otherwise the package (always, when the package did not parse).
fn file_hint(p: Option<&Package>, pkg: &str, rel: &str) -> String {
    let rel = rel.trim_start_matches("./");
    for f in p.map_or(&[][..], |p| &p.files[..]) {
        if f.src.as_deref() == Some(rel)
            && let Some(dots_model::PlatformString::Plain(dst)) = &f.dst
        {
            return format!("pkg:{pkg}/file:{dst}");
        }
    }
    format!("pkg:{pkg}")
}

/// Join `rel` onto the package directory `dir`, refusing anything that leaves it: an absolute
/// path, a `..` component, or (after resolving symlinks in the deepest part that exists) a
/// location outside the canonical package directory. The file itself may not exist yet.
pub fn contained_path(dir: &Path, rel: &str, target: &str) -> Result<PathBuf, Box<Report>> {
    let outside = || {
        fail(Diagnostic::from_code(
            "edit-outside-target",
            &[("target", target)],
        ))
    };
    if rel.is_empty() {
        return Err(fail(Diagnostic::from_code(
            "edit-unknown-target",
            &[("target", target), ("suggestion", "")],
        )));
    }
    let rel_path = Path::new(rel);
    if rel_path.is_absolute() || rel.starts_with(['/', '\\']) {
        return Err(outside());
    }
    for c in rel_path.components() {
        match c {
            Component::Normal(_) | Component::CurDir => {}
            _ => return Err(outside()),
        }
    }
    let joined = dir.join(rel_path);
    let canon_dir = dir.canonicalize().map_err(|_| outside())?;
    // Canonicalize the deepest ancestor that exists (a dangling link counts as existing, and
    // cannot be resolved: refuse it), then put the missing tail back.
    let mut tail: Vec<&std::ffi::OsStr> = Vec::new();
    let mut cur: &Path = &joined;
    let base = loop {
        if std::fs::symlink_metadata(cur).is_ok() {
            break cur.canonicalize().map_err(|_| outside())?;
        }
        match (cur.file_name(), cur.parent()) {
            (Some(n), Some(p)) => {
                tail.push(n);
                cur = p;
            }
            _ => return Err(outside()),
        }
    };
    let mut real = base;
    for n in tail.iter().rev() {
        real.push(n);
    }
    if !real.starts_with(&canon_dir) {
        return Err(outside());
    }
    if real.is_dir() {
        return Err(fail(Diagnostic::from_code(
            "edit-unknown-target",
            &[
                ("target", target),
                ("suggestion", " It is a directory; name a file inside it."),
            ],
        )));
    }
    Ok(joined)
}

// ------------------------------------------------------------------ reading

/// The file's text and sha, or `None` when it does not exist. Refuses non-UTF-8 content and
/// files over 1 MiB (the size is checked before the file is read).
pub fn read_text(path: &Path, target: &str) -> Result<Option<(String, String)>, Box<Report>> {
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(io_failure(path, &e)),
    };
    if meta.len() > MAX_BYTES {
        return Err(fail(Diagnostic::from_code(
            "edit-too-large",
            &[("target", target)],
        )));
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(MAX_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|e| io_failure(path, &e))?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(fail(Diagnostic::from_code(
            "edit-too-large",
            &[("target", target)],
        )));
    }
    let sha = sha_hex(&bytes);
    match String::from_utf8(bytes) {
        Ok(text) => Ok(Some((text, sha))),
        Err(_) => Err(fail(Diagnostic::from_code(
            "edit-not-text",
            &[("target", target)],
        ))),
    }
}

fn io_failure(path: &Path, e: &std::io::Error) -> Box<Report> {
    let msg = format!("cannot read {}: {e}", path.display());
    fail(Diagnostic::from_code(
        "usage-error",
        &[("detail", &msg), ("help", "dots edit --help")],
    ))
}

pub fn sha_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// `toml`, `markdown`, `json`, `yaml` or `text`, from the file name.
pub fn language(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("toml") => "toml",
        Some("md" | "markdown") => "markdown",
        Some("json") => "json",
        Some("yml" | "yaml") => "yaml",
        _ => "text",
    }
}

// ------------------------------------------------------------------ run

pub fn run(ctx: &Context, args: &EditArgs<'_>) -> Report {
    match load_repo(ctx, None) {
        Ok(rc) => {
            let lookup = Lookup::loaded(ctx, &rc);
            let mut report = match go(ctx, &lookup, args) {
                Ok(r) => r,
                Err(r) => *r,
            };
            let mut w = rc.m.warnings.clone();
            w.append(&mut report.warnings);
            report.warnings = w;
            report
        }
        Err((errors, warnings)) => {
            // The repo does not load: package, bundle, package-file and machine targets still
            // resolve from the folders (D10), if the root is there at all.
            let root = crate::context::find_root(ctx);
            if !root.join("dots.toml").is_file() {
                let mut r = Report::failure("edit", ExitCode::Error, errors);
                r.warnings = warnings;
                return r;
            }
            let lookup = Lookup::scan(&root, errors);
            let mut report = match go(ctx, &lookup, args) {
                Ok(r) => r,
                Err(r) => *r,
            };
            let mut w = warnings;
            w.append(&mut report.warnings);
            report.warnings = w;
            report
        }
    }
}

fn go(ctx: &Context, lookup: &Lookup<'_>, args: &EditArgs<'_>) -> Result<Report, Box<Report>> {
    let r = resolve(ctx, lookup, args)?;
    if args.write {
        if r.read_only {
            return Err(followed_error(args.target, &r));
        }
        return write(ctx, &lookup.root, args, &r);
    }
    if ctx.opts.json {
        let mut report = read(args.target, &r)?;
        // Why the repo does not load, so the page can show it beside the file.
        report.warnings.extend(lookup.load_errors.iter().cloned());
        return Ok(report);
    }
    if r.read_only {
        return Err(followed_error(args.target, &r));
    }
    open_editor(ctx, args.target, &r)
}

fn followed_error(target: &str, r: &Resolved) -> Box<Report> {
    fail(Diagnostic::from_code(
        "edit-followed-item",
        &[("target", target), ("address", &r.hint_address)],
    ))
}

fn read(target: &str, r: &Resolved) -> Result<Report, Box<Report>> {
    let read = read_text(&r.path, target)?;
    let (exists, content, sha) = match read {
        Some((text, sha)) => (true, text, Some(sha)),
        None => (false, r.scaffold.clone().unwrap_or_default(), None),
    };
    let data = json!({
        "target": target,
        "kind": kind_name(r.kind),
        "path": r.path.display().to_string(),
        "exists": exists,
        "read_only": r.read_only,
        "language": language(&r.path),
        "content": content,
        "sha": sha,
    });
    let headline = format!(
        "{} {}{}",
        kind_name(r.kind),
        r.path.display(),
        match (exists, r.read_only) {
            (false, _) => " (does not exist yet)",
            (true, true) => " (read-only: followed upstream)",
            _ => "",
        }
    );
    Ok(Report::ok("edit", data).with_headline(Tone::Info, headline))
}

fn open_editor(ctx: &Context, target: &str, r: &Resolved) -> Result<Report, Box<Report>> {
    // Refuse what cannot be edited as text before the editor opens it.
    read_text(&r.path, target)?;
    let path = &r.path;
    let created = r.scaffold.is_some() && !path.exists();
    if created {
        let text = r.scaffold.clone().unwrap_or_default();
        let made = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(path, text));
        if let Err(e) = made {
            let msg = format!("cannot create {}: {e}", path.display());
            return Err(fail(Diagnostic::from_code(
                "usage-error",
                &[("detail", &msg), ("help", "dots edit --help")],
            )));
        }
    }
    let editor = ["VISUAL", "EDITOR"]
        .iter()
        .find_map(|v| std::env::var(v).ok().filter(|e| !e.trim().is_empty()))
        .unwrap_or_else(|| "vi".into());
    let status = Command::new("sh")
        .arg("-c")
        .arg(format!("{editor} \"$1\""))
        .arg("dots-editor")
        .arg(path)
        .status();
    let untouched = created && std::fs::read_to_string(path).is_ok_and(|t| Some(t) == r.scaffold);
    let ok = status.is_ok_and(|s| s.success());
    if created && (!ok || untouched) {
        let _ = std::fs::remove_file(path);
    }
    if !ok {
        return Err(fail(Diagnostic::from_code(
            "editor-failed",
            &[("editor", &editor)],
        )));
    }
    let mut data = json!({
        "target": target,
        "kind": kind_name(r.kind),
        "path": path.display().to_string(),
        "created": created && !untouched,
    });
    if untouched {
        return Ok(Report::ok("edit", data)
            .with_headline(Tone::Muted, "no changes; no override file was created"));
    }
    let mut report = Report::ok("edit", Value::Null);
    match load_repo(ctx, None) {
        Ok(_) => data["valid"] = json!(true),
        Err((errors, _)) => {
            data["valid"] = json!(false);
            report.warnings = errors;
        }
    }
    report.data = data;
    let verb = if created {
        "created and edited"
    } else {
        "edited"
    };
    Ok(report.with_headline(Tone::Ok, format!("{verb} {}", path.display())))
}

// ------------------------------------------------------------------ writing

fn usage_error(detail: &str) -> Box<Report> {
    let d = Diagnostic::from_code(
        "usage-error",
        &[("detail", detail), ("help", "dots edit --help")],
    );
    Box::new(Report::failure("edit", ExitCode::Usage, vec![d]))
}

/// `--expect` is `none` or a lowercase hex SHA-256; the sha is `None` for `none`.
fn parse_expect(e: Option<&str>) -> Result<Option<String>, Box<Report>> {
    match e {
        Some("none") => Ok(None),
        Some(h) if h.len() == 64 && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) => {
            Ok(Some(h.to_string()))
        }
        Some(other) => Err(usage_error(&format!(
            "--expect takes `none` or 64 lowercase hex digits, not `{other}`"
        ))),
        None => Err(usage_error("--write needs --expect <sha|none>")),
    }
}

/// The new content from stdin, read before any file is touched.
fn read_stdin(target: &str) -> Result<Vec<u8>, Box<Report>> {
    let mut bytes = Vec::new();
    std::io::stdin()
        .lock()
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| usage_error(&format!("cannot read stdin: {e}")))?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(fail(Diagnostic::from_code(
            "edit-too-large",
            &[("target", target)],
        )));
    }
    if std::str::from_utf8(&bytes).is_err() {
        return Err(fail(Diagnostic::from_code(
            "edit-not-text",
            &[("target", target)],
        )));
    }
    Ok(bytes)
}

/// The sha of the file's raw bytes, `None` when it is missing. Raw, so that a file that is not
/// text (or is large) can still be compared.
fn disk_sha(path: &Path) -> Result<Option<String>, Box<Report>> {
    match std::fs::read(path) {
        Ok(b) => Ok(Some(sha_hex(&b))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io_failure(path, &e)),
    }
}

fn conflict(target: &str, r: &Resolved, current: Option<String>) -> Box<Report> {
    let d = Diagnostic::from_code("edit-conflict", &[("target", target)]);
    let mut rep = Report::failure("edit", ExitCode::Error, vec![d]);
    rep.data = json!({
        "target": target,
        "kind": kind_name(r.kind),
        "path": r.path.display().to_string(),
        "current_sha": current,
    });
    Box::new(rep)
}

fn write_failure(path: &Path, e: &dyn std::fmt::Display) -> Box<Report> {
    let msg = format!("cannot write {}: {e}", path.display());
    fail(Diagnostic::from_code(
        "usage-error",
        &[("detail", &msg), ("help", "dots edit --help")],
    ))
}

/// Create the missing parents of `r.path`, only below `r.create_root`, and check that the real
/// parent is still inside it. Without a root the parent must exist.
fn prepare_parent(r: &Resolved) -> Result<(), Box<Report>> {
    let Some(parent) = r.path.parent() else {
        return Ok(());
    };
    if parent.is_dir() {
        return Ok(());
    }
    let Some(root) = &r.create_root else {
        return Err(write_failure(
            &r.path,
            &"its folder does not exist, and dots only creates folders for package files and overrides",
        ));
    };
    if !parent.starts_with(root) {
        return Err(fail(Diagnostic::from_code(
            "edit-outside-target",
            &[("target", &r.label)],
        )));
    }
    std::fs::create_dir_all(parent).map_err(|e| write_failure(&r.path, &e))?;
    let inside = match (parent.canonicalize(), root.canonicalize()) {
        (Ok(p), Ok(root)) => p.starts_with(root),
        _ => false,
    };
    if !inside {
        return Err(fail(Diagnostic::from_code(
            "edit-outside-target",
            &[("target", &r.label)],
        )));
    }
    Ok(())
}

/// `0o644` minus the process umask.
#[cfg(unix)]
fn new_file_mode() -> u32 {
    let mask = rustix::process::umask(rustix::fs::Mode::empty());
    rustix::process::umask(mask);
    u32::from(0o644 & !mask.bits())
}

/// Replace the file with `bytes`: a temp file in the same folder (fsynced, with the old file's
/// mode, or 0644 minus umask for a new one), a re-hash of the target against `before`, then a
/// rename over it. The temp file is removed on every failure. A symlink inside the package is
/// written through (its real target is replaced), so the link survives.
fn atomic_write(
    target: &str,
    r: &Resolved,
    bytes: &[u8],
    before: &Option<String>,
) -> Result<(), Box<Report>> {
    use std::io::Write;
    let path = &r.path;
    let dest = if std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
        path.canonicalize().map_err(|e| write_failure(path, &e))?
    } else {
        path.clone()
    };
    let dir = dest.parent().unwrap_or(Path::new("."));
    let name = dest
        .file_name()
        .map_or_else(|| "file".into(), |n| n.to_string_lossy().into_owned());
    let mut tmp = tempfile::Builder::new()
        .prefix(&format!(".{name}.dots-edit-"))
        .tempfile_in(dir)
        .map_err(|e| write_failure(path, &e))?;
    tmp.write_all(bytes)
        .and_then(|()| tmp.as_file().sync_all())
        .map_err(|e| write_failure(path, &e))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = match std::fs::metadata(&dest) {
            Ok(m) => m.permissions(),
            Err(_) => std::fs::Permissions::from_mode(new_file_mode()),
        };
        tmp.as_file()
            .set_permissions(perms)
            .map_err(|e| write_failure(path, &e))?;
    }
    let now = disk_sha(path)?;
    if now != *before {
        return Err(conflict(target, r, now));
    }
    tmp.persist(&dest)
        .map_err(|e| write_failure(path, &e.error))?;
    Ok(())
}

fn write(
    ctx: &Context,
    root: &Path,
    args: &EditArgs<'_>,
    r: &Resolved,
) -> Result<Report, Box<Report>> {
    let target = args.target;
    let expect = parse_expect(args.expect)?;
    let bytes = read_stdin(target)?;
    let before = disk_sha(&r.path)?;
    if before != expect {
        return Err(conflict(target, r, before));
    }
    prepare_parent(r)?;
    atomic_write(target, r, &bytes, &before)?;
    let created = before.is_none();
    let new_sha = sha_hex(&bytes);

    let collected = crate::lint_cmd::collect(ctx);
    let home = ctx.dirs.home.clone();
    let repo_root = Some(root.to_path_buf());
    let written = r.path.canonicalize().unwrap_or_else(|_| r.path.clone());
    let diagnostics: Vec<Value> = collected
        .errors
        .iter()
        .map(|d| ("error", d))
        .chain(collected.warnings.iter().map(|d| ("warning", d)))
        .filter_map(|(sev, d)| {
            let p = d.provenance.iter().find(|p| {
                p.file
                    .as_deref()
                    .is_some_and(|f| same_file(f, &written, repo_root.as_deref(), &home))
            })?;
            Some(json!({
                "severity": sev,
                "code": d.code,
                "message": d.message,
                "line": p.line,
                "col": p.col,
            }))
        })
        .collect();
    let n = diagnostics.len();
    let data = json!({
        "target": target,
        "kind": kind_name(r.kind),
        "path": r.path.display().to_string(),
        "exists": true,
        "read_only": false,
        "language": language(&r.path),
        "written": true,
        "created": created,
        "sha": new_sha,
        "valid": collected.loaded,
        "diagnostics": diagnostics,
    });
    let verb = if created { "created" } else { "saved" };
    let note = match n {
        0 => String::new(),
        1 => ", 1 diagnostic".to_string(),
        n => format!(", {n} diagnostics"),
    };
    let tone = if n == 0 && collected.loaded {
        Tone::Ok
    } else {
        Tone::Warn
    };
    Ok(Report::ok("edit", data).with_headline(tone, format!("{verb} {}{note}", r.path.display())))
}

/// Does a provenance `file` (absolute, `~/`-style, or relative to the repo root) name `written`?
fn same_file(file: &str, written: &Path, repo_root: Option<&Path>, home: &Path) -> bool {
    let p = if let Some(rest) = file.strip_prefix("~/") {
        home.join(rest)
    } else if Path::new(file).is_absolute() {
        PathBuf::from(file)
    } else if let Some(root) = repo_root {
        root.join(file)
    } else {
        PathBuf::from(file)
    };
    p == written || p.canonicalize().is_ok_and(|c| c == written)
}
