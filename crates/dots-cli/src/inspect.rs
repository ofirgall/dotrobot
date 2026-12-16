//! What every read-only inspection command (`status`, `outdated`, `bins`, `which`, `doctor`)
//! starts from: the loaded repo, the provider registry, the batched `installed()` answers
//! (queried in parallel) and the resolution. Also the latest-version cache and the small
//! helpers they share.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use dots_core::{Diagnostic, Dirs, ExitCode, Report};
use dots_engine::parse_wanted;
use dots_env::{Contribution, EnvCtx, EnvOverlay};
use dots_providers::{Ctx, Installed, Registry, Spec};
use dots_resolve::{InstalledMap, ProviderChoice, Resolution, spec_for_in};
use serde_json::{Value, json};

use crate::app::Context;
use crate::context::{RepoCtx, load_repo};
use crate::providers;

/// Upper bound on concurrent provider and subprocess calls.
const WORKERS: usize = 16;

/// How long cached answers live, read from `ui.toml` `[cache]`. A `ui.toml` that does not
/// parse gives the defaults, and an invalid value its own default (`emit` reports the errors).
pub fn cache_ttls(dirs: &Dirs) -> dots_ui::CacheTtls {
    dots_ui::load_config(dirs).0.cache
}

/// Run `f` over `items` on a small thread pool; results come back in input order.
pub fn par_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let out: Mutex<Vec<(usize, R)>> = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..WORKERS.min(items.len()) {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some(item) = items.get(i) else { break };
                    let r = f(item);
                    out.lock().unwrap().push((i, r));
                }
            });
        }
    });
    let mut v = out.into_inner().unwrap();
    v.sort_by_key(|(i, _)| *i);
    v.into_iter().map(|(_, r)| r).collect()
}

/// Branch, commit and cleanliness of the repo root (all `None` outside a git checkout).
#[derive(Debug, Clone, Default)]
pub struct GitInfo {
    pub branch: Option<String>,
    pub commit: Option<String>,
    pub dirty: bool,
}

