//! `dots plan` and `dots apply`: wire the engine to the real machine.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use dots_core::{Diagnostic, ExitCode, Report};
use dots_engine::{
    ApplyConfig, ApplyReport, Inputs, JournalMeta, Mode, Observer, Prompter, RunLock, Scope,
    Status, apply_observed, new_run_id, plan, plan_json,
};
use dots_resolve::resolve_full;

use crate::app::Context;
use crate::context::{RepoCtx, load_repo};
use crate::files_phase::RepoFiles;
use crate::providers;
use crate::services_phase::RepoServices;
use crate::settings_phase::RepoSettings;

/// The files phase: `dots-files` over the loaded repo.
fn files_phase<'a>(p: &'a Prepared, dirs: &'a dots_core::Dirs) -> RepoFiles<'a> {
    RepoFiles {
        dirs,
        rc: &p.rc,
        resolution: &p.resolution,
    }
}

/// The settings phase: `dots-settings` over the loaded repo.
fn settings_phase<'a>(p: &'a Prepared, ctx: &'a dots_providers::Ctx) -> RepoSettings<'a> {
    RepoSettings {
        rc: &p.rc,
        resolution: &p.resolution,
        ctx,
    }
}

/// The hooks phase: the script runtime over the loaded repo.
fn hooks_phase<'a>(
    p: &'a Prepared,
    dirs: &'a dots_core::Dirs,
    settings: &'a dots_config::Settings,
) -> crate::hooks_phase::RepoHooks<'a> {
    crate::hooks_phase::RepoHooks {
        repo: &p.rc.repo,
        facts: &p.rc.m.facts,
        dirs,
        root: &p.rc.m.root,
        tags: &p.rc.m.machine.tags,
        settings,
    }
}

/// The services phase: `dots-services` over the loaded repo.
fn services_phase<'a>(
    p: &'a Prepared,
    ctx: &'a dots_providers::Ctx,
    dirs: &'a dots_core::Dirs,
) -> RepoServices<'a> {
    RepoServices {
        rc: &p.rc,
        resolution: &p.resolution,
        ctx,
        dirs,
    }
}

pub struct Args {
    pub targets: Vec<String>,
    pub files_only: bool,
    pub packages_only: bool,
}

impl Args {
    fn scope(&self) -> Scope {
        Scope {
            targets: self.targets.clone(),
            files_only: self.files_only,
            packages_only: self.packages_only,
        }
    }
}

fn failure(
    cmd: &str,
    exit: ExitCode,
    errors: Vec<Diagnostic>,
    warnings: Vec<Diagnostic>,
) -> Report {
    let mut r = Report::failure(cmd, exit, errors);
    r.warnings = warnings;
    r
}

/// Split resolution diagnostics: a package nothing can install is a warning (the plan lists it
/// as not planned), anything else is an error.
fn split(rc: &RepoCtx, res: &dots_resolve::Resolution) -> (Vec<Diagnostic>, Vec<Diagnostic>) {
    let mut errors = Vec::new();
    let mut warnings = rc.m.warnings.clone();
    for d in &res.errors {
        if d.code == "no-provider-satisfies" {
            warnings.push(d.clone());
        } else {
            errors.push(d.clone());
        }
    }
    warnings.extend(res.warnings.iter().cloned());
    // Invalid setting values and bundle conflicts stop a run; stale values only warn.
    let settings = crate::config_cmd::settings_for(rc);
    errors.extend(settings.errors);
    warnings.extend(settings.warnings);
    (errors, warnings)
}

