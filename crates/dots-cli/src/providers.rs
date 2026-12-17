//! The provider registry for this run and the installed-state query.
//!
//! Shared providers (brew, apt, cargo, uv, git) are one instance each. `script` is one instance
//! per package that declares `[providers.script]`; `git` additionally gets one instance per
//! package declaring `[providers.git]` (its repo registered); user-defined providers come from
//! the `[providers.<id>]` tables in the repo's dots.toml.

use std::path::Path;

use dots_core::Dirs;
use dots_facts::Facts;
use dots_model::{ProviderConfig, Repo};
use dots_providers::apt::AptProvider;
use dots_providers::archive::ArchiveProvider;
use dots_providers::brew::BrewProvider;
use dots_providers::cargo::CargoProvider;
use dots_providers::claude_plugin::{ClaudePluginProvider, ClaudeWarning, ConfigDirOptions};
use dots_providers::custom::{CustomDef, CustomProvider};
use dots_providers::git::{GitOpts, GitProvider};
use dots_providers::mas::MasProvider;
use dots_providers::npm::NpmProvider;
use dots_providers::script::{ScriptConfig, ScriptEnv, ScriptProvider};
use dots_providers::uv::UvProvider;
use dots_providers::vscode_ext::VscodeExtProvider;
use dots_providers::winget::WingetProvider;
use dots_providers::{Ctx, Registry};
use dots_resolve::InstalledMap;
use serde_json::Value;

/// The execution context for provider calls: the log directory for the run, the cache dir and
/// the process environment.
///
/// `--home <dir>` (spec reconcile-engine, "Sandboxed home") redirects the user paths dots
/// WRITES: file destinations, config, state, cache and data dirs. It does not redirect the
/// provider tools: `brew`, `apt`, `cargo` and `uv` keep the real `HOME` (in `env` and as
/// `Ctx::home`, where they look for `~/.cargo`, `~/.local/bin/uv` and the like). Pointing them
/// at an empty scratch home made `brew info --installed` miss tapped formulae and made
/// cargo/uv look for themselves in a directory that has nothing. Only when the process has no
/// `HOME` does the (possibly sandboxed) `dirs.home` stand in.
pub fn exec_ctx(dirs: &Dirs, offline: bool, dry_run: bool, run_id: &str) -> Ctx {
    exec_ctx_from(dirs, process_env(), offline, dry_run, run_id)
}

/// The process environment as a map, without the variables that point git at a repository
/// (see `dots_providers::GIT_REPO_ENV`: dots run from a git hook inherits them). Windows spells the search path `Path` (names are
/// case-insensitive there), but everything in dots looks it up as `PATH`; and a Windows
/// process has no `HOME`, only `USERPROFILE`, which stands in for it.
fn process_env() -> std::collections::BTreeMap<String, String> {
    let mut env = dots_providers::without_git_repo_env(std::env::vars().collect());
    if cfg!(windows) {
        if let Some(k) = env.keys().find(|k| k.eq_ignore_ascii_case("PATH")).cloned()
            && k != "PATH"
            && let Some(v) = env.remove(&k)
        {
            env.insert("PATH".into(), v);
        }
        if !env.contains_key("HOME")
            && let Some(p) = env.get("USERPROFILE").cloned()
        {
            env.insert("HOME".into(), p);
        }
    }
    env
}

fn exec_ctx_from(
    dirs: &Dirs,
    mut env: std::collections::BTreeMap<String, String>,
    offline: bool,
    dry_run: bool,
    run_id: &str,
) -> Ctx {
    let home = match env.get("HOME").filter(|h| !h.is_empty()) {
        Some(h) => std::path::PathBuf::from(h),
        None => {
            env.insert("HOME".into(), dirs.home.to_string_lossy().into_owned());
            dirs.home.clone()
        }
    };
    // Seconds, or a duration like `90s`, `5m`; anything else keeps the default.
    let query_timeout = env
        .get("DOTS_QUERY_TIMEOUT")
        .and_then(|v| dots_providers::script::parse_duration(v).ok())
        .filter(|d| !d.is_zero())
        .unwrap_or(dots_providers::DEFAULT_QUERY_TIMEOUT);
    Ctx {
        dry_run,
        offline,
        query_timeout,
        env,
        home,
        cache_dir: dirs.cache.clone(),
        log_dir: dirs.logs(run_id),
        state_dir: dirs.state.clone(),
        data_dir: dirs.data.clone(),
        ..Ctx::default()
    }
}

/// Put the `[env] path` directories of every active package in front of the inherited `PATH`
/// in `pctx`, so provider commands (script `check`/`version`/`install`, hooks, a declarative
/// provider's `available` and `installed`) find tools installed into `~/.local/bin`,
/// `~/.bun/bin` and the like, as the user's shell does. Which packages are active is a pure
/// computation (no provider is asked), so this runs before the real registry exists.
pub fn with_env_path(mut pctx: Ctx, rc: &crate::context::RepoCtx, dirs: &Dirs) -> Ctx {
    let settings = crate::config_cmd::settings_for(rc);
    let none = Registry::new();
    let installed = InstalledMap::new();
    let res = dots_resolve::resolve_full(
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
    );
    let contribs: Vec<dots_env::Contribution> = res
        .active()
        .filter_map(|p| {
            let e = &rc.repo.packages.get(&p.name)?.env;
            // A package that only sets variables (an `npm-prefix` package) counts too.
            (!e.path.is_empty() || !e.vars.is_empty())
                .then(|| dots_env::Contribution::new(p.name.clone(), e.clone()))
        })
        .collect();
    if contribs.is_empty() {
        return pctx;
    }
    let mut c = dots_env::EnvCtx::new(&dirs.home);
    c.vars = dots_files::resolve_path_vars(&rc.repo.manifest.paths, rc.chain.levels());
    let overlay = dots_env::EnvOverlay::from_contributions(c, &contribs);
    let base = pctx
        .env
        .get("PATH")
        .map(std::ffi::OsString::from)
        .or_else(|| std::env::var_os("PATH"));
    // The variables too, expanded and over the inherited environment: the shell sources
    // env.sh after the real environment is set, so a package's `export` wins there as here.
    pctx.env.extend(overlay.runner_env(base.as_deref()));
    pctx
}

/// `DOTS_PROVIDERS=brew,script` (or `none`) limits which providers exist for this run; unset
/// means all. It keeps sandboxed runs and tests independent of what the host has installed.
fn enabled(ctx: &Ctx, id: &str) -> bool {
    match ctx.env.get("DOTS_PROVIDERS") {
        None => true,
        Some(list) => list.split(',').any(|p| p.trim() == id),
    }
}

/// `[provider.claude-plugin]`: `config_dirs` (paths or globs) and `discover` (`false`: those
/// dirs alone). `dots.toml` gives the repo's values; the machine config's own table replaces
/// them per key.
pub fn claude_plugin_options(
    repo: &std::collections::BTreeMap<String, Value>,
    machine: &std::collections::BTreeMap<String, Value>,
) -> ConfigDirOptions {
    let mut out = ConfigDirOptions::default();
    for table in [repo.get("claude-plugin"), machine.get("claude-plugin")] {
        if let Some(dirs) = table
            .and_then(|t| t.get("config_dirs"))
            .and_then(Value::as_array)
        {
            out.config_dirs = dirs
                .iter()
                .filter_map(|d| d.as_str().map(str::to_string))
                .collect();
        }
        if let Some(d) = table
            .and_then(|t| t.get("discover"))
            .and_then(Value::as_bool)
        {
            out.discover = d;
        }
    }
    out
}