fn git_out(root: &Path, args: &[&str]) -> Option<String> {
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

pub fn git_info(root: &Path) -> GitInfo {
    let Some(commit) = git_out(root, &["rev-parse", "--short=7", "HEAD"]) else {
        return GitInfo::default();
    };
    GitInfo {
        branch: git_out(root, &["symbolic-ref", "--short", "-q", "HEAD"]),
        commit: Some(commit),
        dirty: git_out(root, &["status", "--porcelain"]).is_some_and(|s| !s.is_empty()),
    }
}

/// Everything loaded for one inspection run.
pub struct Loaded {
    pub rc: RepoCtx,
    pub registry: Registry,
    pub pctx: Ctx,
    pub installed: InstalledMap,
    /// Provider instances whose `installed()` call failed, with the reason. A shared provider
    /// is keyed by its id, a per-package instance (`script`, `git`) by `id/package`; read it
    /// with [`Loaded::failure`].
    pub failed: BTreeMap<String, String>,
    pub resolution: Resolution,
    pub warnings: Vec<Diagnostic>,
    pub git: GitInfo,
    /// Oldest fetch time (seconds since the epoch) of the `installed()` answers used; `None`
    /// when no provider answered.
    pub installed_checked: Option<u64>,
}

/// Key of `Loaded::failed`: the provider id, plus the package for a per-package instance.
fn failure_key(id: &str, pkg: Option<&str>) -> String {
    match pkg {
        Some(p) => format!("{id}/{p}"),
        None => id.to_string(),
    }
}

/// Where `installed()` answers may come from instead of the providers.
pub struct InstalledCachePolicy {
    pub cache: InstalledCache,
    pub ttl_secs: u64,
    /// Ignore the TTL and ask every provider again.
    pub force: bool,
    /// Where the answers of the other read-only questions live (see
    /// [`dots_providers::CachingRunner`]); same TTL and `force`.
    pub probes: PathBuf,
}

impl InstalledCachePolicy {
    /// The policy for `ctx`: the `ui.toml` TTL, or every provider asked again when `force`.
    pub fn new(ctx: &Context, force: bool) -> Self {
        InstalledCachePolicy {
            cache: InstalledCache::new(&ctx.dirs),
            ttl_secs: cache_ttls(&ctx.dirs).installed.as_secs(),
            force,
            probes: ctx.dirs.probe_cache(),
        }
    }

    /// `pctx` with its runner answering the cacheable read-only commands (availability
    /// probes, `brew services list`, ...) from the probe cache.
    pub fn wrap(&self, mut pctx: Ctx) -> Ctx {
        pctx.runner = std::sync::Arc::new(dots_providers::CachingRunner::new(
            pctx.runner.clone(),
            self.probes.clone(),
            std::time::Duration::from_secs(self.ttl_secs),
            self.force,
        ));
        pctx
    }
}

/// One `installed()` call per provider instance, run on a thread pool, or the fresh answer of
/// `policy`'s cache (which then stores the ones it had to ask for). A failing provider
/// contributes nothing and is reported in the second value. `only` limits the run to those
/// provider ids. The third value is the oldest fetch time among the answers used (`None` when
/// there are none).
pub fn installed_cached(
    registry: &Registry,
    ctx: &Ctx,
    policy: Option<&InstalledCachePolicy>,
    only: Option<&BTreeSet<String>>,
) -> (InstalledMap, BTreeMap<String, String>, Option<u64>) {
    let now = now_secs();
    let mut cached: BTreeMap<&str, InstalledFile> = BTreeMap::new();
    if let Some(pol) = policy.filter(|p| !p.force) {
        for id in registry.ids() {
            if let Some(f) = pol.cache.load(id) {
                cached.insert(id, f);
            }
        }
    }
    let reuse = |id: &str, pkg: Option<&str>| -> Option<&InstalledEntry> {
        let pol = policy?;
        let e = cached.get(id)?.instances.get(&instance_key(pkg))?;
        (now.saturating_sub(e.fetched) < pol.ttl_secs).then_some(e)
    };
    let jobs: Vec<(&str, Option<&str>, &dyn dots_providers::Provider)> = registry
        .ids()
        .filter(|id| only.is_none_or(|o| o.contains(*id)))
        .flat_map(|id| registry.instances(id).map(move |(pkg, p)| (id, pkg, p)))
        .collect();
    // Each result: the answer, its fetch time, and whether the provider was asked just now.
    let results = par_map(&jobs, |(id, pkg, p)| match reuse(id, *pkg) {
        Some(e) => Ok((e.installed.clone(), e.fetched, false)),
        None => p.installed(ctx).map(|m| (m, now, true)),
    });
    let mut map = InstalledMap::new();
    let mut failed = BTreeMap::new();
    let mut oldest: Option<u64> = None;
    let mut files: BTreeMap<&str, InstalledFile> = BTreeMap::new();
    let mut asked: BTreeSet<&str> = BTreeSet::new();
    for ((id, pkg, _), r) in jobs.iter().zip(results) {
        match r {
            Ok((m, fetched, was_asked)) => {
                oldest = Some(oldest.map_or(fetched, |o| o.min(fetched)));
                if was_asked {
                    asked.insert(id);
                }
                files.entry(id).or_default().instances.insert(
                    instance_key(*pkg),
                    InstalledEntry {
                        fetched,
                        installed: m.clone(),
                    },
                );
                map.entry((*id).to_string()).or_default().extend(m);
            }
            Err(e) => {
                failed.entry(failure_key(id, *pkg)).or_insert(e.to_string());
            }
        }
    }
    if let Some(pol) = policy {
        for (id, mut f) in files {
            if asked.contains(id) {
                f.fetched = now;
                let _ = pol.cache.store(id, &f);
            }
        }
    }
    (map, failed, oldest)
}

/// Replace the installed cache of the providers `apply` or `upgrade` ran, so the next
/// `status` shows what they changed.
pub fn refresh_installed_cache(
    dirs: &Dirs,
    registry: &Registry,
    ctx: &Ctx,
    providers: &BTreeSet<String>,
) {
    let policy = InstalledCachePolicy {
        cache: InstalledCache::new(dirs),
        ttl_secs: 0,
        force: true,
        probes: dirs.probe_cache(),
    };
    installed_cached(registry, ctx, Some(&policy), Some(providers));
}

/// Forget the cached answers of the other read-only questions: what a run that may have
/// installed, removed or started anything calls once it is done.
pub fn invalidate_probe_cache(dirs: &Dirs) {
    dots_providers::CachingRunner::invalidate(&dirs.probe_cache());
}

/// Resolution diagnostics split like `plan` does: a package nothing can install is a warning
/// (its row says so), anything else is an error.
fn split(res: &Resolution, mut warnings: Vec<Diagnostic>) -> (Vec<Diagnostic>, Vec<Diagnostic>) {
    let mut errors = Vec::new();
    for d in &res.errors {
        if d.code == "no-provider-satisfies" {
            warnings.push(d.clone());
        } else {
            errors.push(d.clone());
        }
    }
    warnings.extend(res.warnings.iter().cloned());
    (errors, warnings)
}

pub fn failure(
    cmd: &str,
    errors: Vec<Diagnostic>,
    warnings: Vec<Diagnostic>,
    exit: ExitCode,
) -> Report {
    let mut r = Report::failure(cmd, exit, errors);
    r.warnings = warnings;
    r
}

/// Load the repo, query every provider, resolve.
pub fn load(ctx: &Context, cmd: &str) -> Result<Loaded, Box<Report>> {
    load_with(ctx, cmd, None)
}

/// [`load`] for the read-only reports: the installed-version cache and the probe cache answer
/// while fresh; `refresh` asks again.
pub fn load_cached(ctx: &Context, cmd: &str, refresh: bool) -> Result<Loaded, Box<Report>> {
    let policy = InstalledCachePolicy::new(ctx, refresh);
    load_with(ctx, cmd, Some(&policy))
}

/// As [`load`], answering `installed()` from the cache where it is fresh. Only read-only
/// reports use this: `plan` and `apply` always read the live state.
pub fn load_with(
    ctx: &Context,
    cmd: &str,
    policy: Option<&InstalledCachePolicy>,
) -> Result<Loaded, Box<Report>> {
    let rc =
        load_repo(ctx, None).map_err(|(e, w)| Box::new(failure(cmd, e, w, ExitCode::Error)))?;
    let pctx = providers::with_env_path(
        providers::exec_ctx(&ctx.dirs, ctx.opts.offline, false, cmd),
        &rc,
        &ctx.dirs,
    );
    let pctx = match policy {
        Some(p) => p.wrap(pctx),
        None => pctx,
    };
    let settings = crate::config_cmd::settings_for(&rc);
    let registry = providers::registry(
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
    assemble(rc, registry, pctx, policy)
        .map_err(|(e, w)| Box::new(failure(cmd, e, w, ExitCode::Error)))
}

/// Everything after loading: the provider queries (in parallel with the git lookup) and the
/// resolution. Resolution errors are returned with the warnings gathered so far.
pub fn assemble(
    rc: RepoCtx,
    registry: Registry,
    pctx: Ctx,
    policy: Option<&InstalledCachePolicy>,
) -> Result<Loaded, (Vec<Diagnostic>, Vec<Diagnostic>)> {
    let ((installed, failed, installed_checked), git) = std::thread::scope(|s| {
        let git = s.spawn(|| git_info(&rc.m.root));
        let inst = installed_cached(&registry, &pctx, policy, None);
        (inst, git.join().unwrap_or_default())
    });
    // Never touches the network: what providers offer is whatever `outdated` cached.
    let resolution = dots_resolve::resolve_full(
        &dots_resolve::Inputs {
            repo: &rc.repo,
            machine: &rc.m.machine,
            facts: &rc.m.facts,
            chain: &rc.chain,
            providers: &registry,
            installed: &installed,
        },
        &providers::CachedOffers::new(&pctx.cache_dir),
        &crate::config_cmd::settings_for(&rc),
    );
    let (errors, mut warnings) = split(&resolution, rc.m.warnings.clone());
    warnings.extend(providers::take_query_warnings());
    if !errors.is_empty() {
        return Err((errors, warnings));
    }
    Ok(Loaded {
        rc,
        registry,
        pctx,
        installed,
        failed,
        resolution,
        warnings,
        git,
        installed_checked,
    })
}

/// An active package with its chosen provider and what that provider says is installed.
pub struct ActivePkg<'a> {
    pub name: &'a str,
    pub choice: Option<&'a ProviderChoice>,
    pub installed: Option<&'a Installed>,
}

impl Loaded {
    /// Why the query of provider `id` failed for package `pkg`: its own instance, else the
    /// shared one. One package's failing script never marks another package's.
    pub fn failure(&self, id: &str, pkg: &str) -> Option<&String> {
        if self.registry.has_scoped(id, pkg) {
            self.failed.get(&failure_key(id, Some(pkg)))
        } else {
            self.failed.get(id)
        }
    }

    pub fn active(&self) -> impl Iterator<Item = ActivePkg<'_>> {
        self.resolution.active().map(|res| {
            let choice = res.chosen_provider();
            let installed = choice.and_then(|c| {
                self.installed
                    .get(&c.id)
                    .and_then(|m| m.get(&c.native_name))
            });
            ActivePkg {
                name: &res.name,
                choice,
                installed,
            }
        })
    }

    /// `[env]` contributions of every active package, dependencies first.
    pub fn contributions(&self) -> Vec<Contribution> {
        self.resolution
            .active()
            .filter_map(|p| {
                let e = &self.rc.repo.packages.get(&p.name)?.env;
                (!e.path.is_empty() || !e.vars.is_empty() || !e.source.is_empty())
                    .then(|| Contribution::new(p.name.clone(), e.clone()))
            })
            .collect()
    }

    /// The directories dots' generated env puts on PATH, highest precedence first.
    pub fn env_path_entries(&self, dirs: &Dirs) -> Vec<String> {
        let mut c = EnvCtx::new(&dirs.home);
        c.vars =
            dots_files::resolve_path_vars(&self.rc.repo.manifest.paths, self.rc.chain.levels());
        EnvOverlay::from_contributions(c, &self.contributions()).path_entries()
    }

    /// The PATH the user's shell has: the generated env's entries (a sourced env file puts them
    /// first) followed by the live `PATH`.
    pub fn path_dirs(&self, dirs: &Dirs) -> Vec<PathBuf> {
        let live = self.pctx.env.get("PATH").cloned().unwrap_or_default();
        let mut out: Vec<PathBuf> = Vec::new();
        let env = self.env_path_entries(dirs);
        let live: Vec<PathBuf> = std::env::split_paths(&live)
            .filter(|d| !d.as_os_str().is_empty())
            .collect();
        for p in env.iter().map(PathBuf::from).chain(live) {
            if !out.contains(&p) {
                out.push(p);
            }
        }
        out
    }

    /// Specs to ask `latest()` about: every installed active package, with its provider.
    pub fn latest_requests(&self) -> Vec<LatestRequest> {
        self.active()
            .filter_map(|a| {
                let c = a.choice?;
                a.installed?;
                let pkg = self.rc.repo.packages.get(a.name);
                let cfg = pkg.and_then(|p| p.providers.get(&c.id));
                Some(LatestRequest {
                    package: a.name.to_string(),
                    provider: c.id.clone(),
                    spec: spec_for_in(&c.native_name, cfg, pkg.map(|p| p.dir.as_path())),
                })
            })
            .collect()
    }
}

