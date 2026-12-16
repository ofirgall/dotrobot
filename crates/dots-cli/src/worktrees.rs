//! `dots try`, `dots use`, `dots roots` and `dots diff` (ARCHITECTURE.md section 11, spec
//! `worktrees`). The pointer and the registry live in `roots`; this file is the commands.
//!
//! `use` runs under the run lock, in this order: validate the target root, decide what happens to
//! the packages the old root installed, swap `<state>/active`, reconcile the files that differ
//! (`apply --files-only` from the new root: links only in the new root are created, owned links
//! only in the old one are removed, links in both are untouched because they go through
//! `active`), then carry out the package choices. A failed reconcile puts the pointer back.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};

use dots_core::{
    Block, Cell, Diagnostic, ExitCode, Lead, Marker, Report, Row, Section, Table, Tone,
};
use dots_engine::{Journal, JournalEntry, JournalMeta, OwnedPackage, RunLock, State, new_run_id};
use dots_model::Repo;
use dots_providers::{OpKind, Spec};
use serde_json::{Value, json};

use crate::app::Context;
use crate::context::{load_repo, main_root};
use crate::roots::{self, Known};

/// What happens to a package the old root installed and the new root does not declare.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Remove,
    Keep,
    Adopt,
}

impl Choice {
    pub fn parse(s: &str) -> Option<Choice> {
        match s {
            "remove" => Some(Choice::Remove),
            "keep" => Some(Choice::Keep),
            "adopt" => Some(Choice::Adopt),
            _ => None,
        }
    }
    fn word(self) -> &'static str {
        match self {
            Choice::Remove => "remove",
            Choice::Keep => "keep",
            Choice::Adopt => "adopt",
        }
    }
}

fn fail(
    command: &str,
    exit: ExitCode,
    errors: Vec<Diagnostic>,
    warnings: Vec<Diagnostic>,
) -> Report {
    let mut r = Report::failure(command, exit, errors);
    r.warnings = warnings;
    r
}

fn usage(command: &str, detail: &str) -> Report {
    fail(
        command,
        ExitCode::Usage,
        vec![Diagnostic::from_code(
            "usage-error",
            &[
                ("detail", detail),
                ("help", &format!("dots {command} --help")),
            ],
        )],
        vec![],
    )
}

fn parse_choice(command: &str, packages: Option<&str>) -> Result<Option<Choice>, Box<Report>> {
    match packages {
        None => Ok(None),
        Some(s) => Choice::parse(s).map(Some).ok_or_else(|| {
            Box::new(usage(
                command,
                &format!("`{s}` is not a choice for --packages: use remove, keep or adopt"),
            ))
        }),
    }
}

fn root_json(k: &Known) -> Value {
    json!({
        "id": k.id,
        "name": k.name,
        "path": k.path.display().to_string(),
        "branch": k.branch,
    })
}

fn tilde(p: &Path, home: &Path) -> String {
    crate::inspect::tilde(p, home)
}

fn interactive(ctx: &Context) -> bool {
    !ctx.opts.no_input
        && !ctx.opts.json
        && std::io::stdin().is_terminal()
        && std::io::stderr().is_terminal()
}

/// One question on the terminal per package; Enter keeps it.
fn ask(name: &str, o: &OwnedPackage, old: &str, new: &str) -> Choice {
    dots_ui::phase::finish();
    let have = o.version.as_deref().unwrap_or("?");
    let mut err = std::io::stderr();
    let _ = write!(
        err,
        "{name} ({} {have}) was installed from `{old}`, and `{new}` does not declare it.\n  \
         [r]emove it, [k]eep it as an orphan, or [a]dopt it into `{new}`? [k] ",
        o.provider
    );
    let _ = err.flush();
    let mut line = String::new();
    let _ = std::io::stdin().lock().read_line(&mut line);
    match line.trim().to_ascii_lowercase().as_str() {
        "r" | "remove" => Choice::Remove,
        "a" | "adopt" => Choice::Adopt,
        _ => Choice::Keep,
    }
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let dst = to.join(e.file_name());
        if e.file_type()?.is_dir() {
            copy_dir(&e.path(), &dst)?;
        } else {
            std::fs::copy(e.path(), &dst)?;
        }
    }
    Ok(())
}

/// A package outcome shown in the report and the JSON.
struct PkgOutcome {
    name: String,
    provider: String,
    version: Option<String>,
    choice: Choice,
    result: &'static str,
    detail: Option<String>,
}

impl PkgOutcome {
    fn json(&self) -> Value {
        json!({
            "name": self.name,
            "provider": self.provider,
            "version": self.version,
            "choice": self.choice.word(),
            "result": self.result,
            "detail": self.detail,
        })
    }
}

struct Switch<'a> {
    command: &'a str,
    packages: Option<Choice>,
}