/// What a script provider reads from the machine: its package's settings become
/// `DOTS_SETTING_<KEY>` and the machine tags `DOTS_TAGS`. Secrets are included (a script may
/// need its token) and, like every setting value here, are never written to logs or reports.
#[derive(Clone, Copy)]
pub struct ScriptInputs<'a> {
    pub tags: &'a [String],
    pub settings: &'a dots_config::Settings,
    /// `[provider.<id>]` of the machine config.
    pub machine_provider: &'a std::collections::BTreeMap<String, Value>,
}

/// A setting value as an environment variable: lists newline-joined, bools `1`/`0`.
fn env_value(v: &serde_json::Value) -> String {
    use serde_json::Value;
    match v {
        Value::Bool(b) => if *b { "1" } else { "0" }.to_string(),
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(env_value).collect::<Vec<_>>().join("\n"),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// The applicable settings of `package` that have a value, by key.
pub(crate) fn script_settings(
    settings: &dots_config::Settings,
    package: &str,
) -> std::collections::BTreeMap<String, String> {
    settings
        .of_package(package)
        .filter(|s| s.applies)
        .filter_map(|s| Some((s.key.clone(), env_value(s.value()?))))
        .collect()
}

/// Registry with only the shared providers (no repo needed).
pub fn shared_registry(ctx: &Ctx) -> Registry {
    let mut r = Registry::new();
    if enabled(ctx, "brew") {
        r.register(Box::new(BrewProvider::new()));
    }
    if enabled(ctx, "apt") {
        r.register(Box::new(AptProvider::new()));
    }
    if enabled(ctx, "cargo") {
        r.register(Box::new(CargoProvider::for_ctx(ctx)));
    }
    if enabled(ctx, "uv") {
        r.register(Box::new(UvProvider::for_ctx(ctx)));
    }
    if enabled(ctx, "git") {
        r.register(Box::new(GitProvider::for_ctx(ctx)));
    }
    if enabled(ctx, "winget") {
        r.register(Box::new(WingetProvider::for_ctx(ctx)));
    }
    if enabled(ctx, "scoop") {
        r.register(Box::new(dots_providers::scoop::ScoopProvider::for_ctx(ctx)));
    }
    if enabled(ctx, "vscode-ext") {
        r.register(Box::new(VscodeExtProvider::for_ctx(ctx)));
    }
    if enabled(ctx, "font") {
        r.register(Box::new(dots_providers::font::FontProvider::for_ctx(ctx)));
    }
    if enabled(ctx, "claude-plugin") {
        r.register(Box::new(ClaudePluginProvider::for_ctx(
            ctx,
            ConfigDirOptions::default(),
        )));
    }
    if enabled(ctx, "browser-ext") {
        r.register(Box::new(
            dots_providers::browser_ext::BrowserExtProvider::for_ctx(ctx),
        ));
    }
    if enabled(ctx, "npm") {
        r.register(Box::new(NpmProvider::for_ctx(ctx)));
    }
    if enabled(ctx, "mas") {
        r.register(Box::new(MasProvider::for_ctx(ctx)));
    }
    r
}

fn script_config(s: &dots_model::Script, bins: Vec<String>, home: &Path) -> ScriptConfig {
    ScriptConfig {
        check: s.check.clone(),
        version: s.version.clone(),
        latest: s.latest.clone(),
        install: s.install.clone(),
        upgrade: s.upgrade.clone(),
        uninstall: s.uninstall.clone(),
        shell: s.shell.clone(),
        needs_root: s.needs_root,
        interactive: s.interactive,
        versionless: s.versionless,
        timeout: s.timeout.clone(),
        lock: s.lock.clone(),
        repo: s.repo.as_deref().map(|r| expand_dst(r, home)),
        min_rev: s.min_rev.clone(),
        bins,
        fetch: s.fetch.as_ref().and_then(|f| {
            Some(dots_providers::script::FetchSpec {
                url: f.url.clone()?,
                sha256: f.sha256.clone(),
            })
        }),
    }
}

/// Every real provider: shared ones, a script instance per scripted package, a git instance per
/// git package, and the user-defined providers of `repo`.
pub fn registry(
    dirs: &Dirs,
    ctx: &Ctx,
    facts: &Facts,
    repo: Option<&Repo>,
    root: &Path,
    inputs: ScriptInputs<'_>,
) -> Registry {
    registry_with_handles(dirs, ctx, facts, repo, root, inputs).0
}

/// The script provider instances of a run, by package, so the caller can read what they
/// downloaded (`ScriptProvider::fetched_sha256`) once they have run.
#[derive(Default)]
pub struct ScriptHandles(
    pub std::collections::BTreeMap<String, std::sync::Arc<ScriptProvider>>,
    /// The `archive` instances, by package: they share their download record with the
    /// registered copy (`ArchiveProvider::fetched`).
    pub std::collections::BTreeMap<String, ArchiveProvider>,
    /// What `font` packages downloaded (`ArchiveFontDownloads::fetched`), recorded like archive
    /// rows.
    pub dots_providers::font::ArchiveFontDownloads,
);

/// A script provider shared with [`ScriptHandles`]: the registry owns a box, the caller keeps
/// the `Arc`.
struct Shared(std::sync::Arc<ScriptProvider>);

impl dots_providers::Provider for Shared {
    fn id(&self) -> &'static str {
        self.0.id()
    }
    fn caps(&self) -> dots_providers::Caps {
        self.0.caps()
    }
    fn lock_key(&self) -> Option<String> {
        self.0.lock_key()
    }
    fn availability(&self, facts: &Facts) -> dots_providers::Availability {
        self.0.availability(facts)
    }
    fn availability_in(&self, ctx: &Ctx, facts: &Facts) -> dots_providers::Availability {
        self.0.availability_in(ctx, facts)
    }
    fn installed(
        &self,
        ctx: &Ctx,
    ) -> dots_providers::Result<std::collections::BTreeMap<String, dots_providers::Installed>> {
        self.0.installed(ctx)
    }
    fn latest(
        &self,
        ctx: &Ctx,
        specs: &[dots_providers::Spec],
    ) -> dots_providers::Result<std::collections::BTreeMap<String, dots_providers::Latest>> {
        self.0.latest(ctx, specs)
    }
    fn plan(
        &self,
        ops: &[dots_providers::Op],
    ) -> dots_providers::Result<Vec<dots_providers::Action>> {
        self.0.plan(ops)
    }
    fn exec(
        &self,
        ctx: &Ctx,
        action: &dots_providers::Action,
    ) -> dots_providers::Result<dots_providers::Outcome> {
        self.0.exec(ctx, action)
    }
    fn bins(
        &self,
        ctx: &Ctx,
        installed: &std::collections::BTreeMap<String, dots_providers::Installed>,
    ) -> dots_providers::Result<Vec<dots_providers::BinEntry>> {
        self.0.bins(ctx, installed)
    }
    fn owner_of(
        &self,
        ctx: &Ctx,
        paths: &[std::path::PathBuf],
    ) -> dots_providers::Result<std::collections::BTreeMap<std::path::PathBuf, String>> {
        self.0.owner_of(ctx, paths)
    }
    // Every method with a default is forwarded too: a wrapper that falls back to the default
    // silently drops the script's own answer (it lost `stale_reason` and `built_commit`).
    fn plan_with_wanted(
        &self,
        ops: &[dots_providers::Op],
        wanted: &[dots_providers::Spec],
    ) -> dots_providers::Result<Vec<dots_providers::Action>> {
        self.0.plan_with_wanted(ops, wanted)
    }
    fn stale_reason(&self, ctx: &Ctx, spec: &dots_providers::Spec) -> Option<String> {
        self.0.stale_reason(ctx, spec)
    }
    fn built_commit(
        &self,
        ctx: &Ctx,
        spec: &dots_providers::Spec,
    ) -> std::result::Result<dots_providers::BuiltCommit, String> {
        self.0.built_commit(ctx, spec)
    }
    fn commit_contains(
        &self,
        ctx: &Ctx,
        spec: &dots_providers::Spec,
        min_rev: &str,
        commit: &str,
    ) -> dots_providers::Containment {
        self.0.commit_contains(ctx, spec, min_rev, commit)
    }
    fn commit_on_remote(
        &self,
        ctx: &Ctx,
        spec: &dots_providers::Spec,
        commit: &str,
        branch: &str,
    ) -> Option<bool> {
        self.0.commit_on_remote(ctx, spec, commit, branch)
    }
    fn at_commit(&self, ctx: &Ctx, spec: &dots_providers::Spec, commit: &str) -> Option<bool> {
        self.0.at_commit(ctx, spec, commit)
    }
    fn step_note(&self, ctx: &Ctx, spec: &dots_providers::Spec) -> Option<String> {
        self.0.step_note(ctx, spec)
    }
    fn pending_restart(&self, ctx: &Ctx, spec: &dots_providers::Spec) -> Option<String> {
        self.0.pending_restart(ctx, spec)
    }
    fn retry_each(&self, action: &dots_providers::Action) -> Option<Vec<dots_providers::Action>> {
        self.0.retry_each(action)
    }
    fn removal_collateral(
        &self,
        ctx: &Ctx,
        action: &dots_providers::Action,
    ) -> dots_providers::Result<Vec<String>> {
        self.0.removal_collateral(ctx, action)
    }
    fn roots(
        &self,
        ctx: &Ctx,
    ) -> dots_providers::Result<Option<std::collections::BTreeSet<String>>> {
        self.0.roots(ctx)
    }
}

/// Stands in for a package's script provider when its declaration cannot work (a `fetch`
/// without a `url`): every call fails with `schema-invalid-value` and a `file:line`, so the
/// package fails in plan and apply instead of silently dropping out.
struct Invalid {
    id: &'static str,
    message: String,
}

impl Invalid {
    fn err<T>(&self) -> dots_providers::Result<T> {
        Err(dots_providers::ProviderError::Coded {
            code: "schema-invalid-value",
            message: self.message.clone(),
            log: None,
        })
    }
}

impl dots_providers::Provider for Invalid {
    fn id(&self) -> &'static str {
        self.id
    }
    fn caps(&self) -> dots_providers::Caps {
        dots_providers::Caps {
            batch_install: false,
            exact_version: dots_providers::Support::No,
            pin: false,
            needs_root: false,
            uninstall: false,
            exclusive_lock: false,
        }
    }
    fn availability(&self, _: &Facts) -> dots_providers::Availability {
        dots_providers::Availability::Ready {
            bin_path: "sh".into(),
        }
    }
    fn installed(
        &self,
        _: &Ctx,
    ) -> dots_providers::Result<std::collections::BTreeMap<String, dots_providers::Installed>> {
        self.err()
    }
    fn latest(
        &self,
        _: &Ctx,
        _: &[dots_providers::Spec],
    ) -> dots_providers::Result<std::collections::BTreeMap<String, dots_providers::Latest>> {
        self.err()
    }
    fn plan(
        &self,
        _: &[dots_providers::Op],
    ) -> dots_providers::Result<Vec<dots_providers::Action>> {
        self.err()
    }
    fn exec(
        &self,
        _: &Ctx,
        _: &dots_providers::Action,
    ) -> dots_providers::Result<dots_providers::Outcome> {
        self.err()
    }
    fn bins(
        &self,
        _: &Ctx,
        _: &std::collections::BTreeMap<String, dots_providers::Installed>,
    ) -> dots_providers::Result<Vec<dots_providers::BinEntry>> {
        self.err()
    }
}

