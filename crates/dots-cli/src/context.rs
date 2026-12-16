//! The shared command context loader: where the repo is, the machine config, facts with
//! `[facts]` overrides applied, and the platform chain (with `[platforms]` parents and
//! `platform_extra`). Every read-only command starts here.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use dots_core::Diagnostic;
use dots_facts::{Chain, FactOverrides, Facts, RealSources, detect};
use dots_model::{LoadErrors, MachineConfig, OverrideLocation, Repo, RepoManifest};
use serde_json::Value;

use crate::app::Context;

/// The machine side: config and facts. Needs no repo (beyond profiles under `machines/`).
pub struct MachineCtx {
    /// The repo root in use (`--root`, else machine.toml `root`, else `~/dotfiles`).
    pub root: PathBuf,
    pub machine: MachineConfig,
    pub facts: Facts,
    pub warnings: Vec<Diagnostic>,
    /// Which root this is: `main`, or a worktree dots switched to (see `roots`).
    pub ident: crate::roots::RootIdent,
}

/// Machine plus repo plus the platform chain.
pub struct RepoCtx {
    pub m: MachineCtx,
    pub repo: Repo,
    pub chain: Chain,
    /// The lock this repo was resolved with (a candidate's, for [`load_repo_with`]): the pins
    /// of the followed sources and the skills the user accepted.
    pub lock: dots_lock::Lock,
}

fn expand_home(path: &str, home: &Path) -> PathBuf {
    match path {
        "~" => home.to_path_buf(),
        p => match p.strip_prefix("~/") {
            Some(rest) => home.join(rest),
            None => PathBuf::from(p),
        },
    }
}

fn load_machine_config(
    root: &Path,
    local: &Path,
    hostname: &str,
    warnings: &mut Vec<Diagnostic>,
) -> Result<MachineConfig, Vec<Diagnostic>> {
    match MachineConfig::load(root, local, hostname) {
        Ok(l) => {
            warnings.extend(l.warnings);
            Ok(l.value)
        }
        Err(LoadErrors { errors, .. }) => Err(errors),
    }
}

fn overrides(machine: &MachineConfig) -> FactOverrides {
    let flag = |k: &str| machine.facts.get(k).and_then(Value::as_bool);
    FactOverrides {
        sudo: flag("sudo"),
        gui: flag("gui"),
        wsl: flag("wsl"),
    }
}

/// `[facts]` keys that do nothing: the spec lets machine.toml override `sudo`, `gui` and `wsl`
/// (booleans) only. Anything else used to be accepted and silently ignored.
fn ignored_fact_overrides(machine: &MachineConfig) -> Vec<Diagnostic> {
    machine
        .facts
        .iter()
        .filter_map(|(k, v)| {
            let detail = match k.as_str() {
                "sudo" | "gui" | "wsl" if v.is_boolean() => return None,
                "sudo" | "gui" | "wsl" => "it must be true or false",
                "os" | "distro" | "arch" => "it is always detected on this machine",
                _ => "it is not a fact that can be overridden",
            };
            Some(Diagnostic::from_code(
                "facts-override-ignored",
                &[("key", k), ("detail", detail)],
            ))
        })
        .collect()
}

/// The main root: machine.toml `root`, else `~/dotfiles`. `dots use` switches away from it and
/// back to it; it does not depend on which root is active.
pub fn main_root(ctx: &Context) -> PathBuf {
    let local = ctx.dirs.machine_toml(ctx.opts.machine_config.as_deref());
    MachineConfig::local_root(&local)
        .map(|r| expand_home(&r, &ctx.dirs.home))
        .unwrap_or_else(|| ctx.dirs.home.join("dotfiles"))
}

/// The root to use, and the active root that is gone (when `dots use` points at one): the flag,
/// then `DOTS_ROOT`, then the active root, then `main`.
fn pick_root(
    ctx: &Context,
    root_override: Option<&Path>,
    state: &dots_engine::State,
    main: &Path,
) -> (PathBuf, Option<PathBuf>) {
    if let Some(r) = root_override {
        return (r.to_path_buf(), None);
    }
    if let Some(r) = std::env::var("DOTS_ROOT").ok().filter(|v| !v.is_empty()) {
        return (expand_home(&r, &ctx.dirs.home), None);
    }
    // The active root (`dots use`), when dots put it there.
    match crate::roots::selected(&ctx.dirs, state, main) {
        crate::roots::Selected::Use(p) => (p, None),
        crate::roots::Selected::Missing(p) => (main.to_path_buf(), Some(p)),
        crate::roots::Selected::Main => (main.to_path_buf(), None),
    }
}

/// The root [`load_machine`] would use, found without loading anything (for commands that must
/// work on a repo that does not load).
pub fn find_root(ctx: &Context) -> PathBuf {
    let state = dots_engine::State::load(&ctx.dirs.state_json()).0;
    pick_root(ctx, None, &state, &main_root(ctx)).0
}