/// Switch the machine to `target`. The core of `use` and `try`.
fn switch(ctx: &Context, sw: &Switch<'_>, target: &Known) -> (Report, Option<PathBuf>) {
    let command = sw.command;
    let _ = ctx.dirs.ensure_all();
    let lock = match RunLock::acquire(&ctx.dirs.run_lock()) {
        Ok(l) => l,
        Err(d) => {
            let exit = if d.code == "lock-busy" {
                ExitCode::LockBusy
            } else {
                ExitCode::Error
            };
            return (fail(command, exit, vec![d], vec![]), None);
        }
    };
    let main = main_root(ctx);
    let cur = match crate::context::load_machine(ctx, None) {
        Ok(m) => m,
        Err(e) => return (fail(command, ExitCode::Error, e, vec![]), None),
    };
    let state_path = ctx.dirs.state_json();
    let mut state = State::load(&state_path).0;
    let before = (state.roots.clone(), state.previous_root.clone());

    if !target.path.is_dir() {
        let d = Diagnostic::from_code(
            "root-missing",
            &[
                ("name", &target.name),
                ("path", &target.path.display().to_string()),
            ],
        );
        return (fail(command, ExitCode::Error, vec![d], vec![]), None);
    }
    // The root being left: the active one, or the one that disappeared.
    let old = match &cur.ident.missing {
        Some(gone) => {
            let id = roots::identify(&state, &main, gone);
            let name = state
                .roots
                .get(&id.id)
                .map_or(id.name.clone(), |r| r.name.clone());
            Known {
                id: Some(id.id),
                name,
                path: gone.clone(),
                branch: None,
                last_used: None,
            }
        }
        None => Known {
            id: Some(cur.ident.id.clone()),
            name: cur.ident.name.clone(),
            path: cur.root.clone(),
            branch: roots::branch_of(&cur.root),
            last_used: None,
        },
    };
    if cur.ident.missing.is_none() && roots::same(&old.path, &target.path) {
        let mut r = Report::ok(
            command,
            json!({ "changed": false, "from": root_json(&old), "to": root_json(target),
                    "files": [], "packages": [] }),
        );
        r = r.with_headline(
            Tone::Muted,
            format!("`{}` is already the active root", target.name),
        );
        return (r, None);
    }

    // The new root must load before anything moves.
    let mut new_rc = match load_repo(ctx, Some(&target.path)) {
        Ok(rc) => rc,
        Err((errors, warnings)) => return (fail(command, ExitCode::Error, errors, warnings), None),
    };
    new_rc
        .m
        .warnings
        .retain(|w| w.code != "active-root-missing");
    let mut warnings = std::mem::take(&mut new_rc.m.warnings);
    let new_name = {
        // Known ids keep their name; a root dots has not seen gets the name `register` gives it.
        let mut probe = state.clone();
        let id = roots::register(&mut probe, &main, &target.path, target.branch.clone());
        probe
            .roots
            .get(&id)
            .map_or("main".to_string(), |r| r.name.clone())
    };

    // What the old root installed that the new one does not declare.
    let declared = declared_in(&new_rc);
    let trials: Vec<(String, OwnedPackage)> = state
        .packages
        .iter()
        .filter(|(n, o)| o.root.as_deref().unwrap_or("main") == old.name && !declared.contains(*n))
        .map(|(n, o)| (n.clone(), o.clone()))
        .collect();
    let ask_user = sw.packages.is_none() && !trials.is_empty() && interactive(ctx);
    let mut outcomes: Vec<PkgOutcome> = Vec::new();
    let mut old_repo: Option<Repo> = None;
    for (name, o) in &trials {
        let mut choice = match sw.packages {
            Some(c) => c,
            None if ask_user => ask(name, o, &old.name, &new_name),
            None => Choice::Keep,
        };
        let mut detail = None;
        if choice == Choice::Adopt {
            // Copy the package's definition from the old root into the new one.
            if old_repo.is_none() {
                old_repo = load_repo(ctx, Some(&old.path)).ok().map(|rc| rc.repo);
            }
            let copied = old_repo
                .as_ref()
                .and_then(|r| r.packages.get(name))
                .and_then(|p| {
                    let rel = p.dir.strip_prefix(&old.path).ok()?;
                    Some((p.dir.clone(), target.path.join(rel)))
                });
            match copied {
                Some((from, to)) if !to.exists() => match copy_dir(&from, &to) {
                    Ok(()) => {
                        detail = Some(format!("copied {}", tilde(&to, &ctx.dirs.home)));
                    }
                    Err(e) => {
                        choice = Choice::Keep;
                        detail = Some(format!("could not copy its definition ({e}); kept"));
                    }
                },
                Some(_) => {
                    detail = Some("its definition already exists in the new root".into());
                }
                None => {
                    choice = Choice::Keep;
                    detail = Some(format!(
                        "its definition is not in `{}` any more; kept",
                        old.name
                    ));
                }
            }
        }
        outcomes.push(PkgOutcome {
            name: name.clone(),
            provider: o.provider.clone(),
            version: o.version.clone(),
            choice,
            result: match choice {
                Choice::Remove => "pending",
                Choice::Keep => "kept",
                Choice::Adopt => "adopted",
            },
            detail,
        });
    }

    // Swap the pointer, record the roots, then reconcile.
    let was = roots::active_target(&ctx.dirs);
    let abs = std::path::absolute(&target.path).unwrap_or_else(|_| target.path.clone());
    if let Err(e) = dots_files::make_link(&abs, &ctx.dirs.active()) {
        let d = Diagnostic::from_code(
            "write-failed",
            &[
                ("path", &ctx.dirs.active().display().to_string()),
                ("detail", &e.to_string()),
            ],
        );
        return (fail(command, ExitCode::Error, vec![d], warnings), None);
    }
    roots::register(&mut state, &main, &main, roots::branch_of(&main));
    let old_id = roots::register(&mut state, &main, &old.path, old.branch.clone());
    let new_id = roots::register(&mut state, &main, &abs, target.branch.clone());
    state.previous_root = Some(old_id);
    roots::touch(&mut state, &new_id);
    if let Err(e) = state.save(&state_path) {
        restore_pointer(ctx, was.as_deref());
        let d = Diagnostic::from_code(
            "write-failed",
            &[
                ("path", &state_path.display().to_string()),
                ("detail", &e.to_string()),
            ],
        );
        return (fail(command, ExitCode::Error, vec![d], warnings), None);
    }

    let args = crate::reconcile::ApplyArgs {
        common: crate::reconcile::Args {
            targets: vec![],
            files_only: true,
            packages_only: false,
        },
        yes: true,
        dry_run: false,
        allow_downgrade: false,
        root: Some(target.path.clone()),
        sudo: dots_engine::SudoPolicy::Skip,
    };
    let (rep, _) = crate::reconcile::apply_inner_with(ctx, &args, "use", None, Some(&lock));
    if rep.exit != ExitCode::Success {
        // Put the pointer and the registry back: the machine stays on the old root.
        restore_pointer(ctx, was.as_deref());
        let mut st = State::load(&state_path).0;
        st.roots = before.0;
        st.previous_root = before.1;
        let _ = st.save(&state_path);
        let mut r = rep;
        r.command = command.to_string();
        r.warnings.extend(warnings);
        return (r, None);
    }
    warnings.extend(rep.warnings.iter().cloned());
    let files = rep.data["files"].clone();

    // The package choices, now that the new root is active.
    let run_id = new_run_id();
    let mut st = State::load(&state_path).0;
    let removals: Vec<usize> = outcomes
        .iter()
        .enumerate()
        .filter(|(_, o)| o.choice == Choice::Remove)
        .map(|(i, _)| i)
        .collect();
    if !removals.is_empty() {
        // The old root's registry: a package that came from a script provider exists only there.
        let from = if old.path.is_dir() {
            &old.path
        } else {
            &target.path
        };
        remove_packages(ctx, from, &run_id, &mut outcomes, &removals, &mut warnings);
    }
    for o in &outcomes {
        match o.result {
            "removed" => {
                st.packages.remove(&o.name);
            }
            "adopted" => {
                if let Some(p) = st.packages.get_mut(&o.name) {
                    p.root = Some(new_name.clone());
                }
            }
            _ => {}
        }
    }
    let _ = st.save(&state_path);

    // The journal: the switch itself, and one line per removal.
    let meta = JournalMeta {
        host: new_rc.m.facts.hostname.clone(),
        root: new_name.clone(),
        repo_rev: roots::git(&target.path, &["rev-parse", "--short=8", "HEAD"]).ok(),
        repo_dirty: roots::git(&target.path, &["status", "--porcelain"])
            .is_ok_and(|s| !s.is_empty()),
        upstream_rev: None,
        dots_version: env!("CARGO_PKG_VERSION").into(),
    };
    let journal = Journal::new(&ctx.dirs.journal(), &run_id, meta);
    let _ = journal.append(&JournalEntry {
        op: command.into(),
        pkg: String::new(),
        provider: None,
        from: Some(old.name.clone()),
        to: Some(new_name.clone()),
        exit: 0,
        dur_ms: 0,
        log: None,
        reason: None,
    });
    for o in outcomes.iter().filter(|o| o.choice == Choice::Remove) {
        let _ = journal.append(&JournalEntry {
            op: "remove".into(),
            pkg: o.name.clone(),
            provider: Some(o.provider.clone()),
            from: o.version.clone(),
            to: None,
            exit: i32::from(o.result != "removed"),
            dur_ms: 0,
            log: None,
            reason: None,
        });
    }

    let to = Known {
        id: Some(new_id),
        name: new_name,
        path: target.path.clone(),
        branch: target.branch.clone(),
        last_used: None,
    };
    let data = json!({
        "changed": true,
        "from": root_json(&old),
        "to": root_json(&to),
        "files": files,
        "packages": outcomes.iter().map(PkgOutcome::json).collect::<Vec<_>>(),
    });
    let mut r = Report::ok(command, data).with_headline(
        Tone::Ok,
        match &to.branch {
            Some(b) if *b != to.name => format!("Switched to {} (branch {b})", to.name),
            _ => format!("Switched to {}", to.name),
        },
    );
    r.warnings = warnings;
    if let Some(sec) = files_section(&files, &ctx.dirs.home) {
        r.push(sec);
    }
    if !outcomes.is_empty() {
        r.push(packages_section(&outcomes, &old.name, &to.name));
    }
    (r, Some(old.path))
}