/// [`registry`], plus handles on the script instances. A script's `fetch` file is checked
/// against the hash `dots.lock` recorded for it on first use.
pub fn registry_with_handles(
    dirs: &Dirs,
    ctx: &Ctx,
    facts: &Facts,
    repo: Option<&Repo>,
    root: &Path,
    inputs: ScriptInputs<'_>,
) -> (Registry, ScriptHandles) {
    let mut reg = shared_registry(ctx);
    let mut handles = ScriptHandles::default();
    let Some(repo) = repo else {
        return (reg, handles);
    };
    if enabled(ctx, "claude-plugin") {
        reg.register(Box::new(ClaudePluginProvider::for_ctx(
            ctx,
            claude_plugin_options(&repo.manifest.provider, inputs.machine_provider),
        )));
    }
    let lock = dots_lock::Lock::load(&root.join(dots_lock::FILE)).unwrap_or_default();
    if enabled(ctx, "font") {
        // Font archives are checked against the hash the lock recorded for the same tag.
        let mut dl = dots_providers::font::ArchiveFontDownloads::new();
        for (name, pkg) in &repo.packages {
            if pkg.providers.contains_key("font")
                && let Some(c) = lock.content_for(&archive_item(name))
                && let (Some(version), Some(sha256)) = (c.rev.clone(), c.sha256.clone())
            {
                dl = dl.with_lock_pin(name, dots_providers::archive::LockPin { version, sha256 });
            }
        }
        handles.2 = dl.clone();
        let mut fonts = dots_providers::font::FontProvider::new().with_archive(Box::new(dl));
        // Each font package's options, so `installed()` can recognise fonts that are already
        // in the font directory.
        for (name, pkg) in &repo.packages {
            if let Some(cfg @ ProviderConfig::Font(_)) = pkg.providers.get("font") {
                let native = cfg.common().name.clone().unwrap_or_else(|| name.clone());
                let spec = dots_resolve::spec_for_in(&native, Some(cfg), Some(&pkg.dir));
                let opts: Vec<(&str, &str)> = spec
                    .opts
                    .iter()
                    .map(|(k, v)| (k.as_str(), v.as_str()))
                    .collect();
                fonts = fonts.package(&native, &opts);
            }
        }
        reg.register(Box::new(fonts));
    }
    if enabled(ctx, "browser-ext") {
        // Each package's options, so `installed()` can recognise an extension that the
        // browser's profile already has.
        let mut b = dots_providers::browser_ext::BrowserExtProvider::for_ctx(ctx);
        for (name, pkg) in &repo.packages {
            if let Some(cfg @ ProviderConfig::BrowserExt(_)) = pkg.providers.get("browser-ext") {
                let native = cfg.common().name.clone().unwrap_or_else(|| name.clone());
                let spec = dots_resolve::spec_for_in(&native, Some(cfg), Some(&pkg.dir));
                let opts: Vec<(&str, &str)> = spec
                    .opts
                    .iter()
                    .map(|(k, v)| (k.as_str(), v.as_str()))
                    .collect();
                b = b.package(&native, &opts);
            }
        }
        reg.register(Box::new(b));
    }
    register_custom(&mut reg, ctx, facts, repo);
    // One instance per editor fork (`bin = "cursor"`), cloned per package: clones share one read.
    let mut forks = std::collections::BTreeMap::<String, VscodeExtProvider>::new();
    for (name, pkg) in &repo.packages {
        for cfg in pkg.providers.values() {
            match cfg {
                ProviderConfig::VscodeExt(v) if enabled(ctx, "vscode-ext") => {
                    if let Some(b) = v.bin.as_deref().filter(|b| *b != "code") {
                        let fork = forks
                            .entry(b.to_string())
                            .or_insert_with(|| VscodeExtProvider::for_bin(ctx, b));
                        reg.register_for(name, Box::new(fork.clone()));
                    }
                }
                ProviderConfig::Script(s)
                    if enabled(ctx, "script")
                        && s.fetch.as_ref().is_some_and(|f| f.url.is_none()) =>
                {
                    let file = pkg.dir.join("package.toml").display().to_string();
                    let line = pkg
                        .spans
                        .get("providers.script.fetch")
                        .or_else(|| pkg.spans.get("providers.script"))
                        .map_or_else(|| "1".to_string(), |a| a.0.to_string());
                    reg.register_for(
                        name,
                        Box::new(Invalid {
                            id: "script",
                            message: format!(
                                "schema-invalid-value: {file}:{line}: `providers.script.fetch` needs a `url`"
                            ),
                        }),
                    );
                }
                ProviderConfig::Script(s) if enabled(ctx, "script") => {
                    let env = ScriptEnv {
                        home: dirs.home.clone(),
                        pkg_dir: pkg.dir.clone(),
                        root: root.to_path_buf(),
                        state: dirs.state.clone(),
                        bin_dir: dirs.home.join(".local/bin"),
                        lib_dir: root.join("lib"),
                        tags: inputs.tags.to_vec(),
                        settings: script_settings(inputs.settings, name),
                        path_prefix: Vec::new(),
                    };
                    // An invalid script table is a lint matter; the package just has no
                    // script provider.
                    if let Ok(p) = ScriptProvider::new(
                        name,
                        script_config(s, pkg.bins.clone(), &dirs.home),
                        env,
                        facts,
                    ) {
                        let pin = lock
                            .content_for(&fetch_item(name))
                            .and_then(|c| c.sha256.clone());
                        let shared = std::sync::Arc::new(p.with_lock_pin(pin));
                        handles.0.insert(name.clone(), shared.clone());
                        reg.register_for(name, Box::new(Shared(shared)));
                    }
                }
                ProviderConfig::Archive(a) | ProviderConfig::GithubRelease(a)
                    if enabled(ctx, cfg.id()) =>
                {
                    let id: &'static str = if cfg.id() == "archive" {
                        "archive"
                    } else {
                        "github-release"
                    };
                    let built = archive_config(a, &pkg.bins).and_then(|c| {
                        ArchiveProvider::new(id, name, c, facts).map_err(|e| e.to_string())
                    });
                    match built {
                        Ok(p) => {
                            let pin = lock.content_for(&archive_item(name)).and_then(|c| {
                                Some(dots_providers::archive::LockPin {
                                    version: c.rev.clone()?,
                                    sha256: c.sha256.clone()?,
                                })
                            });
                            let p = p
                                .with_dirs(&dirs.data, &dirs.cache, &dirs.home.join(".local/bin"))
                                .with_lock_pin(pin);
                            handles.1.insert(name.clone(), p.clone());
                            reg.register_for(name, Box::new(p));
                        }
                        Err(message) => {
                            let file = pkg.dir.join("package.toml").display().to_string();
                            reg.register_for(
                                name,
                                Box::new(Invalid {
                                    id,
                                    message: format!("schema-invalid-value: {file}: {message}"),
                                }),
                            );
                        }
                    }
                }
                ProviderConfig::Git(g) if enabled(ctx, "git") => {
                    let native = g.name.clone().unwrap_or_else(|| name.clone());
                    if let Some(url) = &g.url {
                        // `dst` (inside home, `~` expanded) is the user's own folder; without
                        // it the clone is dots' (`<data>/git/<name>`).
                        let dest = match g.dst.as_deref() {
                            Some(d) => expand_dst(d, &dirs.home),
                            None => dirs.data.join("git").join(&native),
                        };
                        let env = ScriptEnv {
                            home: dirs.home.clone(),
                            pkg_dir: pkg.dir.clone(),
                            root: root.to_path_buf(),
                            state: dirs.state.clone(),
                            bin_dir: dirs.home.join(".local/bin"),
                            lib_dir: root.join("lib"),
                            tags: inputs.tags.to_vec(),
                            settings: script_settings(inputs.settings, name),
                            path_prefix: Vec::new(),
                        };
                        let opts = GitOpts {
                            branch: g.branch.clone(),
                            build: g.build.clone(),
                            check: g.check.clone(),
                            uninstall: g.uninstall.clone(),
                            shell: g.shell.clone(),
                            timeout: g.timeout.clone(),
                            min_rev: g.min_rev.clone(),
                        };
                        reg.register_for(
                            name,
                            Box::new(
                                GitProvider::for_ctx(ctx)
                                    .repo(&native, url, dest)
                                    .working_copy(&native, opts)
                                    .with_script_env(env, facts),
                            ),
                        );
                    }
                }
                _ => {}
            }
        }
    }
    (reg, handles)
}

