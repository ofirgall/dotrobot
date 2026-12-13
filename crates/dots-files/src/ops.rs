//! `plan`, `apply` and removals.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use dots_core::report::Diagnostic;

use crate::fsops::{
    LinkKind, atomic_write, ensure_parents, lexists, make_link, remove_any, sha256_hex,
};
use crate::ledger::{Ledger, Record, key};
use crate::model::{
    Action, BackupKind, FileOutcome, FileState, FileStep, FilesCtx, Mode, OutcomeStatus,
    ResolvedFile,
};
use crate::restore::back_up;
use crate::status::{
    block_markers, build_step, extract_block, foreign_parent_link, foreign_symlink,
    is_recorded_relink, observe,
};

/// Plan every file. Nothing is written.
pub fn plan(files: &[ResolvedFile], ctx: &FilesCtx) -> Vec<FileStep> {
    let ledger = Ledger::load(&ctx.state);
    let steps = plan_in(files, ctx, &ledger);
    ctx.stats.flush();
    steps
}

fn plan_in(files: &[ResolvedFile], ctx: &FilesCtx, ledger: &Ledger) -> Vec<FileStep> {
    let planned: Vec<&Path> = files.iter().map(|f| f.dst.as_path()).collect();
    files
        .iter()
        .map(|f| {
            let mut s = build_step(f, ctx);
            if s.error.is_some() {
                return s;
            }
            if let Some(link) = foreign_parent_link(&s.dst, &ctx.home, ledger, &planned) {
                s.action = Action::Failed;
                s.error = Some(Diagnostic::from_code(
                    "parent-symlink",
                    &[
                        ("path", &s.dst.display().to_string()),
                        ("link", &link.display().to_string()),
                        (
                            "target",
                            &fs::read_link(&link)
                                .map(|t| t.display().to_string())
                                .unwrap_or_default(),
                        ),
                    ],
                ));
                return s;
            }
            let rec = ledger.get(&f.dst, f.mode, &f.package);
            let state = observe(&s, rec, ctx);
            s.from = Some(state);
            let through_link =
                fs::symlink_metadata(&s.dst).is_ok_and(|m| m.file_type().is_symlink());
            (s.action, s.backup) = match state {
                FileState::Ok if rec.is_none() => (Action::Update, BackupKind::None),
                FileState::Ok | FileState::ForeignEntries => (Action::Unchanged, BackupKind::None),
                FileState::Missing => (Action::Create, BackupKind::None),
                FileState::Conflict => (Action::Replace, BackupKind::Move),
                FileState::Modified | FileState::Tampered if s.mode == Mode::Inject => {
                    (Action::Update, BackupKind::None)
                }
                FileState::Modified | FileState::Tampered if through_link => {
                    (Action::Update, BackupKind::Copy)
                }
                FileState::Modified | FileState::Tampered => (Action::Update, BackupKind::Move),
                // A reverse link waiting for the application to create its file is in place.
                FileState::Dangling if s.mode == Mode::Reverse && rec.is_some() => {
                    (Action::Unchanged, BackupKind::None)
                }
                FileState::Stale | FileState::Dangling => (Action::Update, BackupKind::None),
            };
            // A moved package's link re-pointed with its content as recorded.
            s.relink = state == FileState::Stale
                && is_recorded_relink(&s, rec)
                && (s.mode == Mode::Link || rec.is_some_and(|r| r.sha256 == s.sha256));
            s
        })
        .collect()
}

/// Steps removing owned paths that are no longer desired. `scope` limits them to packages.
pub fn plan_removals(
    desired: &[FileStep],
    ctx: &FilesCtx,
    scope: Option<&[String]>,
) -> Vec<FileStep> {
    let keep: BTreeSet<String> = desired
        .iter()
        .map(|s| key(&s.dst, s.mode, &s.package))
        .collect();
    Ledger::load(&ctx.state)
        .owned
        .into_iter()
        .filter(|(k, r)| !keep.contains(k) && scope.is_none_or(|s| s.contains(&r.package)))
        .map(|(_, r)| FileStep {
            package: r.package,
            dst: r.dst,
            mode: r.mode,
            action: Action::Remove,
            from: None,
            backup: BackupKind::None,
            link_target: r.link_target,
            gen_path: r.gen_path,
            src: None,
            sha256: r.sha256,
            layers: vec![],
            marker: r.marker,
            comment: r.comment,
            error: None,
            poke: false,
            enforce: false,
            content: None,
            exec: false,
            relink: false,
        })
        .collect()
}

