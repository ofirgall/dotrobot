//! `dots pin` for packages that declare `min_rev` (change `pin-config-dependencies`): a hand pin
//! (`dots pin <pkg> <commit>`), `dots unpin`, and `dots pin --from-build [<pkg>...] [--staged]`,
//! which raises `min_rev` to the commit this machine built. Only `min_rev` is ever written, through
//! `toml_edit`, so the rest of `package.toml` keeps its bytes.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use dots_core::{Block, Diagnostic, ExitCode, Report, Tone};
use dots_engine::{Journal, JournalEntry, RunLock, new_run_id};
use dots_model::ProviderConfig;
use dots_providers::Containment;
use serde_json::{Value, json};
use toml_edit::{DocumentMut, value};

use crate::app::Context;
use crate::pin::PinArgs;
use crate::reconcile::{Prepared, prepare};

/// What a package's chosen provider declares about `min_rev`.
pub(crate) struct Declared {
    pub(crate) id: String,
    pub(crate) min_rev: String,
    pub(crate) pin_on_commit: bool,
    pub(crate) branch: Option<String>,
    pub(crate) spec: dots_providers::Spec,
}

/// The `min_rev` declaration of `name`, when its provider (the chosen one, else the first that
/// takes the key) has one.
pub(crate) fn declared(p: &Prepared, name: &str) -> Option<Declared> {
    let pkg = p.rc.repo.packages.get(name)?;
    let choice = p.resolution.get(name).and_then(|r| r.chosen_provider());
    let of = |id: &str, cfg: &ProviderConfig| -> Option<Declared> {
        let (min_rev, pin_on_commit, branch) = match cfg {
            ProviderConfig::Git(g) => (g.min_rev.clone()?, g.pin_on_commit, g.branch.clone()),
            ProviderConfig::Cargo(c) => (c.min_rev.clone()?, c.pin_on_commit, c.branch.clone()),
            ProviderConfig::Script(s) => (s.min_rev.clone()?, s.pin_on_commit, None),
            // The branch a plugin's marketplace follows is its declared `ref`.
            ProviderConfig::ClaudePlugin(c) => (
                c.min_rev.clone()?,
                c.pin_on_commit,
                c.source.as_ref().and_then(|s| s.git_ref.clone()),
            ),
            _ => return None,
        };
        let native = choice
            .filter(|c| c.id == id)
            .map_or(name, |c| c.native_name.as_str());
        Some(Declared {
            id: id.to_string(),
            min_rev,
            pin_on_commit,
            branch,
            spec: dots_resolve::spec_for_in(native, Some(cfg), Some(pkg.dir.as_path())),
        })
    };
    if let Some(c) = choice
        && let Some(cfg) = pkg.providers.get(&c.id)
    {
        return of(&c.id, cfg);
    }
    pkg.providers.iter().find_map(|(id, cfg)| of(id, cfg))
}

fn short(id: &str) -> &str {
    &id[..7.min(id.len())]
}

/// The `min_rev` written in `text` under `[providers.<id>]`.
pub(crate) fn min_rev_of(text: &str, id: &str) -> Option<String> {
    let doc: DocumentMut = text.parse().ok()?;
    doc.get("providers")?
        .get(id)?
        .get("min_rev")?
        .as_str()
        .map(str::to_string)
}

/// Set (or, with `None`, remove together with `pin_on_commit`) `min_rev` in `[providers.<id>]`,
/// changing nothing else. Returns the new text.
pub(crate) fn set_min_rev(text: &str, id: &str, to: Option<&str>) -> Result<String, String> {
    let mut doc: DocumentMut = text
        .parse()
        .map_err(|e: toml_edit::TomlError| e.to_string())?;
    let table = doc
        .get_mut("providers")
        .and_then(|t| t.get_mut(id))
        .and_then(|t| t.as_table_like_mut())
        .ok_or_else(|| format!("no [providers.{id}] table in the file"))?;
    match to {
        Some(v) => match table.get_mut("min_rev").and_then(|i| i.as_value_mut()) {
            Some(existing) => {
                let decor = existing.decor().clone();
                let mut new = toml_edit::Value::from(v);
                *new.decor_mut() = decor;
                *existing = new;
            }
            None => {
                table.insert("min_rev", value(v));
            }
        },
        None => {
            table.remove("min_rev");
            table.remove("pin_on_commit");
        }
    }
    Ok(doc.to_string())
}

/// One package's result.
struct Entry {
    name: String,
    from: String,
    to: Option<String>,
    kept: Option<String>,
    /// The file written (display path).
    file: Option<String>,
}