fn git(root: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

pub(crate) fn journal_meta(rc: &RepoCtx) -> JournalMeta {
    JournalMeta {
        host: rc.m.facts.hostname.clone(),
        root: rc.m.ident.name.clone(),
        repo_rev: git(&rc.m.root, &["rev-parse", "--short=8", "HEAD"]),
        repo_dirty: git(&rc.m.root, &["status", "--porcelain"]).is_some_and(|s| !s.is_empty()),
        upstream_rev: None,
        dots_version: env!("CARGO_PKG_VERSION").into(),
    }
}

/// Everything both commands compute before the engine: the loaded repo, the registry of real
/// providers, installed state and the resolution.
pub(crate) struct Prepared {
    pub(crate) rc: RepoCtx,
    pub(crate) registry: dots_providers::Registry,
    pub(crate) installed: dots_resolve::InstalledMap,
    pub(crate) resolution: dots_resolve::Resolution,
    /// What providers offered while resolving, reused by the planner's drift checks.
    pub(crate) offered: providers::OfferAnswers,
    pub(crate) pctx: dots_providers::Ctx,
    /// `dots.lock`, and this machine's platform key in it.
    pub(crate) lock: dots_lock::Lock,
    pub(crate) machine_key: String,
    /// The script provider instances, for the hashes of what they downloaded.
    pub(crate) scripts: providers::ScriptHandles,
    /// Queries that timed out while reading installed state.
    pub(crate) problems: providers::QueryProblems,
}

pub(crate) fn prepare(
    ctx: &Context,
    root: Option<&Path>,
    run_id: &str,
) -> Result<Prepared, (Vec<Diagnostic>, Vec<Diagnostic>)> {
    let rc = load_repo(ctx, root)?;
    let pctx = providers::with_env_path(
        providers::exec_ctx(&ctx.dirs, ctx.opts.offline, false, run_id),
        &rc,
        &ctx.dirs,
    );
    let settings = crate::config_cmd::settings_for(&rc);
    let (registry, scripts) = providers::registry_with_handles(
        &ctx.dirs,
        &pctx,
        &rc.m.facts,
        Some(&rc.repo),
        &rc.m.root,
        providers::ScriptInputs {
            tags: &rc.m.machine.tags,
            settings: &settings,
            machine_provider: &rc.m.machine.provider,
        },
    );
    let (installed, problems) = providers::installed_with_problems(&registry, &pctx);
    let lock = dots_lock::Lock::load(&crate::lock_cmd::path(&rc.m.root))
        .map_err(|d| (vec![d], rc.m.warnings.clone()))?;
    let machine_key = crate::lock_cmd::machine_key(&rc);
    // Provider choice is constraint-aware: ask what providers offer when a constraint needs it.
    let offered;
    let resolution = {
        let inputs = dots_resolve::Inputs {
            repo: &rc.repo,
            machine: &rc.m.machine,
            facts: &rc.m.facts,
            chain: &rc.chain,
            providers: &registry,
            installed: &installed,
        };
        // A dry pass records which (provider, spec) pairs the constraint checks ask about, so
        // the real pass asks each shared provider once for all of them (a `brew info` call
        // is about a second; one per package made a plan take minutes).
        let recorder = providers::RecordingOffers::default();
        let _ = resolve_full(&inputs, &recorder, &settings);
        let offers =
            providers::LiveOffers::with_candidates(&registry, &pctx, recorder.into_candidates());
        let resolution = resolve_full(&inputs, &offers, &settings);
        offered = offers.answers();
        resolution
    };
    Ok(Prepared {
        rc,
        registry,
        installed,
        resolution,
        offered,
        pctx,
        lock,
        machine_key,
        scripts,
        problems,
    })
}

/// Live offers for the planner, told up front which (provider, spec) pairs it will ask
/// about (the lock-drift and range checks of `plan_packages`), so each shared provider is
/// queried once with all of them instead of once per package.
fn offers_for<'a>(
    p: &'a Prepared,
    pctx: &'a dots_providers::Ctx,
    upgrading: &BTreeSet<String>,
) -> providers::LiveOffers<'a> {
    let mut cands = Vec::new();
    for pr in p.resolution.active() {
        let Some(choice) = pr.chosen_provider() else {
            continue;
        };
        if upgrading.contains(&pr.name) {
            continue;
        }
        let exact = p
            .registry
            .get_for(&choice.id, &pr.name)
            .map(|x| x.caps().exact_version);
        let platform = dots_lock::platform_for(&choice.id, &p.machine_key);
        let locked = p
            .lock
            .pkg(&pr.name, &platform)
            .is_some_and(|r| r.provider == choice.id);
        if !(pr.wanted.is_range() || (locked && exact != Some(dots_providers::Support::Yes))) {
            continue;
        }
        let pkg = p.rc.repo.packages.get(&pr.name);
        let cfg = pkg.and_then(|k| k.providers.get(&choice.id));
        cands.push(providers::OfferCandidate {
            provider: choice.id.clone(),
            pkg: pr.name.clone(),
            spec: dots_resolve::spec_for_in(&choice.native_name, cfg, pkg.map(|k| k.dir.as_path())),
        });
    }
    providers::LiveOffers::with_candidates(&p.registry, pctx, cands).seeded(p.offered.clone())
}