fn outcome(step: &FileStep, status: OutcomeStatus) -> FileOutcome {
    FileOutcome {
        dst: step.dst.clone(),
        status,
        backup: None,
        error: None,
    }
}

fn failed(step: &FileStep, d: Diagnostic) -> FileOutcome {
    FileOutcome {
        error: Some(d),
        ..outcome(step, OutcomeStatus::Failed)
    }
}

fn write_failed(path: &Path, e: &std::io::Error) -> Diagnostic {
    Diagnostic::from_code(
        "write-failed",
        &[
            ("path", &path.display().to_string()),
            ("detail", &e.to_string()),
        ],
    )
}

/// Perform one step. With `ctx.dry_run` nothing is touched.
pub fn apply(step: &FileStep, ctx: &FilesCtx) -> FileOutcome {
    if let Some(d) = &step.error {
        return failed(step, d.clone());
    }
    if step.action == Action::Unchanged {
        return outcome(step, OutcomeStatus::Unchanged);
    }
    if ctx.dry_run {
        return outcome(step, OutcomeStatus::DryRun);
    }
    match step.action {
        Action::Remove => remove(step, ctx),
        Action::Failed | Action::Unchanged => outcome(step, OutcomeStatus::Unchanged),
        _ => write(step, ctx),
    }
}

/// Bring the `poke` flag of unchanged link records in line with `steps`, in one ledger load and
/// save. A flag change alone is not a plan action (the link stays as it is), so apply calls this
/// after the file steps. Nothing is written with `ctx.dry_run` or when no flag differs.
pub fn sync_poke(steps: &[FileStep], ctx: &FilesCtx) -> std::io::Result<()> {
    if ctx.dry_run {
        return Ok(());
    }
    let mut ledger = Ledger::load(&ctx.state);
    let mut changed = false;
    for s in steps {
        if s.mode != Mode::Link || s.action != Action::Unchanged || s.error.is_some() {
            continue;
        }
        if let Some(r) = ledger.owned.get_mut(&key(&s.dst, s.mode, &s.package))
            && r.poke != s.poke
        {
            r.poke = s.poke;
            changed = true;
        }
    }
    if changed {
        ledger.save(&ctx.state)?;
    }
    Ok(())
}