impl Entry {
    fn json(&self) -> Value {
        json!({ "name": self.name, "from": self.from, "to": self.to, "kept_reason": self.kept })
    }
    fn line(&self) -> String {
        match (&self.to, &self.kept) {
            (Some(to), _) => format!(
                "{}: min_rev {} -> {}",
                self.name,
                short(&self.from),
                short(to)
            ),
            (None, Some(why)) => format!("{}: {why}, kept", self.name),
            (None, None) => format!("{}: min_rev {} unchanged", self.name, short(&self.from)),
        }
    }
}

/// What `--from-build` makes of one package: the commit to raise `min_rev` to, or why not.
fn evaluate(p: &Prepared, name: &str, d: &Declared) -> Result<String, String> {
    let Some(provider) = p.registry.get_for(&d.id, name) else {
        return Err("its provider is not available here".into());
    };
    let ctx = &p.pctx;
    let built = provider
        .built_commit(ctx, &d.spec)
        .map_err(|why| format!("no build to read ({why})"))?;
    let (c7, m7) = (short(&built.commit), short(&d.min_rev));
    if built.dirty {
        return Err(format!("build of {c7} has local changes (-dirty)"));
    }
    match provider.commit_contains(ctx, &d.spec, &d.min_rev, &built.commit) {
        Containment::Yes => {}
        Containment::No => return Err(format!("built {c7} is older than min_rev {m7}")),
        Containment::Diverged => {
            return Err(format!("built {c7} and min_rev {m7} have diverged"));
        }
        Containment::Unknown(why) => {
            return Err(format!(
                "cannot compare built {c7} with min_rev {m7} ({why})"
            ));
        }
    }
    if built.commit.starts_with(&d.min_rev) || d.min_rev.starts_with(&built.commit) {
        return Err(format!("built {c7} is min_rev"));
    }
    let remote = match &d.branch {
        Some(b) => format!("origin/{b}"),
        None => "the upstream of its repo".to_string(),
    };
    match provider.commit_on_remote(
        ctx,
        &d.spec,
        &built.commit,
        d.branch.as_deref().unwrap_or(""),
    ) {
        Some(true) => Ok(built.commit),
        Some(false) => Err(format!("{c7} is not on {remote}")),
        None => Err(format!("cannot tell whether {c7} is on {remote}")),
    }
}

fn is_hex(s: &str) -> bool {
    (7..=40).contains(&s.len()) && s.chars().all(|c| c.is_ascii_hexdigit())
}

fn write_file(path: &Path, text: &str, shown: &str) -> Result<(), Diagnostic> {
    std::fs::write(path, text).map_err(|e| {
        Diagnostic::from_code(
            "write-failed",
            &[("path", shown), ("detail", &e.to_string())],
        )
    })
}

/// `data` of the pin report when `min_rev` was involved.
fn data(entries: &[Entry], staged: bool, skipped: Option<&str>) -> Value {
    let one = (entries.len() == 1).then(|| &entries[0]);
    let files: Vec<&str> = entries.iter().filter_map(|e| e.file.as_deref()).collect();
    json!({
        "package": one.map_or("", |e| e.name.as_str()),
        "version": Value::Null,
        "file": if files.len() == 1 { files[0] } else { "" },
        "changed": entries.iter().any(|e| e.file.is_some()),
        "native": Value::Null,
        "commit": Value::Null,
        "packages": entries.iter().map(Entry::json).collect::<Vec<_>>(),
        "staged": staged,
        "skipped": skipped,
    })
}

fn shown(p: &Prepared, name: &str) -> (std::path::PathBuf, String) {
    let dir =
        p.rc.repo
            .packages
            .get(name)
            .map(|k| k.dir.clone())
            .unwrap_or_default();
    (
        dir.join("package.toml"),
        format!("packages/{name}/package.toml"),
    )
}

fn lock_busy(cmd: &str, d: Diagnostic) -> Report {
    let exit = if d.code == "lock-busy" {
        ExitCode::LockBusy
    } else {
        ExitCode::Error
    };
    Report::failure(cmd, exit, vec![d])
}