/// The packages a root wants on this machine (active in its resolution: in a selected bundle,
/// not excluded, not for another platform).
fn declared_in(rc: &crate::context::RepoCtx) -> BTreeSet<String> {
    let settings = crate::config_cmd::settings_for(rc);
    let none = dots_providers::Registry::new();
    let installed = dots_resolve::InstalledMap::new();
    dots_resolve::resolve_full(
        &dots_resolve::Inputs {
            repo: &rc.repo,
            machine: &rc.m.machine,
            facts: &rc.m.facts,
            chain: &rc.chain,
            providers: &none,
            installed: &installed,
        },
        &dots_resolve::NoOffers,
        &settings,
    )
    .active()
    .map(|p| p.name.clone())
    .collect()
}

fn restore_pointer(ctx: &Context, was: Option<&Path>) {
    match was {
        Some(p) => {
            let _ = dots_files::make_link(p, &ctx.dirs.active());
        }
        None => {
            let _ = std::fs::remove_file(ctx.dirs.active());
        }
    }
}

fn files_section(files: &Value, home: &Path) -> Option<Block> {
    let mut t = Table::new().column("file", 3);
    let mut n = 0;
    for f in files.as_array()? {
        let marker = match f["action"].as_str() {
            Some("create") => Marker::Add,
            Some("remove") => Marker::Remove,
            Some("update" | "replace") => Marker::Change,
            _ => continue,
        };
        let dst = f["dst"].as_str().unwrap_or("");
        let pkg = f["package"].as_str().unwrap_or("");
        t.push(Row::named(marker, Cell::path(tilde(Path::new(dst), home))).cell(Cell::muted(pkg)));
        n += 1;
    }
    (n > 0).then(|| Block::Section(Section::new("FILES").block(t)))
}