pub struct LatestRequest {
    pub package: String,
    pub provider: String,
    pub spec: Spec,
}

/// `~/x` for paths under home.
pub fn tilde(p: &Path, home: &Path) -> String {
    match p.strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
        Ok(rest) => format!("~/{}", dots_core::paths::slashed(rest)),
        Err(_) => p.display().to_string(),
    }
}

/// Is `latest` something dots would move `have` to? A newer release only counts when it still
/// satisfies the wanted version (an exact pin is never outdated), and a pinned install never is.
pub fn is_outdated(wanted: Option<&str>, have: &str, latest: &str, pinned: bool) -> bool {
    dots_engine::is_outdated(&parse_wanted(wanted), have, latest, pinned)
}

// ------------------------------------------------------------------ latest-version cache

/// One provider's cached `latest()` answers: `<cache>/latest/<provider>.json`.
#[derive(Debug, Clone, Default)]
pub struct CacheFile {
    /// Seconds since the epoch of the last refresh.
    pub fetched: u64,
    /// Provider-native name to its latest version; `None` means "asked, no answer".
    pub versions: BTreeMap<String, Option<String>>,
}

impl CacheFile {
    pub fn fresh(&self, now: u64, ttl_secs: u64) -> bool {
        now.saturating_sub(self.fetched) < ttl_secs
    }