fn write(step: &FileStep, ctx: &FilesCtx) -> FileOutcome {
    let mut ledger = Ledger::load(&ctx.state);
    let k = key(&step.dst, step.mode, &step.package);
    let existing = ledger.owned.get(&k).cloned();
    let mut out = outcome(step, OutcomeStatus::Applied);

    let mut created_parents = match ensure_parents(&step.dst) {
        Ok(v) => v,
        Err(e) => return failed(step, write_failed(&step.dst, &e)),
    };
    if let Some(r) = &existing {
        for p in &r.created_parents {
            if !created_parents.contains(p) {
                created_parents.insert(0, p.clone());
            }
        }
    }

    // An inject over a symlink dots does not own: the link is backed up (moved, so the backup
    // records where it pointed) and replaced by a regular file holding what it pointed at,
    // plus the block. Never written through.
    let foreign_inject =
        step.mode == Mode::Inject && foreign_symlink(&step.dst, &ctx.state, &ledger).is_some();
    let through_old = if foreign_inject {
        fs::read_to_string(&step.dst).ok()
    } else {
        None
    };
    // What restore expects to find there: the whole file, not just the block.
    let expect_sha = through_old.as_ref().map(|old| {
        sha256_hex(
            replace_block(
                old,
                step.marker.as_deref().unwrap_or(""),
                step.comment.as_deref().unwrap_or("#"),
                &String::from_utf8_lossy(step.content.as_deref().unwrap_or_default()),
            )
            .as_bytes(),
        )
    });
    if step.backup != BackupKind::None && lexists(&step.dst) {
        match back_up(
            &ctx.state,
            &ctx.run_id,
            &step.dst,
            step.backup,
            step.link_target.as_deref(),
            expect_sha.as_deref().or(step.sha256.as_deref()),
        ) {
            Ok(p) => out.backup = Some(p),
            Err(e) => return failed(step, write_failed(&step.dst, &e)),
        }
    }

    let mut created = existing.as_ref().is_some_and(|r| r.created);
    let mut link_kind = LinkKind::Symlink;
    let res: std::io::Result<()> = (|| match step.mode {
        Mode::Dir => {
            created |= !step.dst.is_dir();
            fs::create_dir_all(&step.dst)
        }
        Mode::Link | Mode::Reverse => link(step, ctx).map(|k| link_kind = k),
        Mode::Copy => atomic_write(&step.dst, step.content.as_deref().unwrap_or_default()),
        Mode::Render => {
            let g = step.gen_path.as_deref().unwrap_or(&step.dst);
            ensure_parents(g)?;
            atomic_write(g, step.content.as_deref().unwrap_or_default())?;
            #[cfg(unix)]
            if step.exec {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(g, fs::Permissions::from_mode(0o755))?;
            }
            link(step, ctx).map(|k| link_kind = k)
        }
        Mode::Terminfo => {
            let dir = step.dst.parent().unwrap_or(Path::new("."));
            let src = step.src.as_deref().unwrap_or(Path::new(""));
            crate::terminfo::compile(ctx.tools.as_ref(), dir, src).map_err(std::io::Error::other)
        }
        Mode::Inject => {
            let (real, old) = if foreign_inject {
                (step.dst.clone(), through_old.clone().ok_or(()))
            } else {
                let real =
                    dots_core::paths::canonicalize(&step.dst).unwrap_or_else(|_| step.dst.clone());
                let old = fs::read_to_string(&real).map_err(|_| ());
                (real, old)
            };
            created |= old.is_err();
            let new = replace_block(
                old.as_deref().unwrap_or(""),
                step.marker.as_deref().unwrap_or(""),
                step.comment.as_deref().unwrap_or("#"),
                &String::from_utf8_lossy(step.content.as_deref().unwrap_or_default()),
            );
            atomic_write(&real, new.as_bytes())
        }
    })();
    if let Err(e) = res {
        return failed(step, write_failed(&step.dst, &e));
    }

    ledger.owned.insert(
        k,
        Record {
            dst: step.dst.clone(),
            package: step.package.clone(),
            mode: step.mode,
            root_id: ctx.root_id.clone(),
            run_id: ctx.run_id.clone(),
            sha256: step.sha256.clone(),
            link_target: step.link_target.clone(),
            gen_path: step.gen_path.clone(),
            created_parents,
            created,
            marker: step.marker.clone(),
            comment: step.comment.clone(),
            link_kind,
            enforce: Some(step.enforce),
            poke: step.poke,
        },
    );
    if let Err(e) = ledger.save(&ctx.state) {
        return failed(step, write_failed(&ctx.state.join("files.json"), &e));
    }
    out
}

fn link(step: &FileStep, ctx: &FilesCtx) -> std::io::Result<LinkKind> {
    let target = step.link_target.as_deref().unwrap_or(Path::new(""));
    // Fresh sandboxes have no `active` yet: point it at the checkout, once.
    if target.starts_with(ctx.active_dir()) && !lexists(&ctx.active_dir()) {
        fs::create_dir_all(&ctx.state)?;
        make_link(&ctx.root, &ctx.active_dir())?;
    }
    if fs::read_link(&step.dst).ok().as_deref() == Some(target) {
        return Ok(if is_junction_dst(&step.dst) {
            LinkKind::Junction
        } else {
            LinkKind::Symlink
        });
    }
    make_link(target, &step.dst)
}

/// On Windows a junction reads back like a symlink; only the ledger says which it is. This is
/// for the no-change path of [`link`]: a directory destination read back as a link is a
/// junction when symlinks are refused.
fn is_junction_dst(dst: &Path) -> bool {
    cfg!(windows) && dst.is_dir() && crate::fsops::symlinks_refused()
}