/// `~` and `~/...` of a package's `dst`, against the effective home.
fn expand_dst(dst: &str, home: &Path) -> std::path::PathBuf {
    match dst.strip_prefix("~/").or_else(|| dst.strip_prefix("~\\")) {
        Some(rest) => home.join(rest),
        None if dst == "~" => home.to_path_buf(),
        None => std::path::PathBuf::from(dst),
    }
}

/// One declarative provider instance shared by every package of its scope. Each package
/// registers its own copy (the registry scopes by package); only the leader answers
/// `installed()`, so the one batched read (`herdr plugin list --json`) runs once, not once per
/// package.
struct CustomShare {
    inner: std::sync::Arc<CustomProvider>,
    leader: bool,
}

impl dots_providers::Provider for CustomShare {
    fn id(&self) -> &'static str {
        self.inner.id()
    }
    fn caps(&self) -> dots_providers::Caps {
        self.inner.caps()
    }
    fn lock_key(&self) -> Option<String> {
        self.inner.lock_key()
    }
    fn availability(&self, facts: &Facts) -> dots_providers::Availability {
        self.inner.availability(facts)
    }
    fn availability_in(&self, ctx: &Ctx, facts: &Facts) -> dots_providers::Availability {
        self.inner.availability_in(ctx, facts)
    }
    fn installed(
        &self,
        ctx: &Ctx,
    ) -> dots_providers::Result<std::collections::BTreeMap<String, dots_providers::Installed>> {
        if self.leader {
            self.inner.installed(ctx)
        } else {
            Ok(Default::default())
        }
    }
    fn latest(
        &self,
        ctx: &Ctx,
        specs: &[dots_providers::Spec],
    ) -> dots_providers::Result<std::collections::BTreeMap<String, dots_providers::Latest>> {
        self.inner.latest(ctx, specs)
    }
    fn plan(
        &self,
        ops: &[dots_providers::Op],
    ) -> dots_providers::Result<Vec<dots_providers::Action>> {
        self.inner.plan(ops)
    }
    fn exec(
        &self,
        ctx: &Ctx,
        action: &dots_providers::Action,
    ) -> dots_providers::Result<dots_providers::Outcome> {
        self.inner.exec(ctx, action)
    }
    fn bins(
        &self,
        ctx: &Ctx,
        installed: &std::collections::BTreeMap<String, dots_providers::Installed>,
    ) -> dots_providers::Result<Vec<dots_providers::BinEntry>> {
        self.inner.bins(ctx, installed)
    }
}

/// The packages that see a provider a package declares: the package and everything that
/// requires it, directly or not.
fn dependents_of(repo: &Repo, declaring: &str) -> Vec<String> {
    repo.packages
        .keys()
        .filter(|name| {
            let mut seen = std::collections::BTreeSet::new();
            let mut todo = vec![name.as_str()];
            while let Some(n) = todo.pop() {
                if n == declaring {
                    return true;
                }
                if !seen.insert(n) {
                    continue;
                }
                if let Some(p) = repo.packages.get(n) {
                    todo.extend(p.requires.iter().map(|r| r.name()));
                }
            }
            false
        })
        .cloned()
        .collect()
}