/// `dots pin <pkg> <commit>`, `dots pin <pkg>` and `dots unpin <pkg>` on a package that declares
/// `min_rev`.
pub(crate) fn single(
    p: &Prepared,
    ctx: &Context,
    a: &PinArgs<'_>,
    d: &Declared,
    run_id: &str,
) -> Report {
    let cmd = if a.unpin { "unpin" } else { "pin" };
    let (file, shown) = shown(p, a.pkg);
    let fail = |diag: Diagnostic| Report::failure(cmd, ExitCode::Error, vec![diag]);
    let target: Option<String> = if a.unpin {
        None
    } else if let Some(v) = a.version {
        let v = v.trim();
        if !is_hex(v) {
            return fail(Diagnostic::from_code(
                "pin-unsupported",
                &[
                    ("package", a.pkg),
                    (
                        "detail",
                        &format!(
                            "`{v}` is not a commit id (7 to 40 hex digits); its provider takes `min_rev`, not `version`"
                        ),
                    ),
                    ("file", &shown),
                ],
            ));
        }
        if !a.allow_downgrade {
            let provider = p.registry.get_for(&d.id, a.pkg);
            let c = provider.map_or_else(
                || Containment::Unknown("its provider is not available here".into()),
                |pr| pr.commit_contains(&p.pctx, &d.spec, &d.min_rev, v),
            );
            let args = |detail: &str| {
                [
                    ("package", a.pkg.to_string()),
                    ("from", short(&d.min_rev).to_string()),
                    ("to", short(v).to_string()),
                    ("detail", detail.to_string()),
                ]
            };
            let refuse = |code: &str, detail: String| {
                let owned = args(&detail);
                let pairs: Vec<(&str, &str)> =
                    owned.iter().map(|(k, v)| (*k, v.as_str())).collect();
                fail(Diagnostic::from_code(code, &pairs))
            };
            match c {
                Containment::Yes => {}
                Containment::No => {
                    return refuse("min-rev-downgrade", format!("{} is older", short(v)));
                }
                Containment::Diverged => {
                    return refuse(
                        "min-rev-downgrade",
                        format!("{} and {} have diverged", short(v), short(&d.min_rev)),
                    );
                }
                Containment::Unknown(why) => return refuse("min-rev-incomparable", why),
            }
        }
        Some(v.to_string())
    } else {
        // `dots pin <pkg>`: the installed commit, with the rules of `--from-build`.
        let e = match evaluate(p, a.pkg, d) {
            Ok(to) => to,
            Err(why) => {
                let entry = Entry {
                    name: a.pkg.to_string(),
                    from: d.min_rev.clone(),
                    to: None,
                    kept: Some(why),
                    file: None,
                };
                let mut r = Report::ok(cmd, data(std::slice::from_ref(&entry), false, None))
                    .with_headline(Tone::Info, format!("min_rev of {} kept", a.pkg));
                r.push(Block::text(entry.line()));
                return r;
            }
        };
        Some(short(&e).to_string())
    };
    let before = match std::fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) => {
            return fail(Diagnostic::from_code(
                "write-failed",
                &[("path", &shown), ("detail", &e.to_string())],
            ));
        }
    };
    let after = match set_min_rev(&before, &d.id, target.as_deref()) {
        Ok(t) => t,
        Err(e) => {
            return fail(Diagnostic::from_code(
                "pin-unsupported",
                &[
                    ("package", a.pkg),
                    (
                        "detail",
                        &format!("{e}; `min_rev` comes from somewhere else"),
                    ),
                    ("file", &shown),
                ],
            ));
        }
    };
    let changed = after != before;
    if changed && let Err(diag) = write_file(&file, &after, &shown) {
        return fail(diag);
    }
    let journal = Journal::new(
        &ctx.dirs.journal(),
        run_id,
        crate::reconcile::journal_meta(&p.rc),
    );
    let _ = journal.append(&JournalEntry {
        op: cmd.into(),
        pkg: a.pkg.to_string(),
        provider: Some(d.id.clone()),
        from: Some(d.min_rev.clone()),
        to: target.clone(),
        exit: 0,
        dur_ms: 0,
        log: None,
        reason: None,
    });
    let mut warnings = Vec::new();
    if a.commit && changed {
        let message = match &target {
            Some(t) => format!(
                "dots: pin {} min_rev {}\n\nDots-Op: pin\nDots-Package: {}\n",
                a.pkg,
                short(t),
                a.pkg
            ),
            None => format!(
                "dots: unpin {}\n\nDots-Op: unpin\nDots-Package: {}\n",
                a.pkg, a.pkg
            ),
        };
        if let Err(w) = crate::lock_cmd::commit(&p.rc.m.root, &[&shown], &message) {
            warnings.push(w);
        }
    }
    let entry = Entry {
        name: a.pkg.to_string(),
        from: d.min_rev.clone(),
        to: target.clone(),
        kept: None,
        file: changed.then(|| shown.clone()),
    };
    let headline = match &target {
        Some(t) => format!("Pinned {} min_rev to {}", a.pkg, short(t)),
        None => format!("Unpinned {} (removed min_rev and pin_on_commit)", a.pkg),
    };
    let mut report = Report::ok(cmd, data(&[entry], false, None)).with_headline(Tone::Ok, headline);
    if !changed {
        report.push(Block::text(format!(
            "{shown} already said so; nothing to write"
        )));
    }
    report.warnings = warnings;
    report
}