fn packages_section(outcomes: &[PkgOutcome], old: &str, new: &str) -> Block {
    let mut lines = vec![format!("installed in `{old}`, not declared in `{new}`:")];
    for o in outcomes {
        let v = o
            .version
            .as_deref()
            .map_or(String::new(), |v| format!(" {v}"));
        let what = match o.result {
            "removed" => "removed".to_string(),
            "kept" => "kept (orphan)".to_string(),
            "adopted" => format!("adopted into `{new}`"),
            other => other.to_string(),
        };
        let extra = o
            .detail
            .as_deref()
            .map_or(String::new(), |d| format!(" ({d})"));
        lines.push(format!("  {} ({}{v}): {what}{extra}", o.name, o.provider));
    }
    Block::Code {
        title: Some("PACKAGES".into()),
        lines,
    }
}

/// Uninstall the packages chosen `remove`, through their provider, one by one. A provider that
/// cannot do it (or a removal that would take other packages along) leaves the package
/// installed and says why.
fn remove_packages(
    ctx: &Context,
    root: &Path,
    run_id: &str,
    outcomes: &mut [PkgOutcome],
    which: &[usize],
    warnings: &mut Vec<Diagnostic>,
) {
    let p = match crate::reconcile::prepare(ctx, Some(root), run_id) {
        Ok(p) => p,
        Err((errors, _)) => {
            for i in which {
                outcomes[*i].result = "kept";
                outcomes[*i].detail = Some(format!(
                    "could not read the providers ({}); kept",
                    errors.first().map_or("", |e| e.message.as_str())
                ));
            }
            return;
        }
    };
    let cmd_ctx = crate::providers::exec_ctx(&ctx.dirs, ctx.opts.offline, false, run_id);
    let use_sudo = p.rc.m.facts.user != "root";
    for &i in which {
        let (name, provider_id) = (outcomes[i].name.clone(), outcomes[i].provider.clone());
        let state = State::load(&ctx.dirs.state_json()).0;
        let native = state
            .packages
            .get(&name)
            .map_or(name.clone(), |o| o.name.clone());
        let Some(provider) = p.registry.get_for(&provider_id, &name) else {
            outcomes[i].result = "kept";
            outcomes[i].detail = Some(format!("`{provider_id}` is not available here; kept"));
            continue;
        };
        if !p
            .installed
            .get(&provider_id)
            .is_some_and(|m| m.contains_key(&native))
        {
            // Already gone: nothing to uninstall.
            outcomes[i].result = "removed";
            outcomes[i].detail = Some("it was not installed any more".into());
            continue;
        }
        let wanted = crate::migrate::wanted_for(&p, &provider_id, &name, None);
        let mut ran = crate::migrate::Ran::default();
        match crate::migrate::run_op_checked(
            provider,
            &cmd_ctx,
            &provider_id,
            OpKind::Remove,
            Spec::new(&native),
            None,
            &wanted,
            use_sudo,
            &mut ran,
            true,
        ) {
            Ok(()) => outcomes[i].result = "removed",
            Err(e) => {
                outcomes[i].result = "kept";
                outcomes[i].detail = Some(format!("could not remove it: {e}"));
                warnings.push(Diagnostic::from_code(
                    "action-failed",
                    &[("package", &name), ("action", "remove"), ("detail", &e)],
                ));
            }
        }
    }
}

// ---------------------------------------------------------------------------------- commands