// ------------------------------------------------------------------------------ plan

/// The transient "what is it doing" line on stderr while a command works out its plan. Does
/// nothing off a terminal or under `--quiet`; erased when dropped.
pub(crate) fn working(ctx: &Context, label: &str) -> Option<dots_ui::phase::PhaseGuard> {
    (!ctx.opts.quiet).then(|| {
        let ui = dots_ui::Ui::from_process(&ctx.opts, &dots_core::ProcessEnv);
        dots_ui::phase::start(&ui, label)
    })
}

/// Packages named on the command line that this machine does not act on (not in the profile,
/// inert here, excluded or replaced): `plan <pkg>` used to say "Nothing to do" for them.
pub(crate) fn inactive_targets(
    repo: &dots_model::Repo,
    resolution: &dots_resolve::Resolution,
    targets: &[String],
) -> Vec<Diagnostic> {
    use dots_resolve::PackageState;
    targets
        .iter()
        .filter_map(|t| {
            let name = t.strip_prefix("pkg:").unwrap_or(t);
            if !repo.packages.contains_key(name) {
                return None;
            }
            let (detail, hint) = match resolution.get(name).map(|p| &p.state) {
                Some(PackageState::Active) => return None,
                None => (
                    "not in this machine's profile".to_string(),
                    format!(
                        "No selected bundle lists it and no included package requires it. Add a bundle that lists it to `bundles` in machine.toml (`dots config`), or run `dots why {name}`."
                    ),
                ),
                Some(PackageState::Inert { condition }) if condition.is_empty() => (
                    "not applicable on this machine".to_string(),
                    format!("Run `dots why {name}` to see which condition rules it out."),
                ),
                Some(PackageState::Inert { condition }) => (
                    format!("not applicable on this machine (`{condition}` is false)"),
                    format!("Run `dots why {name}` for the details."),
                ),
                Some(PackageState::Excluded) => (
                    "excluded on this machine".to_string(),
                    "Remove it from `exclude` in machine.toml to include it.".to_string(),
                ),
                Some(PackageState::Blocked { reason }) => (
                    format!("blocked by policy ({reason})"),
                    "Set `scripts = \"allow\"` on the `[[upstream]]` entry to allow its scripts."
                        .to_string(),
                ),
                Some(PackageState::Replaced { by }) => (
                    format!("replaced by `{by}`"),
                    format!("`{by}` declares `replaces`; run `dots why {name}` for the details."),
                ),
            };
            Some(Diagnostic::from_code(
                "target-not-active",
                &[("name", name), ("detail", &detail), ("hint", &hint)],
            ))
        })
        .collect()
}

