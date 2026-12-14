//! `dots edit <target> [--kind <kind>] [--machine] [--write --expect <sha|none>]`.
//!
//! A target (a package, `<pkg>:<relpath>`, a bundle, an override address, a todo id or
//! `machine`) resolves to one file ([`resolve`], design D1). Then one of three modes runs on it:
//! `--json` reads it, no flag opens an editor, `--write` replaces it (a later step of the
//! `cli-edit` change; for now it reports `not-implemented`).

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
}

// ------------------------------------------------------------------ resolution

/// Resolve `target` (D1). `Err` is the finished failure report.
pub fn resolve(
    ctx: &Context,
    rc: &RepoCtx,
    args: &EditArgs<'_>,
) -> Result<Resolved, Box<Report>> {
    let target = args.target;
    let allows = |k: EditKind| args.kind.is_none_or(|w| w == k);
    let repo = &rc.repo;
    let mut found: Vec<Resolved> = Vec::new();
    let mut suggestion: Option<String> = None;

    let package = |name: &str| -> Option<Resolved> {
        let p = repo.packages.get(name)?;
        Some(resolved(
            ctx,
            EditKind::Package,
            p.dir.join("package.toml"),
            format!("pkg:{name}"),
            format!("package `{name}`"),
        ))
    };
    let bundle = |name: &str| -> Option<Resolved> {
        let b = repo.bundles.get(name)?;
        let path = match &b.followed {
            Some(f) => upstream_dir(ctx, &f.alias, &f.rev).join(&b.path),
            None => rc.m.root.join(&b.path),
        };
        Some(resolved(
            ctx,
            EditKind::Bundle,
            path,
            format!("bundle:{name}"),
            format!("bundle `{name}`"),
        ))
    };

    let head_of = |t: &str| t.split_once(':').map(|(h, _)| h.to_string());
    let head = head_of(target);
    let prefix = head
        .as_deref()
        .is_some_and(|h| ADDRESS_PREFIXES.contains(&h));
    let alias = head
        .as_deref()
        .is_some_and(|h| repo.follows.upstreams.iter().any(|u| u.alias == h));

    if target == "machine" && args.kind.is_none_or(|k| matches!(k, EditKind::Machine | EditKind::Package | EditKind::Bundle)) {
        // Rule 2: the machine file, unless a package or bundle is also named `machine`.
        if allows(EditKind::Machine) {
            found.push(machine_file(ctx));
        }
        if allows(EditKind::Package) {
            found.extend(package("machine"));
        }
        if allows(EditKind::Bundle) {
            found.extend(bundle("machine"));
        }
    } else if head.is_some() && (prefix || alias) || args.kind == Some(EditKind::Override) {
        // Rule 3 (and `--kind override`, which also takes `<pkg>/<part>` and bare names).
        if allows(EditKind::Override) {
            match override_for(ctx, rc, target, args.machine)? {
                Ok(r) => found.push(r),
                Err(s) => suggestion = s,
            }
        }
        // Rule 4 still applies when the alias is also a package name.
        if !prefix
            && head.as_deref().is_some_and(|h| repo.packages.contains_key(h))
            && allows(EditKind::File)
        {
            found.extend(file_in_package(ctx, repo, target)?);
        }
    } else if let Some((pkg, rest)) = target.split_once(':') {
        // Rule 4: a file of a package.
        if allows(EditKind::File) && repo.packages.contains_key(pkg) {
            found.extend(file_in_package(ctx, repo, &format!("{pkg}:{rest}"))?);
        } else if let Some(s) = suggest(pkg, repo.packages.keys().map(String::as_str)) {
            suggestion = Some(format!("{s}:{rest}"));
        }
    } else if let Some((pkg, id)) = target.split_once('/') {
        // Rule 5: a manual action.
        if allows(EditKind::Todo)
            && let Some(p) = repo.packages.get(pkg)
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
            let ids: Vec<String> = repo
                .packages
                .values()
                .flat_map(|p| p.manual.iter().map(|a| a.full_id()))
                .collect();
            suggestion = suggest(target, ids.iter().map(String::as_str));
        }
    } else {
        // Rule 6: a bare name is a package or a bundle.
        if allows(EditKind::Package) {
            found.extend(package(target));
        }
        if allows(EditKind::Bundle) {
            found.extend(bundle(target));
        }
        if found.is_empty() {
            suggestion = suggest(
                target,
                repo.packages
                    .keys()
                    .chain(repo.bundles.keys())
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
            let choices: Vec<&str> = found.iter().map(|r| kind_name(r.kind)).collect();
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
    Ok(Ok(r))
}

/// `<pkg>:<relpath>`: a file inside the package's own directory.
fn file_in_package(
    ctx: &Context,
    repo: &dots_model::Repo,
    target: &str,
) -> Result<Option<Resolved>, Box<Report>> {
    let Some((pkg, rel)) = target.split_once(':') else {
        return Ok(None);
    };
    let Some(p) = repo.packages.get(pkg) else {
        return Ok(None);
    };
    let path = contained_path(&p.dir, rel, target)?;
    let mut r = resolved(
        ctx,
        EditKind::File,
        path,
        file_hint(p, pkg, rel),
        format!("file `{target}`"),
    );
    r.label = format!("file `{target}`");
    Ok(Some(r))
}

/// The override address for a package file: `pkg:<name>/file:<dst>` when a `files` entry uses
/// it as its source, otherwise the package.
fn file_hint(p: &Package, pkg: &str, rel: &str) -> String {
    let rel = rel.trim_start_matches("./");
    for f in &p.files {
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
                (
                    "suggestion",
                    " It is a directory; name a file inside it.",
                ),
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
    let rc = match load_repo(ctx, None) {
        Ok(rc) => rc,
        Err((errors, warnings)) => {
            let mut r = Report::failure("edit", ExitCode::Error, errors);
            r.warnings = warnings;
            return r;
        }
    };
    let mut report = match go(ctx, &rc, args) {
        Ok(r) => r,
        Err(r) => *r,
    };
    let mut w = rc.m.warnings.clone();
    w.append(&mut report.warnings);
    report.warnings = w;
    report
}

fn go(ctx: &Context, rc: &RepoCtx, args: &EditArgs<'_>) -> Result<Report, Box<Report>> {
    let r = resolve(ctx, rc, args)?;
    if args.write {
        if r.read_only {
            return Err(followed_error(args.target, &r));
        }
        let _ = args.expect;
        return Ok(Report::not_implemented("edit"));
    }
    if ctx.opts.json {
        return read(args.target, &r);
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
    let untouched = created
        && std::fs::read_to_string(path).is_ok_and(|t| Some(t) == r.scaffold);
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