/// The declaration of provider `id` as `package` sees it: one declared in a package it requires
/// (or its own) first, else the repo's `[providers.<id>]` table or the bundled definition its
/// `use` lists. `None` when there is no such declaration.
pub fn custom_def(repo: &Repo, package: &str, id: &str) -> Option<CustomDef> {
    use dots_providers::bundled;
    let scoped = repo
        .packages
        .iter()
        .filter(|(_, p)| p.provider_defs.contains_key(id))
        .find(|(decl, _)| dependents_of(repo, decl).iter().any(|d| d == package));
    let table = match scoped {
        Some((_, p)) => Some(bundled::definition_keys(&p.provider_defs[id])),
        None => bundled::effective(
            id,
            repo.manifest.providers.get(id),
            &bundled::use_list(&repo.manifest.providers),
        ),
    }?;
    CustomDef::from_json(id, &table).ok()
}

/// Unknown keys in declarative provider tables: `[providers.<id>]` in `dots.toml` takes the
/// definition keys, and a package's block of a declarative provider takes the common keys plus
/// `source` and `version` (a definition it declares itself may also hold its own definition
/// keys). Built-in provider tables are checked by the schema; this is the same
/// `schema-unknown-key` for the ones the schema cannot know.
pub fn declared_table_errors(repo: &Repo) -> Vec<dots_core::report::Diagnostic> {
    use dots_core::report::{Diagnostic, Provenance};
    use dots_providers::bundled;
    let mut out = Vec::new();
    let mut report = |file: String, line: Option<u32>, key: &str, valid: Vec<&str>, extra: &str| {
        let mut v = valid;
        v.sort_unstable();
        v.dedup();
        let l = line.unwrap_or(1).to_string();
        let mut d = Diagnostic::from_code(
            "schema-unknown-key",
            &[("key", key), ("file", &file), ("line", &l)],
        );
        d.hint = format!("Valid keys here: {}.{extra}", v.join(", "));
        out.push(d.with_provenance(Provenance {
            source: "provider".into(),
            file: Some(file),
            line,
            col: None,
        }));
    };
    let manifest_file = repo.root.join("dots.toml").display().to_string();
    for (id, table) in &repo.manifest.providers {
        if id == "use" {
            continue;
        }
        for k in table.as_object().into_iter().flat_map(|o| o.keys()) {
            if !bundled::DEFINITION_KEYS.contains(&k.as_str()) {
                let line = repo
                    .manifest
                    .spans
                    .get(&format!("providers.{id}.{k}"))
                    .map(|p| p.0);
                report(
                    manifest_file.clone(),
                    line,
                    k,
                    bundled::DEFINITION_KEYS.to_vec(),
                    " A package names what to install in its own `[providers.<id>]` block (`source = \"owner/repo\"`). Or upgrade dots, if the repo uses a newer key.",
                );
            }
        }
    }
    let declared = |id: &str| {
        repo.manifest.providers.contains_key(id)
            || bundled::use_list(&repo.manifest.providers)
                .iter()
                .any(|u| u == id && bundled::is_bundled(u))
            || repo
                .packages
                .values()
                .any(|p| p.provider_defs.contains_key(id))
    };
    for (name, pkg) in &repo.packages {
        let file = pkg.dir.join("package.toml").display().to_string();
        for (id, cfg) in &pkg.providers {
            let ProviderConfig::Custom { table, .. } = cfg else {
                continue;
            };
            if !declared(id) {
                continue;
            }
            for k in table.as_object().into_iter().flat_map(|o| o.keys()) {
                if !bundled::PACKAGE_KEYS.contains(&k.as_str()) {
                    let line = pkg.spans.get(&format!("providers.{id}.{k}")).map(|p| p.0);
                    let extra = if matches!(k.as_str(), "repo" | "url" | "package" | "ext") {
                        " `source` names what to install (`source = \"owner/repo\"`), `name` the provider's own name for it. Or upgrade dots, if the repo uses a newer key."
                    } else {
                        " Or upgrade dots, if the repo uses a newer key."
                    };
                    report(file.clone(), line, k, bundled::PACKAGE_KEYS.to_vec(), extra);
                }
            }
        }
        let _ = name;
    }
    out
}

/// The path variables the providers of `package` fill for its files (`{plugin_config}` of a
/// `herdr-plugin` package), each from its provider's `vars` command. A variable whose command
/// fails (the plugin is not installed yet) is left out; a `dst` that needs it is then
/// unresolved until it is.
pub fn provider_vars(
    repo: &Repo,
    package: &str,
    provider: &str,
    facts: &Facts,
    home: &Path,
) -> std::collections::BTreeMap<String, String> {
    let mut out = std::collections::BTreeMap::new();
    let Some(def) = custom_def(repo, package, provider) else {
        return out;
    };
    if def.vars.is_empty() {
        return out;
    }
    let Some(pkg) = repo.packages.get(package) else {
        return out;
    };
    let cfg = pkg.providers.get(provider);
    let native = cfg
        .and_then(|c| c.common().name)
        .unwrap_or_else(|| package.to_string());
    let spec = dots_resolve::spec_for_in(&native, cfg, Some(&pkg.dir));
    let ctx = Ctx {
        home: home.to_path_buf(),
        ..Ctx::default()
    };
    // Only the variables a file of the package names are worth a command.
    let files = format!("{:?}", pkg.files);
    let names: Vec<String> = def
        .vars
        .keys()
        .filter(|k| files.contains(&format!("{{{k}}}")))
        .cloned()
        .collect();
    let p = CustomProvider::new(def, facts);
    for name in names {
        if let Ok(Some(v)) = p.resolve_var(&ctx, &spec, &name) {
            out.insert(name, v);
        }
    }
    out
}

/// User-defined providers: the repo's `[providers.<id>]` tables, the bundled definitions its
/// `[providers] use` lists (with the repo's table on top), and definitions a package declares
/// in its own `package.toml` (visible to the package and its dependents only).
fn register_custom(reg: &mut Registry, ctx: &Ctx, facts: &Facts, repo: &Repo) {
    use dots_providers::bundled;
    let used = bundled::use_list(&repo.manifest.providers);
    let mut ids: std::collections::BTreeSet<&str> = repo
        .manifest
        .providers
        .keys()
        .map(String::as_str)
        .filter(|k| *k != "use")
        .collect();
    ids.extend(
        used.iter()
            .map(String::as_str)
            .filter(|u| bundled::is_bundled(u)),
    );
    for id in ids {
        if !enabled(ctx, id) {
            continue;
        }
        let table = bundled::effective(id, repo.manifest.providers.get(id), &used);
        if let Some(def) = table.and_then(|t| CustomDef::from_json(id, &t).ok()) {
            reg.register(Box::new(
                CustomProvider::new(def, facts).with_probe(ctx.clone()),
            ));
        }
    }
    for (name, pkg) in &repo.packages {
        for (id, table) in &pkg.provider_defs {
            if !enabled(ctx, id) {
                continue;
            }
            let Ok(def) = CustomDef::from_json(id, &bundled::definition_keys(table)) else {
                continue;
            };
            let inner =
                std::sync::Arc::new(CustomProvider::new(def, facts).with_probe(ctx.clone()));
            for (i, dep) in dependents_of(repo, name).into_iter().enumerate() {
                reg.register_for(
                    &dep,
                    Box::new(CustomShare {
                        inner: inner.clone(),
                        leader: i == 0,
                    }),
                );
            }
        }
    }
}