pub fn plan_cmd(ctx: &Context, args: &Args, check: bool) -> Report {
    let run_id = new_run_id();
    let _working = working(ctx, "Reading your repo");
    let p = match prepare(ctx, None, &run_id) {
        Ok(p) => p,
        Err((e, w)) => return failure("plan", ExitCode::Error, e, w),
    };
    dots_ui::phase::note("Working out what to change");
    let (errors, mut warnings) = split(&p.rc, &p.resolution);
    if !errors.is_empty() {
        return failure("plan", ExitCode::Error, errors, warnings);
    }
    warnings.extend(p.problems.warnings.iter().cloned());
    let files = files_phase(&p, &ctx.dirs);
    let settings = settings_phase(&p, &p.pctx);
    let services = services_phase(&p, &p.pctx, &ctx.dirs);
    let hook_settings = crate::config_cmd::settings_for(&p.rc);
    let hooks = hooks_phase(&p, &ctx.dirs, &hook_settings);
    let scope = args.scope();
    let unreviewed = BTreeSet::new();
    let offers = offers_for(&p, &p.pctx, &BTreeSet::new());
    let no_upgrade = BTreeMap::new();
    let locks = dots_engine::LockInputs {
        lock: &p.lock,
        machine_key: &p.machine_key,
        offers: &offers,
        upgrade: &no_upgrade,
    };
    let inp = Inputs {
        repo: &p.rc.repo,
        resolution: &p.resolution,
        registry: &p.registry,
        installed: &p.installed,
        files: &files,
        settings: &settings,
        services: &services,
        hooks: &hooks,
        ctx: &p.pctx,
        dirs: &ctx.dirs,
        scope: &scope,
        unreviewed: &unreviewed,
        locks: Some(&locks),
    };
    match plan(&inp, &run_id) {
        Err(errors) => failure("plan", ExitCode::Error, errors, warnings),
        Ok(pl) => {
            let inactive = inactive_targets(&p.rc.repo, &p.resolution, &scope.targets);
            let mut r = if pl.is_empty() && !pl.has_lock_changes() && !inactive.is_empty() {
                // Not "the machine matches the repo": the package is not in play at all.
                let said = inactive
                    .iter()
                    .map(|d| d.message.clone())
                    .collect::<Vec<_>>();
                Report::ok("plan", plan_json(&pl))
                    .with_headline(dots_core::Tone::Warn, said.join("; "))
            } else {
                crate::views::plan_report(Report::ok("plan", plan_json(&pl)), &pl, &backup_dir(ctx))
            };
            crate::upstream::annotate(&mut r, &p.rc.repo, &p.resolution);
            crate::patches::annotate(&mut r, ctx, &p.rc, &p.resolution);
            r.warnings = warnings;
            r.warnings.extend(inactive);
            // Version lookups that timed out while planning (`latest`, asked lazily).
            r.warnings.extend(providers::take_query_warnings());
            // A check that hung is an error for its package; the plan above is still the
            // answer for every other one.
            if !p.problems.errors.is_empty() {
                r.errors.extend(p.problems.errors.iter().cloned());
                r.exit = ExitCode::Error;
            }
            let manual = crate::todo::pending_for(&p.rc, &p.resolution, &p.installed, &ctx.dirs);
            crate::todo::plan_heads_up(&mut r, &manual.iter().collect::<Vec<_>>());
            if check && !pl.is_empty() {
                r.exit = ExitCode::PlanNonEmpty;
            }
            r
        }
    }
}

// ------------------------------------------------------------------------------ apply

pub struct ApplyArgs {
    pub common: Args,
    pub yes: bool,
    pub dry_run: bool,
    pub allow_downgrade: bool,
    pub root: Option<PathBuf>,
    /// What to do with the steps that need sudo.
    pub sudo: dots_engine::SudoPolicy,
}

/// Asks on the terminal. Never constructed as interactive under `--no-input`, `--json` or a
/// non-TTY stdin/stderr.
struct Tty {
    interactive: bool,
}

impl Prompter for Tty {
    fn can_prompt(&self) -> bool {
        self.interactive
    }

    fn confirm(&self, text: &str) -> bool {
        // The plan is ready: the "working it out" line must not sit under the question.
        dots_ui::phase::finish();
        let mut err = std::io::stderr();
        let _ = writeln!(err, "{text}");
        let _ = write!(err, "Proceed? [y/N] ");
        let _ = err.flush();
        let mut line = String::new();
        std::io::stdin().lock().read_line(&mut line).is_ok()
            && matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes")
    }
}

/// Set by `apply`; the process-wide SIGINT handler (see `main`) sets it instead of exiting.
pub static STOP: std::sync::OnceLock<Arc<AtomicBool>> = std::sync::OnceLock::new();

/// Called by the SIGINT handler: the first Ctrl-C during `apply` asks it to stop after the
/// current action; any other Ctrl-C (or a second one) ends the process with 130.
pub fn on_interrupt() {
    if let Some(f) = STOP.get()
        && !f.swap(true, Ordering::SeqCst)
    {
        return;
    }
    // `ctrlc` runs this on its own thread, so the stream's mutex can be taken here.
    if let Some(stream) = crate::events::global() {
        stream.interrupted();
    }
    // No unwinding on exit: leave no half-drawn live region or spinner line behind.
    dots_ui::clear_on_exit();
    std::process::exit(ExitCode::Interrupted.code());
}

pub(crate) fn stop_flag() -> Arc<AtomicBool> {
    STOP.get_or_init(|| Arc::new(AtomicBool::new(false)))
        .clone()
}