/// `dots pin --from-build [<pkg>...] [--staged]`.
pub(crate) fn from_build(ctx: &Context, a: &PinArgs<'_>) -> Report {
    let cmd = "pin";
    if std::env::var("DOTS_NO_PIN").is_ok_and(|v| !v.is_empty() && v != "0") {
        let mut r = Report::ok(cmd, data(&[], a.staged, Some("DOTS_NO_PIN")))
            .with_headline(Tone::Info, "Pinning skipped by DOTS_NO_PIN");
        r.push(Block::text(
            "pin --from-build skipped by DOTS_NO_PIN; no file changed",
        ));
        return r;
    }
    let _ = ctx.dirs.ensure_all();
    let lock = match RunLock::acquire(&ctx.dirs.run_lock()) {
        Ok(l) => l,
        // The hook must not block a commit because another dots run is busy.
        Err(d) if d.code == "lock-busy" => {
            let mut r = Report::ok(cmd, data(&[], a.staged, Some("another dots run is active")))
                .with_headline(Tone::Info, "Pinning skipped: another dots run is active");
            r.push(Block::text("another dots run is active, min_rev kept"));
            return r;
        }
        Err(d) => return lock_busy(cmd, d),
    };
    let run_id = new_run_id();
    let p = match prepare(ctx, None, &run_id) {
        Ok(p) => p,
        Err((e, w)) => {
            let mut r = Report::failure(cmd, ExitCode::Error, e);
            r.warnings = w;
            return r;
        }
    };
    let root = p.rc.m.root.clone();
    if a.staged
        && let Some(state) = crate::pin_git::in_progress(&root)
    {
        let mut r = Report::ok(cmd, data(&[], true, Some(state))).with_headline(
            Tone::Info,
            format!("Pinning skipped: the repo is in the middle of a {state}"),
        );
        r.push(Block::text(format!(
            "pin --from-build --staged does not run during a {state}"
        )));
        return r;
    }

    // Which packages.
    let names: Vec<String> = if a.pkgs.is_empty() {
        p.rc.repo
            .packages
            .keys()
            .filter(|n| declared(&p, n).is_some_and(|d| d.pin_on_commit))
            .cloned()
            .collect()
    } else {
        for n in a.pkgs {
            if !p.rc.repo.packages.contains_key(n.as_str()) {
                // `pin --from-build 1.2.3` / `... 4b58117`: a version or commit, not a package.
                if is_hex(n) || n.starts_with(|c: char| c.is_ascii_digit() || "=^~<>".contains(c)) {
                    return Report::failure(
                        cmd,
                        ExitCode::Usage,
                        vec![Diagnostic::from_code(
                            "usage-error",
                            &[
                                (
                                    "detail",
                                    &format!(
                                        "--from-build takes package names, not a version or commit (`{n}`)"
                                    ),
                                ),
                                ("help", "dots pin --help"),
                            ],
                        )],
                    );
                }
                let known: Vec<&str> = p.rc.repo.packages.keys().map(String::as_str).collect();
                let sug = dots_facts::suggest(n, known)
                    .map(|s| format!(" Did you mean `{s}`?"))
                    .unwrap_or_default();
                return Report::failure(
                    cmd,
                    ExitCode::Error,
                    vec![Diagnostic::from_code(
                        "unknown-package",
                        &[("name", n), ("suggestion", &sug), ("file", "")],
                    )],
                );
            }
            if declared(&p, n).is_none() {
                return Report::failure(
                    cmd,
                    ExitCode::Error,
                    vec![Diagnostic::from_code(
                        "pin-unsupported",
                        &[
                            ("package", n),
                            ("detail", "it declares no `min_rev`"),
                            ("file", &format!("packages/{n}/package.toml")),
                        ],
                    )],
                );
            }
        }
        a.pkgs.to_vec()
    };

    let mut entries: Vec<Entry> = Vec::new();
    let mut warnings: Vec<Diagnostic> = Vec::new();
    for name in &names {
        let Some(d) = declared(&p, name) else {
            continue;
        };
        let (file, shown) = shown(&p, name);
        let mut entry = Entry {
            name: name.clone(),
            from: d.min_rev.clone(),
            to: None,
            kept: None,
            file: None,
        };
        // A hand edit staged for this commit wins: decided before anything is queried.
        let staged_ctx = if a.staged {
            match crate::pin_git::StagedFile::read(&root, &file, &d.id) {
                Ok(Some(s)) => {
                    if s.hand_edit {
                        entry.kept = Some(
                            "min_rev is changed in the staged package.toml (a hand edit)".into(),
                        );
                        entries.push(entry);
                        continue;
                    }
                    Some(s)
                }
                Ok(None) => {
                    entry.kept = Some("package.toml is not tracked by git".into());
                    entries.push(entry);
                    continue;
                }
                Err(e) => {
                    entry.kept = Some(format!("cannot read the index ({e})"));
                    entries.push(entry);
                    continue;
                }
            }
        } else {
            None
        };
        match evaluate(&p, name, &d) {
            Err(why) => entry.kept = Some(why),
            Ok(to) => {
                let to = short(&to).to_string();
                let result = (|| -> Result<(), Diagnostic> {
                    let before = std::fs::read_to_string(&file).map_err(|e| {
                        Diagnostic::from_code(
                            "write-failed",
                            &[("path", &shown), ("detail", &e.to_string())],
                        )
                    })?;
                    let after = set_min_rev(&before, &d.id, Some(&to)).map_err(|e| {
                        Diagnostic::from_code(
                            "pin-unsupported",
                            &[
                                ("package", name),
                                (
                                    "detail",
                                    &format!("{e}; `min_rev` comes from somewhere else"),
                                ),
                                ("file", &shown),
                            ],
                        )
                    })?;
                    if let Some(s) = &staged_ctx {
                        let new_index = set_min_rev(&s.text, &d.id, Some(&to)).map_err(|e| {
                            Diagnostic::from_code(
                                "write-failed",
                                &[("path", &shown), ("detail", &e)],
                            )
                        })?;
                        s.write_index(&root, &new_index).map_err(|e| {
                            Diagnostic::from_code(
                                "write-failed",
                                &[
                                    ("path", &format!("the index copy of {shown}")),
                                    ("detail", &e),
                                ],
                            )
                        })?;
                    }
                    write_file(&file, &after, &shown)
                })();
                match result {
                    Ok(()) => {
                        entry.to = Some(to);
                        entry.file = Some(shown);
                    }
                    Err(diag) => {
                        entry.kept = Some("could not be written".into());
                        warnings.push(diag);
                    }
                }
            }
        }
        entries.push(entry);
    }

    let journal = Journal::new(
        &ctx.dirs.journal(),
        &run_id,
        crate::reconcile::journal_meta(&p.rc),
    );
    for e in entries.iter().filter(|e| e.to.is_some()) {
        let _ = journal.append(&JournalEntry {
            op: "pin".into(),
            pkg: e.name.clone(),
            provider: declared(&p, &e.name).map(|d| d.id),
            from: Some(e.from.clone()),
            to: e.to.clone(),
            exit: 0,
            dur_ms: 0,
            log: None,
            reason: None,
        });
    }
    drop(lock);

    let raised = entries.iter().filter(|e| e.to.is_some()).count();
    let headline = if entries.is_empty() {
        "No package takes pin_on_commit".to_string()
    } else if raised > 0 {
        format!(
            "Raised min_rev of {raised} package{}",
            if raised == 1 { "" } else { "s" }
        )
    } else {
        "min_rev unchanged".to_string()
    };
    let mut report = Report::ok(cmd, data(&entries, a.staged, None))
        .with_headline(if raised > 0 { Tone::Ok } else { Tone::Info }, headline);
    for e in &entries {
        report.push(Block::text(e.line()));
    }
    report.warnings = warnings;
    report
}

/// Run `git` in `dir`; stdout exactly as printed.
pub(crate) fn git_raw(dir: &Path, args: &[&str], stdin: Option<&str>) -> Result<String, String> {
    let mut c = Command::new("git");
    c.arg("-C")
        .arg(dir)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        });
    let mut child = c.spawn().map_err(|e| e.to_string())?;
    if let Some(text) = stdin
        && let Some(mut si) = child.stdin.take()
    {
        si.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// [`git_raw`] without the final newline.
pub(crate) fn git_out(dir: &Path, args: &[&str]) -> Result<String, String> {
    let s = git_raw(dir, args, None)?;
    Ok(s.strip_suffix('\n').unwrap_or(&s).to_string())
}