/// `dots use <name|path|->`.
pub fn use_cmd(ctx: &Context, spec: &str, packages: Option<&str>) -> Report {
    let choice = match parse_choice("use", packages) {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let state = State::load(&ctx.dirs.state_json()).0;
    let main = main_root(ctx);
    let target = match roots::resolve(&ctx.dirs, &state, &main, spec) {
        Ok(k) => k,
        Err(d) => return fail("use", ExitCode::Error, vec![*d], vec![]),
    };
    let (mut r, _) = switch(
        ctx,
        &Switch {
            command: "use",
            packages: choice,
        },
        &target,
    );
    if r.is_ok() && r.data["changed"] == true {
        // `use -` should say where "back" goes next time.
        let back = r.data["from"]["name"]
            .as_str()
            .unwrap_or("main")
            .to_string();
        r.push(Block::text(format!(
            "Switch back with `dots use {back}` (or `dots use -`)."
        )));
    }
    r
}

/// Is `from` a source (an `[[upstream]]` alias, `owner/repo`, `github:...`, a path) rather than a
/// git ref of the main repo? A name that is a ref wins, so `--from main` keeps meaning the
/// branch.
fn from_is_source(ctx: &Context, main: &Path, from: &str) -> bool {
    let is_ref = roots::git(
        main,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{from}^{{commit}}"),
        ],
    )
    .is_ok();
    !is_ref && crate::share::parse_source(ctx, from).is_ok()
}

/// `dots try <name> [--from <ref|source>]`. With a source, `<name>` is a package of it: the trial
/// worktree follows that one package (the `[[upstream]]` entry and its lock pin are written in
/// the trial's root, committed on its branch), and the main repo is not touched.
pub fn try_cmd(
    ctx: &Context,
    name: &str,
    from: Option<&str>,
    packages: Option<&str>,
    yes: bool,
    accept_skills: bool,
) -> Report {
    let choice = match parse_choice("try", packages) {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let valid = !name.is_empty()
        && !name.starts_with(['-', '.'])
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if !valid {
        return fail(
            "try",
            ExitCode::Usage,
            vec![Diagnostic::from_code("bad-root-name", &[("name", name)])],
            vec![],
        );
    }
    let main = main_root(ctx);
    if roots::git(&main, &["rev-parse", "--git-dir"]).is_err() {
        return fail(
            "try",
            ExitCode::Error,
            vec![Diagnostic::from_code(
                "not-a-git-repo",
                &[("root", &main.display().to_string())],
            )],
            vec![],
        );
    }
    let source_from = from.filter(|f| from_is_source(ctx, &main, f));
    let branch = format!("try/{name}");
    let mut dir = main.as_os_str().to_owned();
    dir.push(".worktrees");
    let path = PathBuf::from(dir).join(name);
    let state = State::load(&ctx.dirs.state_json()).0;
    if path.exists() {
        // A trial that is already there is switched to, not recreated.
        let known = roots::known(&state, &main);
        if known.iter().any(|k| roots::same(&k.path, &path)) {
            let k = known.into_iter().find(|k| roots::same(&k.path, &path));
            if let Some(k) = k {
                let (mut r, _) = switch(
                    ctx,
                    &Switch {
                        command: "try",
                        packages: choice,
                    },
                    &k,
                );
                return finish_try(&mut r, name, &k, from, false, TrialSource::default());
            }
        }
        return fail(
            "try",
            ExitCode::Error,
            vec![Diagnostic::from_code(
                "worktree-exists",
                &[("path", &path.display().to_string()), ("name", name)],
            )],
            vec![],
        );
    }
    let exists = roots::git(
        &main,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch}"),
        ],
    )
    .is_ok();
    let path_arg = path.display().to_string();
    let added = if exists {
        roots::git(&main, &["worktree", "add", &path_arg, &branch])
    } else {
        let base = match source_from {
            Some(_) => "HEAD",
            None => from.unwrap_or("HEAD"),
        };
        roots::git(&main, &["worktree", "add", "-b", &branch, &path_arg, base])
    };
    if let Err(detail) = added {
        return fail(
            "try",
            ExitCode::Error,
            vec![Diagnostic::from_code(
                "worktree-failed",
                &[("detail", &detail)],
            )],
            vec![],
        );
    }
    // A package from a source: follow it inside the trial. The review and the confirmation are
    // `add`'s; a refusal or a failure removes the worktree again.
    let mut trial_source = TrialSource::default();
    if let Some(src) = source_from {
        let target = ["pkg".to_string(), format!("{src}:{name}")];
        let rep = crate::add::run(
            ctx,
            &crate::add::Args {
                target: &target,
                copy: false,
                as_name: None,
                category: None,
                no_deps: false,
                dry_run: false,
                yes,
                accept_skills,
                exclude: &[],
                commit: true,
                root: Some(&path),
            },
        );
        if !rep.is_ok() {
            let _ = roots::git(&main, &["worktree", "remove", "--force", &path_arg]);
            if !exists {
                let _ = roots::git(&main, &["branch", "-D", &branch]);
            }
            let mut r = Report::failure("try", rep.exit, rep.errors);
            r.warnings = rep.warnings;
            return r;
        }
        trial_source.json = rep.data["source"].clone();
        trial_source.skills = rep.data["skills"].clone();
        trial_source.warnings = rep.warnings;
        trial_source.blocks = rep.blocks;
    }
    let k = Known {
        id: None,
        name: roots::name_for(Some(&branch), &path),
        path,
        branch: Some(branch),
        last_used: None,
    };
    let (mut r, _) = switch(
        ctx,
        &Switch {
            command: "try",
            packages: choice,
        },
        &k,
    );
    finish_try(&mut r, name, &k, from, !exists, trial_source)
}

/// What `add` said when the trial followed a package from a source.
#[derive(Default)]
struct TrialSource {
    json: Value,
    /// The skills the trial's add showed, and what became of each.
    skills: Value,
    warnings: Vec<Diagnostic>,
    blocks: Vec<Block>,
}

