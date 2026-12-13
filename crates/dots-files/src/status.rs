//! Desired-state computation and drift observation.

use std::fs;
use std::path::{Path, PathBuf};

use dots_core::report::Diagnostic;

use crate::fsops::{LinkKind, lexists, sha256_hex};
use crate::ledger::{Ledger, Record};
use crate::model::{
    Action, BackupKind, FileState, FileStatus, FileStep, FilesCtx, Mode, Resolution, ResolvedFile,
};
use crate::render::render_layers;

/// Marker lines of an inject block.
pub fn block_markers(id: &str, comment: &str) -> (String, String) {
    (
        format!("{comment} >>> dots:{id} >>>"),
        format!("{comment} <<< dots:{id} <<<"),
    )
}

/// The body of the managed block, if present.
pub fn extract_block(text: &str, id: &str, comment: &str) -> Option<String> {
    let (open, close) = block_markers(id, comment);
    let lines: Vec<&str> = text.lines().collect();
    let s = lines
        .iter()
        .position(|l| l.trim_start().starts_with(&open))?;
    let e = lines[s + 1..].iter().position(|l| l.trim() == close)? + s + 1;
    Some(lines[s + 1..e].join("\n"))
}

fn gen_path(file: &ResolvedFile, ctx: &FilesCtx) -> std::path::PathBuf {
    let rel = file
        .dst
        .strip_prefix(&ctx.home)
        .map(Path::to_path_buf)
        .unwrap_or_else(|_| {
            file.dst
                .components()
                .filter(|c| matches!(c, std::path::Component::Normal(_)))
                .collect()
        });
    ctx.gen_dir().join(&file.package).join(rel)
}