/// The sudo mode `--with-sudo` / `--sudo-only` select (they conflict); neither skips sudo steps.
/// Shared by `apply` and `upgrade`.
pub fn sudo_policy(with_sudo: bool, sudo_only: bool) -> dots_engine::SudoPolicy {
    if sudo_only {
        dots_engine::SudoPolicy::Only
    } else if with_sudo {
        dots_engine::SudoPolicy::With
    } else {
        dots_engine::SudoPolicy::Skip
    }
}

pub fn apply_cmd(ctx: &Context, a: &ApplyArgs) -> Report {
    apply_inner(ctx, a, "apply", None).0
}

/// Packages `dots upgrade` moves, computed from the prepared run (or the report to return
/// instead: an error, or "nothing to upgrade").
pub(crate) type UpgradeSet = BTreeMap<String, dots_engine::UpgradeTarget>;
pub(crate) type Planner<'a> = &'a dyn Fn(&Prepared) -> Result<UpgradeSet, Box<Report>>;

/// `apply`, or (with a `planner`) `upgrade`: the same engine run, with some packages moved to
/// explicit targets. Returns the report and the lock rows that were written.
pub(crate) fn apply_inner(
    ctx: &Context,
    a: &ApplyArgs,
    command: &str,
    planner: Option<Planner<'_>>,
) -> (Report, Vec<crate::lock_cmd::Written>) {
    apply_inner_with(ctx, a, command, planner, None)
}