    fn to_json(&self) -> Value {
        json!({ "schema": 1, "fetched": self.fetched, "versions": self.versions })
    }

    fn from_json(v: &Value) -> Option<CacheFile> {
        let fetched = v.get("fetched")?.as_u64()?;
        let versions = v
            .get("versions")?
            .as_object()?
            .iter()
            .map(|(k, v)| (k.clone(), v.as_str().map(str::to_string)))
            .collect();
        Some(CacheFile { fetched, versions })
    }
}

pub struct LatestCache {
    dir: PathBuf,
}

impl LatestCache {
    pub fn at(dir: PathBuf) -> Self {
        LatestCache { dir }
    }

    pub fn new(dirs: &Dirs) -> Self {
        LatestCache {
            dir: dirs.latest_cache(),
        }
    }

    fn path(&self, provider: &str) -> PathBuf {
        self.dir.join(format!("{provider}.json"))
    }

    /// A missing or unreadable file is an empty cache.
    pub fn load(&self, provider: &str) -> Option<CacheFile> {
        let text = std::fs::read_to_string(self.path(provider)).ok()?;
        CacheFile::from_json(&serde_json::from_str(&text).ok()?)
    }

    pub fn store(&self, provider: &str, file: &CacheFile) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let mut text =
            serde_json::to_string_pretty(&file.to_json()).map_err(std::io::Error::other)?;
        text.push('\n');
        dots_files::atomic_write(&self.path(provider), text.as_bytes())
    }

    /// Cached latest versions of every provider, whatever their age.
    pub fn load_all(&self) -> BTreeMap<String, CacheFile> {
        let mut out = BTreeMap::new();
        let Ok(rd) = std::fs::read_dir(&self.dir) else {
            return out;
        };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if let Some(id) = name.strip_suffix(".json")
                && let Some(f) = self.load(id)
            {
                out.insert(id.to_string(), f);
            }
        }
        out
    }
}