/// The lock's `[[content]]` item for the asset an archive package downloaded (`rev` is the
/// tag, `sha256` what the download hashed to).
pub fn archive_item(pkg: &str) -> String {
    format!("archive:{pkg}")
}

fn remote(v: &serde_json::Value, key: &str) -> Result<dots_providers::archive::Remote, String> {
    let url = v.get("url").and_then(|u| u.as_str());
    Ok(dots_providers::archive::Remote {
        url: url
            .ok_or_else(|| format!("`{key}` needs a `url`"))?
            .to_string(),
        parse: v.get("parse").and_then(|p| p.as_str()).map(String::from),
    })
}

/// A package's `[providers.archive]` table as the provider reads it.
fn archive_config(
    a: &dots_model::Archive,
    pkg_bins: &[String],
) -> Result<dots_providers::archive::ArchiveConfig, String> {
    use dots_providers::archive::{Asset, Checksum, Kind};
    let repo = a
        .repo
        .clone()
        .or_else(|| {
            let s = a.source.as_deref()?;
            Some(s.strip_prefix("github:").unwrap_or(s).to_string())
        })
        .map(|r| {
            r.trim_start_matches("https://github.com/")
                .trim_end_matches('/')
                .to_string()
        });
    let asset = match &a.asset {
        None => None,
        Some(serde_json::Value::String(s)) => Some(Asset::Pattern(s.clone())),
        Some(serde_json::Value::Object(m)) => Some(Asset::PerPlatform(
            m.iter()
                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
                .collect(),
        )),
        Some(_) => return Err("`asset` is a regex or a table of regexes".into()),
    };
    let sha256 = match &a.sha256 {
        None => None,
        Some(serde_json::Value::String(s)) => Some(Checksum::Literal(s.clone())),
        Some(v @ serde_json::Value::Object(_)) => Some(Checksum::Remote(remote(v, "sha256")?)),
        Some(_) => return Err("`sha256` is a hash or `{ url, parse }`".into()),
    };
    let latest = a.latest.as_ref().map(|v| remote(v, "latest")).transpose()?;
    let kind = match a.kind.as_deref() {
        None => None,
        Some("tar") => Some(Kind::Tar),
        Some("tar.gz") => Some(Kind::TarGz),
        Some("tar.xz") => Some(Kind::TarXz),
        Some("zip") => Some(Kind::Zip),
        Some("binary") => Some(Kind::Binary),
        Some("deb") => Some(Kind::Deb),
        Some("vsix") => Some(Kind::Vsix),
        Some(o) => return Err(format!("unknown `kind` `{o}`")),
    };
    let ex = a.extract.as_ref();
    let mut bins = a.bins.clone();
    if bins.is_empty() {
        bins = pkg_bins.to_vec();
    }
    Ok(dots_providers::archive::ArchiveConfig {
        url: a.url.clone(),
        repo,
        asset,
        sha256,
        latest,
        strip: ex
            .and_then(|e| e.get("strip")?.as_u64())
            .map_or(0, |n| n as usize),
        to: ex.and_then(|e| e.get("to")?.as_str()).map(String::from),
        bins,
        kind,
        editor_bin: a.bin.clone(),
        version: a.version.clone().filter(|v| !v.is_empty()),
    })
}

/// The lock's `[[content]]` item for the file a script package downloads.
pub fn fetch_item(pkg: &str) -> String {
    format!("fetch:{pkg}")
}

/// What the provider queries of one planning pass reported besides the answers.
#[derive(Default)]
pub struct QueryProblems {
    /// A `check` that ran out of time (`query-timeout`): errors for those packages only.
    pub errors: Vec<dots_core::report::Diagnostic>,
    /// A `version` or `latest` that ran out of time: unknown, the plan goes on.
    pub warnings: Vec<dots_core::report::Diagnostic>,
}

impl QueryProblems {
    fn take(errors: Vec<dots_core::report::Diagnostic>) -> Self {
        QueryProblems {
            errors,
            warnings: take_query_warnings(),
        }
    }
}

/// The `version` / `latest` queries that timed out since the last call, and the `min_rev`s that
/// could not be checked, as warnings.
pub fn take_query_warnings() -> Vec<dots_core::report::Diagnostic> {
    let mut out: Vec<_> = dots_providers::take_query_timeouts()
        .into_iter()
        .map(|t| {
            dots_core::report::Diagnostic::from_code(
                "version-query-timeout",
                &[
                    ("package", &t.package),
                    ("what", t.what),
                    ("timeout", &t.timeout),
                ],
            )
        })
        .collect();
    out.extend(
        dots_providers::claude_plugin::take_claude_warnings()
            .into_iter()
            .map(|w| match w {
                ClaudeWarning::MarketplaceConflict {
                    marketplace,
                    dir,
                    settings,
                    declared,
                } => dots_core::report::Diagnostic::from_code(
                    "claude-marketplace-conflict",
                    &[
                        ("marketplace", &marketplace),
                        ("dir", &dir),
                        ("settings", &settings),
                        ("declared", &declared),
                    ],
                ),
                ClaudeWarning::TipNotReached {
                    package,
                    dir,
                    reached,
                    tip,
                    reason,
                } => dots_core::report::Diagnostic::from_code(
                    "claude-plugin-tip-not-reached",
                    &[
                        ("package", &package),
                        ("dir", &dir),
                        ("reached", &reached),
                        ("tip", &tip),
                        ("reason", &reason),
                    ],
                ),
                ClaudeWarning::SettingsRestored { command, file } => {
                    dots_core::report::Diagnostic::from_code(
                        "claude-settings-restored",
                        &[("command", &command), ("file", &file)],
                    )
                }
            }),
    );
    out.extend(
        dots_providers::take_min_rev_unchecked()
            .into_iter()
            .map(|w| {
                dots_core::report::Diagnostic::from_code(
                    "min-rev-unchecked",
                    &[
                        ("package", &w.package),
                        ("min_rev", &w.min_rev),
                        ("reason", &w.reason),
                    ],
                )
            }),
    );
    out
}

/// One batched `installed()` call per provider instance, with the queries that timed out. A
/// hung `check` is not the same as a package that is missing, so it is an error for that
/// package instead of silently planning its install.
pub fn installed_with_problems(registry: &Registry, ctx: &Ctx) -> (InstalledMap, QueryProblems) {
    let mut errors = Vec::new();
    let mut out = InstalledMap::new();
    let ids: Vec<&str> = registry.ids().collect();
    for (i, id) in ids.iter().enumerate() {
        let instances: Vec<_> = registry.instances(id).collect();
        // Per-package instances (script checks) are many cheap commands, shared ones one query.
        let checks = instances.iter().filter(|(pkg, _)| pkg.is_some()).count();
        for (n, (_, p)) in instances.iter().enumerate() {
            dots_ui::phase::note(&if checks > 1 {
                format!("Running {checks} {id} checks ({}/{checks})", n + 1)
            } else {
                format!(
                    "Checking installed packages ({id}, {}/{})",
                    i + 1,
                    ids.len()
                )
            });
            match p.installed(ctx) {
                Ok(m) => out.entry(id.to_string()).or_default().extend(m),
                Err(dots_providers::ProviderError::Coded {
                    code: "query-timeout",
                    message,
                    ..
                }) => {
                    let mut d = dots_core::report::Diagnostic::from_code("query-timeout", &[]);
                    d.message = message;
                    errors.push(d);
                }
                Err(_) => {}
            }
        }
    }
    (out, QueryProblems::take(errors))
}

/// One (provider, package) the resolver, planner or upgrade may ask `offered()` about.
pub struct OfferCandidate {
    pub provider: String,
    pub pkg: String,
    pub spec: dots_providers::Spec,
}