/// Insert or replace the managed block in `text`.
pub fn replace_block(text: &str, id: &str, comment: &str, body: &str) -> String {
    let (open, close) = block_markers(id, comment);
    let block = format!("{open} managed by dots, do not edit\n{body}\n{close}\n");
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let start = lines.iter().position(|l| l.trim_start().starts_with(&open));
    let end = start.and_then(|s| {
        lines[s + 1..]
            .iter()
            .position(|l| l.trim() == close)
            .map(|e| e + s + 1)
    });
    match (start, end) {
        (Some(s), Some(e)) => {
            let mut out: String = lines[..s].concat();
            out.push_str(&block);
            out.push_str(&lines[e + 1..].concat());
            out
        }
        _ => {
            let mut out = text.to_string();
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(&block);
            out
        }
    }
}

fn strip_block(text: &str, id: &str, comment: &str) -> String {
    let (open, close) = block_markers(id, comment);
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let start = lines.iter().position(|l| l.trim_start().starts_with(&open));
    let end = start.and_then(|s| {
        lines[s + 1..]
            .iter()
            .position(|l| l.trim() == close)
            .map(|e| e + s + 1)
    });
    match (start, end) {
        (Some(s), Some(e)) => format!("{}{}", lines[..s].concat(), lines[e + 1..].concat()),
        _ => text.to_string(),
    }
}

fn remove(step: &FileStep, ctx: &FilesCtx) -> FileOutcome {
    let mut ledger = Ledger::load(&ctx.state);
    let k = key(&step.dst, step.mode, &step.package);
    let Some(rec) = ledger.owned.get(&k).cloned() else {
        // dots owns nothing here, so it touches nothing.
        return outcome(step, OutcomeStatus::Skipped);
    };
    let dst = &step.dst;
    let res: Result<bool, std::io::Error> = (|| match rec.mode {
        Mode::Inject => {
            let real = dots_core::paths::canonicalize(dst).unwrap_or_else(|_| dst.clone());
            let Ok(text) = fs::read_to_string(&real) else {
                return Ok(true);
            };
            let id = rec.marker.as_deref().unwrap_or("");
            let c = rec.comment.as_deref().unwrap_or("#");
            if extract_block(&text, id, c).is_none() {
                return Ok(true);
            }
            let new = strip_block(&text, id, c);
            if rec.created && new.trim().is_empty() {
                fs::remove_file(&real)?;
            } else {
                atomic_write(&real, new.as_bytes())?;
            }
            Ok(true)
        }
        Mode::Terminfo => {
            if let (Some(dir), Some(name)) = (dst.parent(), dst.file_name()) {
                crate::terminfo::remove_compiled(dir, &name.to_string_lossy())?;
            }
            Ok(true)
        }
        Mode::Dir => {
            if rec.created && dst.is_dir() && fs::read_dir(dst)?.next().is_none() {
                fs::remove_dir(dst)?;
            }
            Ok(true)
        }
        Mode::Link | Mode::Render | Mode::Reverse => {
            if fs::symlink_metadata(dst).is_ok_and(|m| m.file_type().is_symlink()) {
                crate::fsops::remove_link(dst)?;
            } else if rec.link_kind == LinkKind::Hardlink
                && rec
                    .link_target
                    .as_deref()
                    .is_some_and(|t| crate::fsops::same_content(dst, t))
            {
                // Ours: a hardlink that still reads as the file it was made from.
                fs::remove_file(dst)?;
            } else if lexists(dst) {
                return Ok(false); // replaced by something that is not ours
            }
            if let Some(g) = &rec.gen_path {
                remove_any(g)?;
            }
            Ok(true)
        }
        Mode::Copy => {
            if !lexists(dst) {
                return Ok(true);
            }
            let same = fs::read(dst).ok().map(|b| sha256_hex(&b)) == rec.sha256;
            if same {
                fs::remove_file(dst)?;
            }
            Ok(same)
        }
    })();
    match res {
        Err(e) => failed(step, write_failed(dst, &e)),
        Ok(false) => outcome(step, OutcomeStatus::Skipped),
        Ok(true) => {
            for p in rec.created_parents.iter().rev() {
                if fs::read_dir(p).is_ok_and(|mut d| d.next().is_none()) {
                    let _ = fs::remove_dir(p);
                }
            }
            ledger.owned.remove(&k);
            match ledger.save(&ctx.state) {
                Ok(()) => outcome(step, OutcomeStatus::Applied),
                Err(e) => failed(step, write_failed(&ctx.state, &e)),
            }
        }
    }
}