/// As [`apply_inner`], for a caller that already holds the run lock (`dots use` swaps the
/// active root and reconciles under one lock).
pub(crate) fn apply_inner_with(
    ctx: &Context,
    a: &ApplyArgs,
    command: &str,
    planner: Option<Planner<'_>>,
    held: Option<&RunLock>,
) -> (Report, Vec<crate::lock_cmd::Written>) {
    let none = |r: Report| (r, Vec::new());
    let run_id = new_run_id();
    if let Some(stream) = crate::events::global().filter(|_| ctx.opts.events) {
        // Nothing is journaled by a dry run.
        stream.started(command, (!a.dry_run).then_some(run_id.as_str()));
    }
    let _ = ctx.dirs.ensure_all();
    // Only a real run takes the lock; `--dry-run` is `plan`.
    let acquired = if a.dry_run || held.is_some() {
        None
    } else {
        match RunLock::acquire(&ctx.dirs.run_lock()) {
            Ok(l) => Some(l),
            Err(d) => {
                let exit = if d.code == "lock-busy" {
                    ExitCode::LockBusy
                } else {
                    ExitCode::Error
                };
                return none(failure(command, exit, vec![d], vec![]));
            }
        }
    };
    let lock: Option<&RunLock> = if a.dry_run {
        None
    } else {
        held.or(acquired.as_ref())
    };

    let _working = working(ctx, "Reading your repo");
    let p = match prepare(ctx, a.root.as_deref(), &run_id) {
        Ok(p) => p,
        Err((e, w)) => return none(failure(command, ExitCode::Error, e, w)),
    };
    // The active worktree was deleted: links made now would dangle too.
    if !a.dry_run
        && let Some(gone) = &p.rc.m.ident.missing
    {
        let state = dots_engine::State::load(&ctx.dirs.state_json()).0;
        let d = crate::roots::missing_warning(&state, gone);
        return none(failure(command, ExitCode::Error, vec![d], vec![]));
    }
    dots_ui::phase::note("Working out what to change");
    let (errors, mut warnings) = split(&p.rc, &p.resolution);
    if !errors.is_empty() {
        return none(failure(command, ExitCode::Error, errors, warnings));
    }
    // Changed upstream content or a failed author pin: nothing is installed on top of it.
    let active: BTreeSet<String> = p.resolution.active().map(|r| r.name.clone()).collect();
    let refused = crate::integrity::refusals(&ctx.dirs, &p.rc.repo, &p.lock, &active);
    if !refused.is_empty() {
        return none(failure(command, ExitCode::Error, refused, warnings));
    }
    // A package whose check hung has unknown state: acting on a guess (an install over what
    // may be there) is worse than stopping, so nothing is applied until it answers.
    if !p.problems.errors.is_empty() {
        warnings.extend(p.problems.warnings.iter().cloned());
        return none(failure(
            command,
            ExitCode::Error,
            p.problems.errors.clone(),
            warnings,
        ));
    }
    warnings.extend(p.problems.warnings.iter().cloned());
    let files = files_phase(&p, &ctx.dirs);
    let upgrade = match planner {
        Some(f) => match f(&p) {
            Ok(set) => set,
            Err(report) => return none(*report),
        },
        None => BTreeMap::new(),
    };
    let scope = if planner.is_some() {
        Scope {
            targets: upgrade.keys().cloned().collect(),
            files_only: false,
            packages_only: true,
        }
    } else {
        a.common.scope()
    };
    let unreviewed = BTreeSet::new();
    let pctx = providers::with_env_path(
        providers::exec_ctx(&ctx.dirs, ctx.opts.offline, a.dry_run, &run_id),
        &p.rc,
        &ctx.dirs,
    );
    let settings = settings_phase(&p, &pctx);
    let services = services_phase(&p, &pctx, &ctx.dirs);
    let hook_settings = crate::config_cmd::settings_for(&p.rc);
    let hooks = hooks_phase(&p, &ctx.dirs, &hook_settings);
    let offers = offers_for(&p, &pctx, &upgrade.keys().cloned().collect());
    let locks = dots_engine::LockInputs {
        lock: &p.lock,
        machine_key: &p.machine_key,
        offers: &offers,
        upgrade: &upgrade,
    };
    let inp = Inputs {
        repo: &p.rc.repo,
        resolution: &p.resolution,
        registry: &p.registry,
        installed: &p.installed,
        files: &files,
        settings: &settings,
        services: &services,
        hooks: &hooks,
        ctx: &pctx,
        dirs: &ctx.dirs,
        scope: &scope,
        unreviewed: &unreviewed,
        locks: Some(&locks),
    };
    let interactive = !ctx.opts.no_input
        && !ctx.opts.json
        && std::io::stdin().is_terminal()
        && std::io::stderr().is_terminal();
    let cfg = ApplyConfig {
        run_id: run_id.clone(),
        yes: a.yes,
        allow_downgrade: a.allow_downgrade,
        // Running as root: sudo steps are ordinary, nothing is primed or skipped.
        sudo: p.rc.m.facts.user != "root" && !crate::settings_phase::running_as_root(),
        sudo_policy: a.sudo,
        sudo_program: sudo_program(),
        sudo_interactive: interactive,
        askpass: Arc::new(crate::askpass::probe),
        journal: journal_meta(&p.rc),
        stop: if a.dry_run {
            Arc::new(AtomicBool::new(false))
        } else {
            stop_flag()
        },
    };
    let mode = match lock {
        Some(l) => Mode::Live(l),
        None => Mode::DryRun,
    };
    let ui = dots_ui::Ui::from_process(&ctx.opts, &dots_core::ProcessEnv);
    // Progress streams on stderr, also when it is a pipe (and under `--json`, whose stdout
    // stays one document); `--quiet` only drops the stderr lines. The live log is always kept.
    // With `--events` the stderr drawing is off (`--events` sets `quiet`), the log stays.
    let progress = (!a.dry_run).then(|| {
        crate::stream::LiveProgress::new(&ui, !ctx.opts.quiet, pctx.log_dir.join("run.log"))
    });
    let events = crate::events::global()
        .filter(|_| ctx.opts.events)
        .map(|s| crate::events::Events(s.clone()));
    let mut env = dots_env::EnvCtx::new(&ctx.dirs.home);
    env.vars = dots_files::resolve_path_vars(&p.rc.repo.manifest.paths, p.rc.chain.levels());
    let fanout;
    let observer: &dyn Observer = match (&progress, &events) {
        (Some(p), Some(e)) => {
            fanout = crate::events::Fanout(vec![p, e]);
            &fanout
        }
        (None, Some(e)) => e,
        (Some(p), None) => p,
        (None, None) => &dots_engine::NoObserver,
    };
    let report = apply_observed(&inp, &cfg, &Tty { interactive }, mode, observer, Some(env));
    drop(progress);
    // Steps left alone for want of sudo: reported before the final `result`.
    if let (Some(e), Some(v)) = (
        &events,
        crate::events::sudo_skipped(&report.sudo_skipped, command),
    ) {
        e.0.emit("sudo", v);
    }
    // What the run installed or moved must show in the next `status`, whatever the cache TTL.
    if !a.dry_run {
        // Service states and availability probes may have changed too.
        crate::inspect::invalidate_probe_cache(&ctx.dirs);
        let ran: BTreeSet<String> = report
            .steps
            .iter()
            .filter(|s| {
                matches!(
                    s.status,
                    dots_engine::StepStatus::Ok | dots_engine::StepStatus::Failed
                )
            })
            .map(|s| s.provider.clone())
            .chain(
                report
                    .removals
                    .iter()
                    .filter(|x| x.removed)
                    .map(|x| x.provider.clone()),
            )
            .collect();
        if !ran.is_empty() {
            crate::inspect::refresh_installed_cache(&ctx.dirs, &p.registry, &pctx, &ran);
        }
    }
    warnings.extend(providers::take_query_warnings());
    let mut hashes = crate::lock_cmd::first_use_hashes(&p.scripts, &p.rc.repo, &p.lock, &report);
    // A `--files-only` run leaves the lock alone: it did not apply the packages.
    if !a.dry_run && !a.common.files_only && report.status == Status::Done {
        hashes.extend(crate::integrity::source_rows(
            &p.rc.m.root,
            &p.rc.repo,
            &p.lock,
        ));
    }
    let written = match crate::lock_cmd::write_updates(
        &p.rc.m.root,
        &report.lock_updates,
        &report.lock_drops,
        &hashes,
    ) {
        Ok(w) => w,
        Err(d) => {
            warnings.push(d);
            Vec::new()
        }
    };
    // A real `apply` ends with the manual actions still open (their checks run first).
    let live = !a.dry_run
        && command == "apply"
        && matches!(
            report.status,
            Status::Done | Status::Failed | Status::Interrupted
        );
    let mut out = to_report(command, report, warnings, &backup_dir(ctx));
    crate::upstream::annotate(&mut out, &p.rc.repo, &p.resolution);
    crate::patches::annotate(&mut out, ctx, &p.rc, &p.resolution);
    if live {
        crate::todo::after_apply(ctx, &p.rc, &p.resolution, &p.installed, &pctx, &mut out);
        crate::todo::pending_restart_note(&p.registry, &p.rc, &p.resolution, &pctx, &mut out);
    }
    (out, written)
}