/// Remembered offers, keyed by (provider id, native name).
pub type OfferAnswers = std::collections::BTreeMap<(String, String), Option<String>>;

/// Records what the resolver would ask (answering nothing), so the real, batched lookup can be
/// announced before resolving for real.
#[derive(Default)]
pub struct RecordingOffers {
    asked: std::cell::RefCell<Vec<OfferCandidate>>,
}

impl RecordingOffers {
    pub fn into_candidates(self) -> Vec<OfferCandidate> {
        self.asked.into_inner()
    }
}

impl dots_resolve::OfferSource for RecordingOffers {
    fn offered(
        &self,
        provider: &str,
        pkg: &str,
        _native: &str,
        spec: &dots_providers::Spec,
    ) -> Option<String> {
        self.asked.borrow_mut().push(OfferCandidate {
            provider: provider.to_string(),
            pkg: pkg.to_string(),
            spec: spec.clone(),
        });
        None
    }
}

/// What providers offer, asked live and remembered for the run. Backs constraint-aware
/// provider selection and drift notes; a provider that cannot answer offers nothing (and is
/// then assumed able to deliver).
///
/// Asking costs a provider call (`brew info` is about a second per call), so the callers
/// announce the candidates they will ask about ([`LiveOffers::with_candidates`]). The first
/// miss for a shared provider instance then asks `latest()` once for every announced
/// candidate of that instance. Per-package instances (script, git, custom) are asked per
/// package. If the batch fails, each spec is asked on its own so one bad name does not
/// blank the rest.
pub struct LiveOffers<'a> {
    registry: &'a Registry,
    ctx: &'a Ctx,
    candidates: Vec<OfferCandidate>,
    seen: std::cell::RefCell<OfferAnswers>,
    /// Shared provider ids whose candidates were already fetched.
    fetched: std::cell::RefCell<std::collections::BTreeSet<String>>,
}

impl<'a> LiveOffers<'a> {
    /// Answers remembered by an earlier `LiveOffers` of this run, so nothing is asked twice.
    pub fn seeded(mut self, seen: OfferAnswers) -> Self {
        self.seen = std::cell::RefCell::new(seen);
        self
    }

    /// Everything asked so far, to seed the next `LiveOffers` of the run.
    pub fn answers(&self) -> OfferAnswers {
        self.seen.borrow().clone()
    }

    pub fn with_candidates(
        registry: &'a Registry,
        ctx: &'a Ctx,
        candidates: Vec<OfferCandidate>,
    ) -> Self {
        LiveOffers {
            registry,
            ctx,
            candidates,
            seen: Default::default(),
            fetched: Default::default(),
        }
    }

    /// Ask one provider instance about `specs`, remembering every answer. One `latest()`
    /// call; when it fails, one per spec.
    fn fetch(
        &self,
        provider: &str,
        p: &dyn dots_providers::Provider,
        specs: &[dots_providers::Spec],
    ) {
        dots_ui::phase::note(&format!(
            "Looking up latest versions ({provider}: {} package{})",
            specs.len(),
            if specs.len() == 1 { "" } else { "s" }
        ));
        let mut seen = self.seen.borrow_mut();
        let mut record =
            |spec: &dots_providers::Spec,
             m: &std::collections::BTreeMap<String, dots_providers::Latest>| {
                seen.insert(
                    (provider.to_string(), spec.name.clone()),
                    m.get(&spec.name).map(|l| l.version.clone()),
                );
            };
        match p.latest(self.ctx, specs) {
            Ok(m) => specs.iter().for_each(|sp| record(sp, &m)),
            Err(_) if specs.len() > 1 => {
                for sp in specs {
                    let m = p
                        .latest(self.ctx, std::slice::from_ref(sp))
                        .unwrap_or_default();
                    record(sp, &m);
                }
            }
            Err(_) => specs.iter().for_each(|sp| record(sp, &Default::default())),
        }
    }
}

impl dots_resolve::OfferSource for LiveOffers<'_> {
    fn offered(
        &self,
        provider: &str,
        pkg: &str,
        native: &str,
        spec: &dots_providers::Spec,
    ) -> Option<String> {
        if dots_engine::latest_unknowable(spec) {
            return None;
        }
        self.lookup(provider, pkg, native, spec)
    }
}

impl LiveOffers<'_> {
    /// The marketplace's newest commit of a `github` claude plugin, which `offered` hides from
    /// every comparison: only `dots upgrade` asks for it.
    pub fn offered_tip(
        &self,
        provider: &str,
        pkg: &str,
        native: &str,
        spec: &dots_providers::Spec,
    ) -> Option<String> {
        if !dots_engine::tracks_plugin_tip(spec) {
            return None;
        }
        self.lookup(provider, pkg, native, spec)
    }

    fn lookup(
        &self,
        provider: &str,
        pkg: &str,
        native: &str,
        spec: &dots_providers::Spec,
    ) -> Option<String> {
        let key = (provider.to_string(), native.to_string());
        if let Some(v) = self.seen.borrow().get(&key) {
            return v.clone();
        }
        if let Some(p) = self.registry.get_for(provider, pkg) {
            if self.registry.has_scoped(provider, pkg) {
                self.fetch(provider, p, std::slice::from_ref(spec));
            } else {
                // The shared instance: ask for everything announced in one call (plus this
                // spec, when it was not announced).
                let first = self.fetched.borrow_mut().insert(provider.to_string());
                let mut specs: Vec<dots_providers::Spec> = Vec::new();
                if first {
                    for c in self.candidates.iter().filter(|c| {
                        c.provider == provider
                            && !self.registry.has_scoped(provider, &c.pkg)
                            && !dots_engine::latest_unknowable(&c.spec)
                            && !self
                                .seen
                                .borrow()
                                .contains_key(&(provider.to_string(), c.spec.name.clone()))
                    }) {
                        if !specs.iter().any(|s| s.name == c.spec.name) {
                            specs.push(c.spec.clone());
                        }
                    }
                }
                if !specs.iter().any(|s| s.name == native) {
                    specs.push(spec.clone());
                }
                self.fetch(provider, p, &specs);
            }
        }
        let answer = self.seen.borrow().get(&key).cloned().flatten();
        self.seen.borrow_mut().entry(key).or_insert(answer.clone());
        answer
    }
}

/// What the `outdated` cache last saw, for commands that never touch the network.
pub struct CachedOffers {
    cache: std::collections::BTreeMap<String, crate::inspect::CacheFile>,
}

impl CachedOffers {
    /// `cache_dir` is the provider context's cache directory (`Ctx::cache_dir`).
    pub fn new(cache_dir: &Path) -> Self {
        CachedOffers {
            cache: crate::inspect::LatestCache::at(cache_dir.join("latest")).load_all(),
        }
    }
}

impl dots_resolve::OfferSource for CachedOffers {
    fn offered(
        &self,
        provider: &str,
        _: &str,
        native: &str,
        spec: &dots_providers::Spec,
    ) -> Option<String> {
        if dots_engine::latest_unknowable(spec) {
            return None;
        }
        crate::inspect::cached_latest(&self.cache, provider, native).map(str::to_string)
    }
}

#[cfg(test)]
mod git_offer_tests {
    use super::*;
    use dots_resolve::OfferSource;