// -------------------------------------------------------------- installed-version cache

/// What one provider instance said is installed, and when it said it.
#[derive(Debug, Clone, Default)]
pub struct InstalledEntry {
    pub fetched: u64,
    pub installed: BTreeMap<String, Installed>,
}

/// One provider's cached `installed()` answers: `<cache>/installed/<provider>.json`. Each
/// instance (the shared one `*`, a per-package one `pkg:<name>`) has its own fetch time, so a
/// package added to the repo after the file was written is still asked.
#[derive(Debug, Clone, Default)]
pub struct InstalledFile {
    /// Seconds since the epoch of the last write.
    pub fetched: u64,
    pub instances: BTreeMap<String, InstalledEntry>,
}

fn instance_key(pkg: Option<&str>) -> String {
    pkg.map_or("*".to_string(), |p| format!("pkg:{p}"))
}

impl InstalledFile {
    fn to_json(&self) -> Value {
        let instances: serde_json::Map<String, Value> = self
            .instances
            .iter()
            .map(|(k, e)| {
                let installed: serde_json::Map<String, Value> = e
                    .installed
                    .iter()
                    .map(|(n, i)| {
                        (
                            n.clone(),
                            json!({ "version": i.version, "pinned": i.pinned, "source": i.source }),
                        )
                    })
                    .collect();
                (
                    k.clone(),
                    json!({ "fetched": e.fetched, "installed": installed }),
                )
            })
            .collect();
        json!({ "schema": 1, "fetched": self.fetched, "instances": instances })
    }