fn backup_dir(ctx: &Context) -> String {
    format!("{}/backup/<run-id>/", ctx.dirs.state.display())
}

fn to_report(
    command: &str,
    r: ApplyReport,
    mut warnings: Vec<Diagnostic>,
    backup_dir: &str,
) -> Report {
    let exit = match r.status {
        Status::Done | Status::DryRun => ExitCode::Success,
        Status::Interrupted => ExitCode::Interrupted,
        Status::Failed | Status::ConfirmationRequired | Status::Declined | Status::PlanFailed => {
            ExitCode::Error
        }
    };
    warnings.extend(r.warnings.iter().cloned());
    // A non-interactive run that could not get root skipped its sudo steps: say why.
    let sudo_code = match r.sudo_auth.as_ref().and_then(|o| o.reason) {
        Some("no-prompt-available") => Some("sudo-unavailable"),
        Some("declined") => Some("sudo-declined"),
        _ => None,
    };
    if let Some(code) = sudo_code {
        warnings.push(Diagnostic::from_code(code, &[("command", command)]));
    }
    let mut report =
        crate::views::apply_report(Report::ok(command, r.to_json()), &r, backup_dir, command);
    report.exit = exit;
    report.errors = r.errors.clone();
    report.warnings = warnings;
    report
}

/// The sudo binary dots runs. Only debug builds (tests, development) let `DOTS_TEST_SUDO`
/// replace it, so the integration tests never touch the real sudo. Release builds have no
/// override on purpose: an environment variable that swaps the program run with the user's
/// password would let anything that controls the environment capture it.
fn sudo_program() -> std::path::PathBuf {
    #[cfg(debug_assertions)]
    if let Some(p) = std::env::var_os("DOTS_TEST_SUDO").filter(|p| !p.is_empty()) {
        return p.into();
    }
    std::path::PathBuf::from("/usr/bin/sudo")
}