/// Load the machine config and detect facts.
///
/// The root is resolved first (flag, then `DOTS_ROOT`, then the local machine.toml `root`, then
/// `~/dotfiles`), and the profile (`machines/<host>.toml`) is read against it. Facts are
/// detected once for the hostname and again only when `[facts]` overrides something.
pub fn load_machine(
    ctx: &Context,
    root_override: Option<&Path>,
) -> Result<MachineCtx, Vec<Diagnostic>> {
    let local = ctx.dirs.machine_toml(ctx.opts.machine_config.as_deref());
    let mut facts = detect(&RealSources, &FactOverrides::default());
    let mut warnings = Vec::new();

    let main = main_root(ctx);
    let state = dots_engine::State::load(&ctx.dirs.state_json()).0;
    let (root, missing) = pick_root(ctx, root_override, &state, &main);
    let mut ident = crate::roots::identify(&state, &main, &root);
    if let Some(gone) = missing {
        warnings.push(crate::roots::missing_warning(&state, &gone));
        ident.missing = Some(gone);
    }
    let machine = load_machine_config(&root, &local, &facts.hostname, &mut warnings)?;
    warnings.extend(ignored_fact_overrides(&machine));
    let ov = overrides(&machine);
    if ov != FactOverrides::default() {
        facts = detect(&RealSources, &ov);
    }
    Ok(MachineCtx {
        root,
        machine,
        facts,
        warnings,
        ident,
    })
}

/// `[platforms.<key>] parent` declarations.
pub fn platform_parents(repo: &Repo) -> BTreeMap<String, String> {
    manifest_parents(&repo.manifest)
}

fn manifest_parents(manifest: &RepoManifest) -> BTreeMap<String, String> {
    manifest
        .platforms
        .iter()
        .filter_map(|(k, d)| Some((k.clone(), d.parent.clone()?)))
        .collect()
}

/// Where overrides are read from, lowest precedence first: `<root>/overrides`,
/// `<root>/machines/<profile>/overrides` (when a profile applies) and the machine-local
/// `<config>/overrides`, which is shown as `~/.config/dots/overrides`.
pub fn override_locations(m: &MachineCtx, ctx: &Context) -> Vec<OverrideLocation> {
    let dir = ctx.dirs.config.join("overrides");
    let display = match dir.strip_prefix(&ctx.dirs.home) {
        Ok(rest) => format!("~/{}", dots_core::paths::slashed(rest)),
        Err(_) => dir.display().to_string(),
    };
    OverrideLocation::standard(&m.root, m.machine.profile.as_deref(), dir, display)
}

pub fn build_chain(m: &MachineCtx, repo: Option<&Repo>) -> Chain {
    let parents = repo.map(platform_parents).unwrap_or_default();
    Chain::build(&m.facts, &parents, &m.machine.platform_extra)
}

/// Load machine, repo and chain. Every problem (machine file or repo) is returned together
/// with the warnings gathered so far.
pub fn load_repo(
    ctx: &Context,
    root_override: Option<&Path>,
) -> Result<RepoCtx, (Vec<Diagnostic>, Vec<Diagnostic>)> {
    load_repo_with(ctx, root_override, &Candidate::default())
}

/// What `dots add` would change, loaded without writing it: the repo as it would be after the
/// add, for the real-machine preview.
#[derive(Default)]
pub struct Candidate {
    /// The `[[upstream]]` entries after the add.
    pub upstream: Option<Vec<dots_model::Upstream>>,
    /// The lock after the add.
    pub lock: Option<dots_lock::Lock>,
    /// Items a copy would add, as if they were already local.
    pub packages: BTreeMap<String, dots_model::Package>,
    pub bundles: BTreeMap<String, dots_model::Bundle>,
    /// Bundles this machine would select (an own bundle being enabled, or a copied one).
    pub select: Vec<String>,
    /// Own items the change would delete (`dots uneject` drops the copy that the followed item
    /// takes the place of): `(is_bundle, key)`.
    pub without: Vec<(bool, String)>,
}