fn finish_try(
    r: &mut Report,
    name: &str,
    k: &Known,
    from: Option<&str>,
    created: bool,
    src: TrialSource,
) -> Report {
    let mut out = std::mem::replace(r, Report::ok("try", json!({})));
    if out.is_ok() && out.data.is_object() {
        out.data["trial"] = json!({
            "name": name,
            "branch": k.branch,
            "path": k.path.display().to_string(),
            "from": from,
            "created": created,
            "source": src.json,
        });
        // The skills of the package followed in the trial: read them here, and see which were
        // accepted (`--accept-skills`) and which are held.
        out.data["skills"] = if src.skills.is_null() {
            json!([])
        } else {
            src.skills.clone()
        };
        let back = out.data["from"]["name"]
            .as_str()
            .unwrap_or("main")
            .to_string();
        let branch = k.branch.clone().unwrap_or_default();
        let headline = if created {
            format!("Trying {name} on branch {branch}")
        } else {
            format!("Back to the trial {name} (branch {branch})")
        };
        if out.data["changed"] == true {
            out.blocks.retain(|b| !matches!(b, Block::Headline { .. }));
            out.headline = None;
            let mut o = out.with_headline(Tone::Ok, headline);
            o.warnings.extend(src.warnings);
            for b in src.blocks {
                o.push(b);
            }
            if !src.json.is_null() {
                o.push(Block::text(
                    "Followed in this trial only; the main repo is unchanged. `dots apply` installs it."
                        .to_string(),
                ));
            }
            o.push(Block::text(format!("Trial checkout: {}", k.path.display())));
            o.push(Block::text(format!("Switch back with `dots use {back}`.")));
            return o;
        }
    }
    out
}

/// `dots roots`.
pub fn roots_cmd(ctx: &Context) -> Report {
    let main = main_root(ctx);
    let state = State::load(&ctx.dirs.state_json()).0;
    let cur = crate::context::load_machine(ctx, None).ok();
    let (active_path, missing) = match &cur {
        Some(m) => (
            Some(m.ident.missing.clone().unwrap_or_else(|| m.root.clone())),
            m.ident.missing.is_some(),
        ),
        None => (None, false),
    };
    let all = roots::known(&state, &main);
    let is_active = |k: &Known| {
        active_path
            .as_deref()
            .is_some_and(|a| roots::same(a, &k.path))
    };
    let rows: Vec<Value> = all
        .iter()
        .map(|k| {
            json!({
                "id": k.id,
                "name": k.name,
                "path": k.path.display().to_string(),
                "branch": k.branch,
                "last_used": k.last_used,
                "active": is_active(k),
                "missing": !k.path.is_dir(),
            })
        })
        .collect();
    let active_name = all.iter().find(|k| is_active(k)).map(|k| k.name.clone());
    let mut r = Report::ok("roots", json!({ "active": active_name, "roots": rows }));
    if let Some(m) = &cur {
        r.warnings.extend(
            m.warnings
                .iter()
                .filter(|w| w.code == "active-root-missing")
                .cloned(),
        );
    }
    let n = all.len();
    r = r.with_headline(
        if missing { Tone::Warn } else { Tone::Info },
        format!(
            "{n} root{}; active: {}",
            if n == 1 { "" } else { "s" },
            active_name.as_deref().unwrap_or("none")
        ),
    );
    let mut t = Table::new()
        .column("root", 6)
        .column("branch", 4)
        .column("path", 5)
        .styled_column("last used", 2, dots_core::Style::Muted);
    for k in &all {
        let gone = !k.path.is_dir();
        let lead = if is_active(k) {
            Lead::State(dots_core::State::Ok)
        } else if gone {
            Lead::State(dots_core::State::Dangling)
        } else {
            Lead::None
        };
        let mut name = k.name.clone();
        if is_active(k) {
            name.push_str(" (active)");
        }
        if gone {
            name.push_str(" (missing)");
        }
        t.push(
            Row::named(lead, Cell::accent(name))
                .cell(k.branch.clone().unwrap_or_else(|| "-".into()))
                .cell(Cell::path(tilde(&k.path, &ctx.dirs.home)))
                .cell(Cell::muted(
                    k.last_used.as_deref().map_or("-".to_string(), |s| {
                        s.replace('T', " ").chars().take(16).collect()
                    }),
                )),
        );
    }
    r.push(Block::Section(Section::new("ROOTS").block(t)));
    r
}

// ------------------------------------------------------------------------------------- diff

fn walk(dir: &Path, rel: &str, out: &mut BTreeMap<String, String>, skip: &dyn Fn(&str) -> bool) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let r = if rel.is_empty() {
            name.clone()
        } else {
            format!("{rel}/{name}")
        };
        if skip(&r) {
            continue;
        }
        let path = e.path();
        if path.is_dir() {
            walk(&path, &r, out, skip);
        } else if let Ok(b) = std::fs::read(&path) {
            out.insert(r, dots_files::sha256_hex(&b));
        }
    }
}

/// The files that make up one package, relative to it, with their hashes (its definition file
/// and manual actions are compared as package fields, not here).
fn package_files(dir: &Path) -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    walk(dir, "", &mut m, &|r| {
        r == "package.toml" || r.starts_with("manual/") || r == "manual"
    });
    m
}