#[cfg(unix)]
fn is_exec(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(p).is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_exec(_: &Path) -> bool {
    false
}

/// Compute the desired state of one file. On failure the step carries `error`.
pub fn build_step(file: &ResolvedFile, ctx: &FilesCtx) -> FileStep {
    let mut step = FileStep {
        package: file.package.clone(),
        dst: file.dst.clone(),
        mode: file.mode,
        action: Action::Unchanged,
        from: None,
        backup: BackupKind::None,
        link_target: None,
        gen_path: None,
        src: file.src.clone(),
        sha256: None,
        layers: file.layers.iter().map(|l| l.label.clone()).collect(),
        marker: None,
        comment: None,
        error: None,
        poke: file.poke,
        enforce: file.policy() == crate::model::Policy::Enforce,
        content: None,
        exec: file.mode == Mode::Render && file.layers.first().is_some_and(|l| is_exec(&l.path)),
        relink: false,
    };
    let fail = |step: &mut FileStep, d: Diagnostic| {
        step.action = Action::Failed;
        step.error = Some(d);
    };
    let read = |p: &Path| {
        fs::read(p).map_err(|e| {
            Diagnostic::from_code(
                "file-unreadable",
                &[
                    ("file", &p.display().to_string()),
                    ("detail", &e.to_string()),
                ],
            )
        })
    };
    match file.mode {
        Mode::Dir => {}
        Mode::Link => {
            let src = file.src.clone().unwrap_or_default();
            step.link_target = Some(match src.strip_prefix(&ctx.root) {
                Ok(rel) => ctx.active_dir().join(rel),
                Err(_) => src,
            });
        }
        // Points at the application's file itself, not through the active root.
        Mode::Reverse => step.link_target = file.src.clone(),
        Mode::Copy if file.inline.is_some() => {
            let b = file.inline.clone().unwrap_or_default();
            step.sha256 = Some(sha256_hex(&b));
            step.content = Some(b);
        }
        Mode::Copy => match read(file.src.as_deref().unwrap_or(Path::new(""))) {
            Ok(b) => {
                step.sha256 = Some(sha256_hex(&b));
                step.content = Some(b);
            }
            Err(d) => fail(&mut step, d),
        },
        Mode::Render => match render_layers(file, ctx) {
            Ok(text) => {
                let g = gen_path(file, ctx);
                step.sha256 = Some(sha256_hex(text.as_bytes()));
                step.content = Some(text.into_bytes());
                step.link_target = Some(g.clone());
                step.gen_path = Some(g);
            }
            Err(d) => fail(&mut step, d),
        },
        Mode::Terminfo => match read(file.src.as_deref().unwrap_or(Path::new(""))) {
            Ok(b) => step.sha256 = Some(sha256_hex(&b)),
            Err(d) => fail(&mut step, d),
        },
        Mode::Inject => match read(file.src.as_deref().unwrap_or(Path::new(""))) {
            Ok(b) => {
                let body = String::from_utf8_lossy(&b)
                    .trim_end_matches('\n')
                    .to_string();
                step.sha256 = Some(sha256_hex(body.as_bytes()));
                step.content = Some(body.into_bytes());
                step.marker = Some(file.package.clone());
                step.comment = Some(file.comment.clone());
            }
            Err(d) => fail(&mut step, d),
        },
    }
    step
}

/// State of a destination that is a hardlink of `target` (see `LinkKind::Hardlink`).
fn observe_hardlink(step: &FileStep, rec: &Record, target: &Path, ctx: &FilesCtx) -> FileState {
    let Some(h) = ctx.stats.hash(&step.dst) else {
        return FileState::Dangling;
    };
    if step.mode == Mode::Link {
        return if crate::fsops::same_content(&step.dst, target) {
            FileState::Ok
        } else {
            FileState::Modified
        };
    }
    match &rec.sha256 {
        Some(r) if *r != h => FileState::Modified,
        Some(r) if Some(r) != step.sha256.as_ref() => FileState::Stale,
        // The rendered file was rewritten (same content or not): the hardlink must be remade
        // to follow it.
        _ if !crate::fsops::same_content(&step.dst, target) => FileState::Stale,
        _ => FileState::Ok,
    }
}

/// A symlink among the parents of `dst` that dots does not own: writing there would land in
/// the link's target (`~/.config/ghostty` -> an old repo checkout). Directly under `home` is
/// exempt (`~/.config`, `~/Documents` are redirected on purpose, and by the OS on Windows), and
/// so is a parent that dots links itself: owned in the ledger, or itself a destination of
/// this plan (`planned`).
pub fn foreign_parent_link(
    dst: &Path,
    home: &Path,
    ledger: &Ledger,
    planned: &[&Path],
) -> Option<PathBuf> {
    let mut cur = dst.parent();
    while let Some(d) = cur {
        if d == home || !d.starts_with(home) || d.parent() == Some(home) {
            return None;
        }
        let is_link = fs::symlink_metadata(d).is_ok_and(|m| m.file_type().is_symlink());
        if is_link && !ledger.owned.values().any(|r| r.dst == d) && !planned.contains(&d) {
            return Some(d.to_path_buf());
        }
        cur = d.parent();
    }
    None
}

/// Where `dst` points when it is a symlink dots does not own, for modes that write INTO the
/// destination (inject). Writing there would land in the link's target (a `~/.zshrc` left by
/// GNU stow, pointing into the old repo). Owned: a `link`/`render` record for `dst` in the
/// ledger, or a link into dots' own state (the active tree, generated files).
pub fn foreign_symlink(dst: &Path, state: &Path, ledger: &Ledger) -> Option<PathBuf> {
    if !fs::symlink_metadata(dst).is_ok_and(|m| m.file_type().is_symlink()) {
        return None;
    }
    let target = fs::read_link(dst).ok()?;
    let abs = if target.is_absolute() {
        target.clone()
    } else {
        dst.parent().unwrap_or(Path::new("")).join(&target)
    };
    let owned = ledger
        .owned
        .values()
        .any(|r| r.dst == dst && matches!(r.mode, Mode::Link | Mode::Render));
    (!owned && !abs.starts_with(state)).then_some(target)
}

/// The destination is a symlink to a target other than the step's, and that target is exactly
/// the one the ledger recorded for the same package and destination: dots' own link, left
/// pointing at the old place of a package that has moved.
pub fn is_recorded_relink(step: &FileStep, rec: Option<&Record>) -> bool {
    let (Some(r), Some(want)) = (rec, step.link_target.as_deref()) else {
        return false;
    };
    matches!(step.mode, Mode::Link | Mode::Render)
        && r.package == step.package
        && r.link_target.is_some()
        && fs::symlink_metadata(&step.dst).is_ok_and(|m| m.file_type().is_symlink())
        && fs::read_link(&step.dst).ok() == r.link_target
        && r.link_target.as_deref() != Some(want)
}

/// Observe the on-disk state of a step's destination.
pub fn observe(step: &FileStep, rec: Option<&Record>, ctx: &FilesCtx) -> FileState {
    match observe_raw(step, rec, ctx) {
        FileState::Modified if step.enforce => FileState::Tampered,
        s => s,
    }
}

fn observe_raw(step: &FileStep, rec: Option<&Record>, ctx: &FilesCtx) -> FileState {
    let dst = &step.dst;
    match step.mode {
        Mode::Terminfo => {
            let name = dst.file_name().map(|n| n.to_string_lossy().into_owned());
            let (Some(name), Some(dir), Some(src)) = (name, dst.parent(), step.src.as_deref())
            else {
                return FileState::Missing;
            };
            let scratch = ctx
                .state
                .join(format!("terminfo-check-{}", std::process::id()));
            crate::terminfo::observe(ctx.tools.as_ref(), dir, &name, src, &scratch)
        }
        Mode::Dir => {
            if dst.is_dir() {
                FileState::Ok
            } else if lexists(dst) {
                FileState::Conflict
            } else {
                FileState::Missing
            }
        }
        Mode::Inject => {
            if foreign_symlink(dst, &ctx.state, &Ledger::load(&ctx.state)).is_some() {
                return FileState::Conflict;
            }
            let id = step.marker.as_deref().unwrap_or("");
            let c = step.comment.as_deref().unwrap_or("#");
            let Some(block) = fs::read_to_string(dst)
                .ok()
                .and_then(|t| extract_block(&t, id, c))
            else {
                return FileState::Missing;
            };
            let h = sha256_hex(block.as_bytes());
            if Some(&h) == step.sha256.as_ref() {
                FileState::Ok
            } else if rec.is_none_or(|r| r.sha256.as_ref() == Some(&h)) {
                FileState::Stale
            } else {
                FileState::Modified
            }
        }
        Mode::Reverse => {
            let Ok(meta) = fs::symlink_metadata(dst) else {
                return FileState::Missing;
            };
            if !meta.file_type().is_symlink() {
                // A file or directory in the repo where the link goes: dots backs it up first.
                return FileState::Conflict;
            }
            if fs::read_link(dst).ok() != step.link_target {
                return FileState::Conflict;
            }
            if dst.exists() {
                FileState::Ok
            } else {
                FileState::Dangling
            }
        }
        Mode::Link | Mode::Render => {
            let Ok(meta) = fs::symlink_metadata(dst) else {
                return FileState::Missing;
            };
            let target = step.link_target.as_deref().unwrap_or(Path::new(""));
            if meta.file_type().is_symlink() {
                if fs::read_link(dst).ok().as_deref() != Some(target) {
                    if !is_recorded_relink(step, rec) {
                        return FileState::Conflict;
                    }
                    // A moved package: the link is dots' own, only its target is out of date.
                    if step.mode == Mode::Link {
                        return FileState::Stale;
                    }
                    return match (ctx.stats.hash(dst), rec) {
                        (Some(h), Some(r)) if r.sha256.as_ref() != Some(&h) => FileState::Modified,
                        _ => FileState::Stale,
                    };
                }
                if step.mode == Mode::Link {
                    return if dst.exists() {
                        FileState::Ok
                    } else {
                        FileState::Dangling
                    };
                }
                let Some(h) = ctx.stats.hash(dst) else {
                    return FileState::Dangling;
                };
                match rec {
                    Some(r) if r.sha256.as_ref() != Some(&h) => FileState::Modified,
                    Some(r) if r.sha256 != step.sha256 => FileState::Stale,
                    Some(_) => FileState::Ok,
                    None if Some(&h) == step.sha256.as_ref() => FileState::Ok,
                    None => FileState::Stale,
                }
            } else if let Some(r) =
                rec.filter(|r| r.link_kind == LinkKind::Hardlink && meta.is_file())
            {
                // A hardlink made where symlinks are refused: it is the link while its
                // content is the target's. (A write by rename leaves it on the old file.)
                observe_hardlink(step, r, target, ctx)
            } else if meta.is_dir() || rec.is_none() {
                FileState::Conflict
            } else {
                FileState::Modified
            }
        }
        Mode::Copy => {
            let Ok(meta) = fs::symlink_metadata(dst) else {
                return FileState::Missing;
            };
            if !meta.is_file() {
                return FileState::Conflict;
            }
            let h = ctx.stats.hash(dst);
            match rec {
                None if h == step.sha256 => FileState::Ok,
                None => FileState::Conflict,
                Some(r) if r.sha256 != h => FileState::Modified,
                Some(r) if r.sha256 != step.sha256 => FileState::Stale,
                Some(_) => FileState::Ok,
            }
        }
    }
}

fn resolutions(step: &FileStep, state: FileState) -> (Option<String>, Vec<Resolution>) {
    let dst = step.dst.display();
    let res = |id: &str, command: String, description: &str| Resolution {
        id: id.into(),
        command,
        description: description.into(),
    };
    let adoptable = matches!(step.mode, Mode::Render | Mode::Copy);
    match state {
        FileState::Modified if adoptable => (
            Some(format!("run `dots adopt {dst}`")),
            vec![
                res(
                    "adopt",
                    format!("dots adopt {dst}"),
                    "write the app's changes back into a layer",
                ),
                res(
                    "adopt-machine",
                    format!("dots adopt {dst} --machine"),
                    "keep the changes for this machine only",
                ),
                res(
                    "overwrite",
                    "dots apply".into(),
                    "regenerate the file; your version is backed up first",
                ),
            ],
        ),
        FileState::Tampered => (
            Some(format!(
                "changed on disk, and its package enforces integrity; `dots apply` restores it, or name it with `dots adopt {dst}` to keep the change"
            )),
            vec![
                res(
                    "restore",
                    "dots apply".into(),
                    "put the repo's version back; yours is backed up first",
                ),
                res(
                    "adopt",
                    format!("dots adopt {dst}"),
                    "keep the change (you named this file, so adopt accepts it)",
                ),
            ],
        ),
        FileState::Modified => (
            Some("replaced by a regular file; run `dots apply` to relink".into()),
            vec![res(
                "relink",
                "dots apply".into(),
                "relink; the current file is backed up first",
            )],
        ),
        FileState::Conflict => (
            Some("exists and is not managed by dots; `dots apply` backs it up first".into()),
            vec![res(
                "replace",
                "dots apply".into(),
                "back it up to backup/<run-id>/ and replace it",
            )],
        ),
        FileState::Stale => (Some("a source changed; run `dots apply`".into()), vec![]),
        FileState::Dangling if step.mode == Mode::Reverse => (
            Some(format!(
                "{} does not exist yet; the link works once the application writes it",
                step.src.as_deref().unwrap_or(Path::new("")).display()
            )),
            vec![],
        ),
        FileState::Dangling => (
            Some("the link target is gone; run `dots roots` or `dots use`".into()),
            vec![],
        ),
        _ => (None, vec![]),
    }
}

/// The policy a record was written under; older ledgers without one fall back to what the
/// destination's path says.
pub fn record_policy(rec: &Record) -> crate::model::Policy {
    use crate::model::{Policy, path_hints_code};
    match rec.enforce {
        Some(true) => Policy::Enforce,
        Some(false) => Policy::Warn,
        None if path_hints_code(&rec.dst) => Policy::Enforce,
        None => Policy::Warn,
    }
}

/// The hash of what is on disk for `rec` right now, comparable with `rec.sha256`: the file's
/// content for copy and render, the managed block for inject. `None` when it is gone (or the
/// record has no content hash, as a link has not).
pub fn deployed_hash(rec: &Record, stats: &crate::stamp::StatCache) -> Option<String> {
    match rec.mode {
        Mode::Copy | Mode::Render => stats.hash(&rec.dst),
        Mode::Inject => {
            let real = dots_core::paths::canonicalize(&rec.dst).unwrap_or_else(|_| rec.dst.clone());
            let text = fs::read_to_string(real).ok()?;
            let block = extract_block(
                &text,
                rec.marker.as_deref().unwrap_or(""),
                rec.comment.as_deref().unwrap_or("#"),
            )?;
            Some(sha256_hex(block.as_bytes()))
        }
        _ => None,
    }
}

/// Drift status of every file.
pub fn status(files: &[ResolvedFile], ctx: &FilesCtx) -> Vec<FileStatus> {
    let ledger = Ledger::load(&ctx.state);
    let out = status_in(files, ctx, &ledger);
    ctx.stats.flush();
    out
}

fn status_in(files: &[ResolvedFile], ctx: &FilesCtx, ledger: &Ledger) -> Vec<FileStatus> {
    files
        .iter()
        .map(|f| {
            let step = build_step(f, ctx);
            let rec = ledger.get(&f.dst, f.mode, &f.package);
            if step.error.is_some() {
                return FileStatus {
                    package: step.package,
                    dst: step.dst,
                    mode: step.mode,
                    state: FileState::Stale,
                    hint: Some("the source cannot be rendered".into()),
                    resolutions: vec![],
                    error: step.error,
                };
            }
            let planned: Vec<&Path> = files.iter().map(|f| f.dst.as_path()).collect();
            if let Some(link) = foreign_parent_link(&step.dst, &ctx.home, ledger, &planned) {
                return FileStatus {
                    package: step.package,
                    dst: step.dst,
                    mode: step.mode,
                    state: FileState::Conflict,
                    hint: Some(format!(
                        "{} is a symlink dots does not own; files would land in its target",
                        link.display()
                    )),
                    resolutions: vec![],
                    error: None,
                };
            }
            let state = observe(&step, rec, ctx);
            let (mut hint, resolutions) = resolutions(&step, state);
            if state == FileState::Conflict
                && step.mode == Mode::Inject
                && let Some(t) = foreign_symlink(&step.dst, &ctx.state, ledger)
            {
                hint = Some(format!(
                    "target is a symlink to {} not managed by dots; `dots apply` backs the link up and writes a regular file",
                    t.display()
                ));
            }
            FileStatus {
                package: step.package,
                dst: step.dst,
                mode: step.mode,
                state,
                hint,
                resolutions,
                error: None,
            }
        })
        .collect()
}