    fn from_json(v: &Value) -> Option<InstalledFile> {
        let fetched = v.get("fetched")?.as_u64()?;
        let mut instances = BTreeMap::new();
        for (k, e) in v.get("instances")?.as_object()? {
            let mut installed = BTreeMap::new();
            for (n, i) in e.get("installed")?.as_object()? {
                installed.insert(
                    n.clone(),
                    Installed {
                        version: i.get("version")?.as_str()?.to_string(),
                        pinned: i.get("pinned")?.as_bool()?,
                        source: i.get("source").and_then(Value::as_str).map(str::to_string),
                    },
                );
            }
            instances.insert(
                k.clone(),
                InstalledEntry {
                    fetched: e.get("fetched")?.as_u64()?,
                    installed,
                },
            );
        }
        Some(InstalledFile { fetched, instances })
    }
}

pub struct InstalledCache {
    dir: PathBuf,
}

impl InstalledCache {
    pub fn new(dirs: &Dirs) -> Self {
        InstalledCache {
            dir: dirs.installed_cache(),
        }
    }

    fn path(&self, provider: &str) -> PathBuf {
        self.dir.join(format!("{provider}.json"))
    }

    /// A missing or unreadable file is an empty cache.
    pub fn load(&self, provider: &str) -> Option<InstalledFile> {
        let text = std::fs::read_to_string(self.path(provider)).ok()?;
        InstalledFile::from_json(&serde_json::from_str(&text).ok()?)
    }

    pub fn store(&self, provider: &str, file: &InstalledFile) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let mut text =
            serde_json::to_string_pretty(&file.to_json()).map_err(std::io::Error::other)?;
        text.push('\n');
        dots_files::atomic_write(&self.path(provider), text.as_bytes())
    }
}

/// `checked_at` of a report: the oldest fetch time of the installed and the latest answers it
/// used, each an RFC 3339 UTC string or `null`.
pub fn checked_at(installed: Option<u64>, latest: Option<u64>) -> Value {
    let ts = |t: Option<u64>| {
        t.map(|s| dots_engine::rfc3339(std::time::UNIX_EPOCH + std::time::Duration::from_secs(s)))
    };
    json!({ "installed": ts(installed), "latest": ts(latest) })
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Oldest fetch time among the cached latest answers of `providers` (those without a cache
/// file do not count).
pub fn latest_checked<'a>(
    cache: &BTreeMap<String, CacheFile>,
    providers: impl IntoIterator<Item = &'a str>,
) -> Option<u64> {
    providers
        .into_iter()
        .filter_map(|p| cache.get(p).map(|f| f.fetched))
        .min()
}

/// The cached latest version of `native` under `provider`.
pub fn cached_latest<'a>(
    cache: &'a BTreeMap<String, CacheFile>,
    provider: &str,
    native: &str,
) -> Option<&'a str> {
    cache.get(provider)?.versions.get(native)?.as_deref()
}

/// Fixtures for in-process tests: a repo in a temp dir, a registry of fake providers and a
/// `Loaded` assembled from them, with no process spawning beyond `git`.
#[cfg_attr(not(unix), allow(dead_code, unused_imports))] // helpers of unix-only tests
#[cfg(test)]
pub mod testing {
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    use dots_facts::{Chain, Facts};
    use dots_model::{MachineConfig, Repo};
    use dots_providers::{
        Action, Availability, BinEntry, Caps, Ctx, Installed, Latest, Op, Outcome, Provider,
        Registry, Result, Spec,
    };
    use dots_testkit::FakeProvider;

    use super::*;
    use crate::context::MachineCtx;