/// `package.toml` as `key -> text` per top-level item.
fn definition(dir: &Path) -> BTreeMap<String, String> {
    let text = std::fs::read_to_string(dir.join("package.toml")).unwrap_or_default();
    let Ok(doc) = text.parse::<toml_edit::DocumentMut>() else {
        return BTreeMap::new();
    };
    doc.iter()
        .map(|(k, v)| (k.to_string(), v.to_string().trim().to_string()))
        .collect()
}

/// Items of a table-valued key (`settings`, `providers`) as `sub-key -> text`.
fn subkeys(dir: &Path, key: &str) -> BTreeMap<String, String> {
    let text = std::fs::read_to_string(dir.join("package.toml")).unwrap_or_default();
    let Ok(doc) = text.parse::<toml_edit::DocumentMut>() else {
        return BTreeMap::new();
    };
    let Some(t) = doc.get(key).and_then(|i| i.as_table_like()) else {
        return BTreeMap::new();
    };
    t.iter()
        .map(|(k, v)| (k.to_string(), v.to_string().trim().to_string()))
        .collect()
}

const SYSTEM_KEYS: [&str; 3] = ["defaults", "registry", "xdg"];

struct Delta {
    packages: Vec<Value>,
    files: Vec<Value>,
    settings: Vec<Value>,
}

fn change(op: &str, mut v: Value) -> Value {
    v["change"] = json!(op);
    v
}

fn diff_roots(a: &Repo, b: &Repo) -> Delta {
    let mut d = Delta {
        packages: vec![],
        files: vec![],
        settings: vec![],
    };
    let names: BTreeSet<&String> = a.packages.keys().chain(b.packages.keys()).collect();
    for name in names {
        let (pa, pb) = (a.packages.get(name), b.packages.get(name));
        let fa = pa.map(|p| package_files(&p.dir)).unwrap_or_default();
        let fb = pb.map(|p| package_files(&p.dir)).unwrap_or_default();
        let paths: BTreeSet<&String> = fa.keys().chain(fb.keys()).collect();
        for path in paths {
            let op = match (fa.get(path), fb.get(path)) {
                (None, Some(_)) => "added",
                (Some(_), None) => "removed",
                (Some(x), Some(y)) if x != y => "changed",
                _ => continue,
            };
            d.files
                .push(change(op, json!({ "package": name, "path": path })));
        }
        match (pa, pb) {
            (None, Some(_)) => d.packages.push(change("added", json!({ "name": name }))),
            (Some(_), None) => d.packages.push(change("removed", json!({ "name": name }))),
            (Some(x), Some(y)) => {
                let (da, db) = (definition(&x.dir), definition(&y.dir));
                let keys: BTreeSet<&String> = da.keys().chain(db.keys()).collect();
                let fields: Vec<&String> = keys
                    .iter()
                    .filter(|k| {
                        da.get(**k) != db.get(**k)
                            && !SYSTEM_KEYS.contains(&k.as_str())
                            && k.as_str() != "settings"
                    })
                    .copied()
                    .collect();
                if !fields.is_empty() {
                    d.packages
                        .push(change("changed", json!({ "name": name, "fields": fields })));
                }
                let (sa, sb) = (subkeys(&x.dir, "settings"), subkeys(&y.dir, "settings"));
                let ks: BTreeSet<&String> = sa.keys().chain(sb.keys()).collect();
                for k in ks {
                    let op = match (sa.get(k), sb.get(k)) {
                        (None, Some(_)) => "added",
                        (Some(_), None) => "removed",
                        (Some(p), Some(q)) if p != q => "changed",
                        _ => continue,
                    };
                    d.settings.push(change(
                        op,
                        json!({ "package": name, "key": format!("{name}.{k}"),
                                "from": sa.get(k), "to": sb.get(k) }),
                    ));
                }
                for sys in SYSTEM_KEYS {
                    if da.get(sys) != db.get(sys) {
                        let op = match (da.get(sys), db.get(sys)) {
                            (None, _) => "added",
                            (_, None) => "removed",
                            _ => "changed",
                        };
                        d.settings.push(change(
                            op,
                            json!({ "package": name, "key": format!("{name} [{sys}]") }),
                        ));
                    }
                }
            }
            (None, None) => {}
        }
        // Settings of a package that exists on one side only.
        if pa.is_none() != pb.is_none() {
            let (p, op) = match (pa, pb) {
                (None, Some(p)) => (p, "added"),
                (Some(p), _) => (p, "removed"),
                _ => continue,
            };
            for k in subkeys(&p.dir, "settings").keys() {
                d.settings.push(change(
                    op,
                    json!({ "package": name, "key": format!("{name}.{k}") }),
                ));
            }
            let def = definition(&p.dir);
            for sys in SYSTEM_KEYS.iter().filter(|s| def.contains_key(**s)) {
                d.settings.push(change(
                    op,
                    json!({ "package": name, "key": format!("{name} [{sys}]") }),
                ));
            }
        }
    }
    // Overrides, machine profiles and the repo manifest: the rest of the desired state.
    for sub in ["overrides", "machines"] {
        let (mut ha, mut hb) = (BTreeMap::new(), BTreeMap::new());
        walk(&a.root.join(sub), sub, &mut ha, &|_| false);
        walk(&b.root.join(sub), sub, &mut hb, &|_| false);
        let paths: BTreeSet<&String> = ha.keys().chain(hb.keys()).collect();
        for path in paths {
            let op = match (ha.get(path), hb.get(path)) {
                (None, Some(_)) => "added",
                (Some(_), None) => "removed",
                (Some(x), Some(y)) if x != y => "changed",
                _ => continue,
            };
            d.files
                .push(change(op, json!({ "package": Value::Null, "path": path })));
        }
    }
    let hash = |r: &Repo| {
        std::fs::read(r.root.join("dots.toml"))
            .ok()
            .map(|b| dots_files::sha256_hex(&b))
    };
    if hash(a) != hash(b) {
        d.files.push(change(
            "changed",
            json!({ "package": Value::Null, "path": "dots.toml" }),
        ));
    }
    d
}