/// [`load_repo`] for the repo as `candidate` would leave it.
pub fn load_repo_with(
    ctx: &Context,
    root_override: Option<&Path>,
    candidate: &Candidate,
) -> Result<RepoCtx, (Vec<Diagnostic>, Vec<Diagnostic>)> {
    let mut m = load_machine(ctx, root_override).map_err(|e| (e, vec![]))?;
    if !m.root.join("dots.toml").is_file() {
        let root = m.root.display().to_string();
        let d = Diagnostic::from_code("not-initialized", &[("root", &root)]);
        return Err((vec![d], m.warnings));
    }
    // A lock with merge-conflict markers (or no valid TOML) stops everything but `lock --fix`.
    let lock = match &candidate.lock {
        Some(l) => l.clone(),
        None => match dots_lock::Lock::load(&m.root.join(dots_lock::FILE)) {
            Ok(l) => l,
            Err(d) => return Err((vec![d], m.warnings)),
        },
    };
    match Repo::load(&m.root) {
        Ok(mut l) => {
            if let Some(u) = &candidate.upstream {
                l.value.manifest.upstream = u.clone();
            }
            for (bundle, key) in &candidate.without {
                if *bundle {
                    l.value.bundles.remove(key);
                } else {
                    l.value.packages.remove(key);
                }
            }
            l.value.packages.extend(candidate.packages.clone());
            l.value.bundles.extend(candidate.bundles.clone());
            for name in &candidate.select {
                if !m.machine.bundles.contains(name) {
                    m.machine.bundles.push(name.clone());
                }
            }
            m.warnings.extend(l.warnings);
            // `requires_dots`: a repo for a newer dots stops every command but `doctor`, which
            // reports it as a warning.
            if let Some(d) = l.value.check_dots_version(env!("CARGO_PKG_VERSION")) {
                if !ctx.any_dots_version {
                    return Err((vec![d], m.warnings));
                }
                m.warnings.push(d);
            }
            // `skills = "ask" | "deny"` on an `[[upstream]]`: anything else stops the load.
            {
                let cwd = std::env::current_dir().unwrap_or_else(|_| ctx.dirs.home.clone());
                let base = dots_source::Base {
                    home: &ctx.dirs.home,
                    cwd: &cwd,
                };
                let bad: Vec<Diagnostic> = l
                    .value
                    .manifest
                    .upstream
                    .iter()
                    .filter_map(|u| {
                        dots_review::Skills::parse(
                            u.skills.as_deref(),
                            &crate::upstream::alias_of(u, &base),
                        )
                        .err()
                    })
                    .collect();
                if !bad.is_empty() {
                    return Err((bad, m.warnings));
                }
            }
            let unknown = crate::providers::declared_table_errors(&l.value);
            if !unknown.is_empty() {
                return Err((unknown, m.warnings));
            }
            // Followed upstreams join the repo before overrides, so a local override layers on
            // top of what the upstream defines.
            let definition = if l.value.manifest.upstream.is_empty() {
                l.value
            } else {
                let resolved =
                    crate::upstream::resolve(ctx, &l.value.manifest.upstream, &lock, &m.facts);
                let layers = match resolved {
                    Ok(r) => {
                        m.warnings.extend(r.warnings);
                        r.layers
                    }
                    Err((errors, warnings)) => {
                        m.warnings.extend(warnings);
                        return Err((errors, m.warnings));
                    }
                };
                let composed = match l.value.follow(layers) {
                    Ok(r) => r,
                    Err(errors) => return Err((errors, m.warnings)),
                };
                // Followed bundles are selected: that is what puts them in the resolved set.
                for name in &composed.follows.selected {
                    if !m.machine.bundles.contains(name) {
                        m.machine.bundles.push(name.clone());
                    }
                }
                // `exclude` of an `[[upstream]]`: packages kept off like the machine's `exclude`.
                for up in &composed.follows.upstreams {
                    for key in &up.exclude {
                        if !m.machine.exclude.contains(key) {
                            m.machine.exclude.push(key.clone());
                        }
                    }
                }
                composed
            };
            // Platform tables and overrides, merged into the repo everything else reads.
            let (facts, extra) = (&m.facts, &m.machine.platform_extra);
            let chain_of =
                |man: &RepoManifest| Chain::build(facts, &manifest_parents(man), extra).ordered();
            let locations = override_locations(&m, ctx);
            let repo = match definition.effective(&chain_of, &locations) {
                Ok(e) => {
                    m.warnings.extend(e.warnings);
                    let mut repo = e.value;
                    // `scripts = "deny"` on an upstream keeps its script packages off.
                    if !repo.follows.is_empty() {
                        let blocked = crate::review_glue::blocked_packages(
                            ctx,
                            &repo,
                            &m.facts,
                            &mut m.warnings,
                        );
                        for (key, why) in blocked {
                            if let Some(p) = repo.packages.get_mut(&key) {
                                p.blocked = Some(why);
                            }
                        }
                    }
                    repo
                }
                Err(LoadErrors { errors, warnings }) => {
                    let mut w = m.warnings;
                    w.extend(warnings);
                    return Err((errors, w));
                }
            };
            let chain = build_chain(&m, Some(&repo));
            Ok(RepoCtx {
                m,
                repo,
                chain,
                lock,
            })
        }
        Err(LoadErrors { errors, warnings }) => {
            let mut w = m.warnings;
            w.extend(warnings);
            // A repo for a newer dots fails on what this dots does not understand: say that.
            if let Some(d) =
                dots_model::check_dots_version_early(&m.root, env!("CARGO_PKG_VERSION"))
            {
                if !ctx.any_dots_version {
                    return Err((vec![d], w));
                }
                w.push(d);
            }
            Err((errors, w))
        }
    }
}