    pub struct Fixture {
        pub tmp: tempfile::TempDir,
        pub root: PathBuf,
        pub dirs: Dirs,
    }

    pub fn write(p: &Path, text: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    impl Fixture {
        /// `pkgs`: (name, package.toml body after the header). All are in bundle `all`.
        pub fn new(pkgs: &[(&str, &str)]) -> Fixture {
            let tmp = tempfile::tempdir().unwrap();
            let root = tmp.path().join("repo");
            write(&root.join("dots.toml"), "schema = 1\nname = \"t\"\n");
            let mut names = Vec::new();
            for (name, body) in pkgs {
                names.push(format!("\"{name}\""));
                write(
                    &root.join(format!("packages/{name}/package.toml")),
                    &format!("schema = 1\nname = \"{name}\"\n{body}"),
                );
            }
            write(
                &root.join("bundles/all.toml"),
                &format!("schema = 1\npackages = [{}]\n", names.join(", ")),
            );
            let home = tmp.path().join("home");
            std::fs::create_dir_all(&home).unwrap();
            let dirs = Dirs::resolve(Some(&home), &dots_core::ProcessEnv);
            Fixture { tmp, root, dirs }
        }

        pub fn facts(sudo: bool) -> Facts {
            Facts {
                os: "linux".into(),
                arch: "x86_64".into(),
                distro: Some("debian".into()),
                has_sudo: sudo,
                hostname: "box".into(),
                user: "u".into(),
                ..Default::default()
            }
        }

        /// Load with `registry`, the given facts and a PATH of `path` (colon separated).
        pub fn load(&self, registry: Registry, facts: Facts, path: &str) -> Loaded {
            let repo = Repo::load(&self.root).unwrap().value;
            let chain = Chain::build(&facts, &BTreeMap::new(), &[]);
            let machine = MachineConfig {
                bundles: vec!["all".into()],
                ..Default::default()
            };
            let rc = RepoCtx {
                m: MachineCtx {
                    root: self.root.clone(),
                    machine,
                    facts,
                    warnings: vec![],
                    ident: crate::roots::RootIdent::main(),
                },
                repo,
                chain,
                lock: Default::default(),
            };
            let mut pctx = providers::exec_ctx(&self.dirs, false, false, "test");
            pctx.env.insert("PATH".into(), path.to_string());
            match assemble(rc, registry, pctx, None) {
                Ok(l) => l,
                Err((e, _)) => panic!("{e:?}"),
            }
        }
    }

    /// A fake provider whose `bins()` reports real files.
    pub struct BinsProvider {
        pub inner: FakeProvider,
        /// (package, path of its executable)
        pub bins: Vec<(String, PathBuf)>,
    }

    impl Provider for BinsProvider {
        fn id(&self) -> &'static str {
            self.inner.id()
        }
        fn caps(&self) -> Caps {
            self.inner.caps()
        }
        fn availability(&self, f: &Facts) -> Availability {
            self.inner.availability(f)
        }
        fn installed(&self, c: &Ctx) -> Result<BTreeMap<String, Installed>> {
            self.inner.installed(c)
        }
        fn latest(&self, c: &Ctx, s: &[Spec]) -> Result<BTreeMap<String, Latest>> {
            self.inner.latest(c, s)
        }
        fn plan(&self, o: &[Op]) -> Result<Vec<Action>> {
            self.inner.plan(o)
        }
        fn exec(&self, c: &Ctx, a: &Action) -> Result<Outcome> {
            self.inner.exec(c, a)
        }
        fn bins(&self, _: &Ctx, installed: &BTreeMap<String, Installed>) -> Result<Vec<BinEntry>> {
            Ok(self
                .bins
                .iter()
                .filter(|(p, _)| installed.contains_key(p))
                .map(|(p, path)| BinEntry {
                    package: p.clone(),
                    bin: path.file_name().unwrap().to_string_lossy().into_owned(),
                    path: path.clone(),
                })
                .collect())
        }
    }

    /// An executable file.
    pub fn exe(path: &Path) {
        write(path, "#!/bin/sh\n");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
}