fn marker(op: &str) -> Marker {
    match op {
        "added" => Marker::Add,
        "removed" => Marker::Remove,
        _ => Marker::Change,
    }
}

/// `dots diff <a>..<b>`.
pub fn diff_cmd(ctx: &Context, range: &str) -> Report {
    let Some((sa, sb)) = range
        .split_once("..")
        .filter(|(x, y)| !x.is_empty() && !y.is_empty() && !y.contains(".."))
    else {
        return fail(
            "diff",
            ExitCode::Usage,
            vec![Diagnostic::from_code("bad-root-range", &[("value", range)])],
            vec![],
        );
    };
    let main = main_root(ctx);
    let state = State::load(&ctx.dirs.state_json()).0;
    let mut sides: Vec<(Known, Repo)> = Vec::new();
    let mut warnings = Vec::new();
    for spec in [sa, sb] {
        let k = match roots::resolve(&ctx.dirs, &state, &main, spec) {
            Ok(k) => k,
            Err(d) => return fail("diff", ExitCode::Error, vec![*d], vec![]),
        };
        if !k.path.is_dir() {
            let d = Diagnostic::from_code(
                "root-missing",
                &[("name", &k.name), ("path", &k.path.display().to_string())],
            );
            return fail("diff", ExitCode::Error, vec![d], vec![]);
        }
        match load_repo(ctx, Some(&k.path)) {
            Ok(mut rc) => {
                warnings.extend(
                    rc.m.warnings
                        .drain(..)
                        .filter(|w| w.code != "active-root-missing"),
                );
                sides.push((k, rc.repo));
            }
            Err((errors, w)) => return fail("diff", ExitCode::Error, errors, w),
        }
    }
    let d = diff_roots(&sides[0].1, &sides[1].1);
    let (a, b) = (&sides[0].0, &sides[1].0);
    let empty = d.packages.is_empty() && d.files.is_empty() && d.settings.is_empty();
    let mut r = Report::ok(
        "diff",
        json!({
            "a": root_json(a),
            "b": root_json(b),
            "changed": !empty,
            "packages": d.packages,
            "files": d.files,
            "settings": d.settings,
        }),
    );
    r.warnings = warnings;
    if empty {
        return r.with_headline(
            Tone::Muted,
            format!("{} and {} declare the same state", a.name, b.name),
        );
    }
    r = r.with_headline(
        Tone::Info,
        format!(
            "{} -> {}: {} package change{}, {} file{}, {} setting{}",
            a.name,
            b.name,
            d.packages.len(),
            if d.packages.len() == 1 { "" } else { "s" },
            d.files.len(),
            if d.files.len() == 1 { "" } else { "s" },
            d.settings.len(),
            if d.settings.len() == 1 { "" } else { "s" },
        ),
    );
    let s = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
    if !d.packages.is_empty() {
        let mut t =
            Table::new()
                .column("package", 6)
                .styled_column("what", 3, dots_core::Style::Muted);
        for p in &d.packages {
            let what = match p["fields"].as_array() {
                Some(f) => f
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", "),
                None => String::new(),
            };
            t.push(
                Row::named(marker(&s(p, "change")), Cell::accent(s(p, "name")))
                    .cell(Cell::muted(what)),
            );
        }
        r.push(Block::Section(Section::new("PACKAGES").block(t)));
    }
    if !d.files.is_empty() {
        let mut t = Table::new().column("file", 6);
        for f in &d.files {
            let path = match f["package"].as_str() {
                Some(p) => format!("{p}/{}", s(f, "path")),
                None => s(f, "path"),
            };
            t.push(Row::named(marker(&s(f, "change")), Cell::path(path)));
        }
        r.push(Block::Section(Section::new("FILES").block(t)));
    }
    if !d.settings.is_empty() {
        let mut t =
            Table::new()
                .column("setting", 6)
                .styled_column("change", 3, dots_core::Style::Muted);
        for x in &d.settings {
            let note = match (x["from"].as_str(), x["to"].as_str()) {
                (Some(f), Some(to)) => format!("{f} -> {to}"),
                _ => String::new(),
            };
            t.push(
                Row::named(marker(&s(x, "change")), Cell::accent(s(x, "key")))
                    .cell(Cell::muted(note)),
            );
        }
        r.push(Block::Section(Section::new("SETTINGS").block(t)));
    }
    r
}