    /// Bug 57: a cached latest for the name never becomes an offer for a git-sourced spec.
    #[test]
    fn a_git_spec_is_offered_nothing_from_the_cache() {
        let tmp = tempfile::tempdir().unwrap();
        let latest = tmp.path().join("latest");
        std::fs::create_dir_all(&latest).unwrap();
        std::fs::write(
            latest.join("cargo.json"),
            r#"{"schema":1,"fetched":4102444800,"versions":{"herdr":"9.9.9"}}"#,
        )
        .unwrap();
        let offers = CachedOffers::new(tmp.path());
        let plain = dots_providers::Spec::new("herdr");
        assert_eq!(
            offers.offered("cargo", "herdr", "herdr", &plain).as_deref(),
            Some("9.9.9")
        );
        let mut git = plain.clone();
        git.opts
            .insert("git".into(), "https://github.com/o/herdr".into());
        assert_eq!(offers.offered("cargo", "herdr", "herdr", &git), None);
    }
}

#[cfg(test)]
mod home_tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    /// `--home <scratch>` redirects dots' own paths but provider commands keep the real HOME
    /// (`brew info --installed` missed tapped formulae under a scratch HOME).
    #[test]
    fn sandboxed_home_does_not_change_the_providers_home() {
        let dirs = Dirs::resolve(Some(Path::new("/scratch")), &dots_core::ProcessEnv);
        let env = BTreeMap::from([("HOME".to_string(), "/real".to_string())]);
        let ctx = exec_ctx_from(&dirs, env, false, false, "r1");
        assert_eq!(ctx.env["HOME"], "/real");
        assert_eq!(ctx.home, PathBuf::from("/real"));
        assert!(ctx.log_dir.starts_with("/scratch"), "{:?}", ctx.log_dir);
        assert!(ctx.cache_dir.starts_with("/scratch"));
        // Everything dots owns follows the effective home: venvs and archives (data), the
        // ledgers and backups (state), downloads (cache).
        assert!(ctx.data().starts_with("/scratch"), "{:?}", ctx.data());
        assert!(ctx.state_dir.starts_with("/scratch"));
        // No HOME at all: the sandbox stands in.
        let ctx = exec_ctx_from(&dirs, BTreeMap::new(), false, false, "r1");
        assert_eq!(ctx.env["HOME"], "/scratch");
    }
}

#[cfg(test)]
mod offers_tests {
    use super::*;
    use dots_providers::*;
    use dots_resolve::OfferSource;
    use dots_testkit::FakeProvider;
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    /// Records every `latest()` call's spec names; a batch naming `bad` errors, like
    /// `brew info` with an unknown name.
    struct Counting {
        inner: FakeProvider,
        calls: Arc<Mutex<Vec<Vec<String>>>>,
    }
    impl Provider for Counting {
        fn id(&self) -> &'static str {
            "fake"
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
            self.calls
                .lock()
                .unwrap()
                .push(s.iter().map(|x| x.name.clone()).collect());
            if s.iter().any(|x| x.name == "bad") {
                return Err(ProviderError::Other("unknown".into()));
            }
            self.inner.latest(c, s)
        }
        fn plan(&self, o: &[Op]) -> Result<Vec<Action>> {
            self.inner.plan(o)
        }
        fn exec(&self, c: &Ctx, a: &Action) -> Result<Outcome> {
            self.inner.exec(c, a)
        }
        fn bins(&self, c: &Ctx, i: &BTreeMap<String, Installed>) -> Result<Vec<BinEntry>> {
            self.inner.bins(c, i)
        }
    }

    fn setup() -> (Registry, Arc<Mutex<Vec<Vec<String>>>>) {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let mut reg = Registry::new();
        reg.register(Box::new(Counting {
            inner: FakeProvider::new("fake")
                .with_latest("a", "1")
                .with_latest("b", "2")
                .with_latest("c", "3"),
            calls: calls.clone(),
        }));
        (reg, calls)
    }

    fn cand(n: &str) -> OfferCandidate {
        OfferCandidate {
            provider: "fake".into(),
            pkg: n.into(),
            spec: Spec::new(n),
        }
    }

    fn ctx() -> Ctx {
        let dirs = Dirs::resolve(Some(Path::new("/scratch")), &dots_core::ProcessEnv);
        exec_ctx_from(&dirs, BTreeMap::new(), false, false, "r1")
    }

    #[test]
    fn announced_candidates_are_asked_in_one_call() {
        let (reg, calls) = setup();
        let ctx = ctx();
        let offers = LiveOffers::with_candidates(&reg, &ctx, vec![cand("a"), cand("b"), cand("c")]);
        for n in ["a", "b", "c", "a"] {
            let v = offers.offered("fake", n, n, &Spec::new(n));
            assert_eq!(
                v.as_deref(),
                Some(match n {
                    "a" => "1",
                    "b" => "2",
                    _ => "3",
                })
            );
        }
        assert_eq!(offers.offered("fake", "zz", "zz", &Spec::new("zz")), None);
        let calls = calls.lock().unwrap();
        assert_eq!(calls[0], ["a", "b", "c"]);
        assert_eq!(
            calls.len(),
            2,
            "one batch, then one for the unannounced name"
        );
    }

    #[test]
    fn failing_batch_falls_back_per_spec() {
        let (reg, calls) = setup();
        let ctx = ctx();
        let offers =
            LiveOffers::with_candidates(&reg, &ctx, vec![cand("a"), cand("bad"), cand("c")]);
        assert_eq!(
            offers.offered("fake", "a", "a", &Spec::new("a")).as_deref(),
            Some("1")
        );
        assert_eq!(
            offers.offered("fake", "bad", "bad", &Spec::new("bad")),
            None
        );
        assert_eq!(
            offers.offered("fake", "c", "c", &Spec::new("c")).as_deref(),
            Some("3")
        );
        // The batch, then one call per spec.
        assert_eq!(calls.lock().unwrap().len(), 4);
    }

    #[test]
    fn offline_offers_nothing() {
        let dirs = Dirs::resolve(Some(Path::new("/scratch")), &dots_core::ProcessEnv);
        let ctx = exec_ctx_from(&dirs, BTreeMap::new(), true, false, "r1");
        let reg = {
            let mut r = Registry::new();
            r.register(Box::new(dots_providers::brew::BrewProvider::new()));
            r
        };
        let offers = LiveOffers::with_candidates(&reg, &ctx, vec![cand("a")]);
        assert_eq!(offers.offered("brew", "a", "a", &Spec::new("a")), None);
    }
}

#[cfg(test)]
mod claude_plugin_options_tests {
    use std::collections::BTreeMap;

    use serde_json::{Value, json};

    use super::claude_plugin_options;

    fn table(v: Value) -> BTreeMap<String, Value> {
        BTreeMap::from([("claude-plugin".to_string(), v)])
    }

    #[test]
    fn machine_values_replace_the_repos_per_key() {
        let repo = table(json!({ "config_dirs": ["~/a"], "discover": true }));
        let none = BTreeMap::new();
        let o = claude_plugin_options(&repo, &none);
        assert_eq!(
            (o.config_dirs.as_slice(), o.discover),
            (&["~/a".to_string()][..], true)
        );
        // The machine sets only `discover`: the repo's dirs stay.
        let o = claude_plugin_options(&repo, &table(json!({ "discover": false })));
        assert_eq!(
            (o.config_dirs.as_slice(), o.discover),
            (&["~/a".to_string()][..], false)
        );
        // The machine sets dirs: they replace the repo's list, `discover` stays.
        let o = claude_plugin_options(&repo, &table(json!({ "config_dirs": ["~/b", "~/c"] })));
        assert_eq!(o.config_dirs, ["~/b", "~/c"]);
        assert!(o.discover);
        // The repo sets nothing: the machine's values alone.
        let o = claude_plugin_options(
            &none,
            &table(json!({ "discover": false, "config_dirs": ["~/only"] })),
        );
        assert_eq!(
            (o.config_dirs.as_slice(), o.discover),
            (&["~/only".to_string()][..], false)
        );
    }
}
