//! The `claude-plugin` provider: Claude Code plugins, in every Claude config dir of the machine
//! (change `add-claude-plugin-provider`).
//!
//! This file holds the read side: config dir discovery, the per-dir state read from the
//! `claude` CLI and the config dir's files, source normalization and the comparison with what a
//! package declares. The mutating actions come with the provider's `exec`.
//!
//! * A package's native name is the Claude plugin id `<plugin>@<marketplace>` ([`native_name`]);
//!   a spec with a plain name uses it as the `plugin`.
//! * Spec opts read: `plugin` (default: the name), `marketplace`, `source_kind` (`github` |
//!   `directory`), `source` (the `owner/repo` or the raw path), `ref`, `enabled` (default
//!   `true`).
//! * `installed()` is the plugin ids installed (scope `user`) in EVERY config dir. The spec-aware
//!   half of "installed" (the marketplace registered from the declared source, the
//!   `enabledPlugins` entry equal to `enabled`) is [`Provider::stale_reason`], which makes the
//!   plan show an upgrade with the reason.
//! * Per dir the state is two `claude` calls (`plugin marketplace list --json`,
//!   `plugin list --json`, run with `CLAUDE_CONFIG_DIR=<dir>`) and two files
//!   (`plugins/installed_plugins.json` for commits, `settings.json` for the enable entries and
//!   the declared marketplaces). It is read once per dir per process; anything that changes
//!   a config dir calls [`forget_state`].

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use dots_facts::Facts;
use serde_json::Value;

use crate::ancestry::{Containment, contains_via, mirror, on_remote_via, stale_reason, unchecked};
use crate::cargo::{command_env, native};
use crate::{
    Action, Availability, BinEntry, Caps, Cmd, Ctx, Installed, Latest, Op, OpKind, Outcome,
    Provider, ProviderError, Result, Spec, Support,
};

/// The binary's name on this platform.
fn bin_file_name(windows: bool) -> &'static str {
    if windows { "claude.exe" } else { "claude" }
}

// ---------------------------------------------------------------------------------------------
// Config dir discovery
// ---------------------------------------------------------------------------------------------

/// The platform whose cswap layout applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Mac,
    Linux,
    Windows,
}

impl Os {
    pub fn current() -> Os {
        if cfg!(windows) {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::Mac
        } else {
            Os::Linux
        }
    }
}

/// `dots.toml` `[provider.claude-plugin]` (machine config overrides): extra dirs and the switch
/// that turns discovery off.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigDirOptions {
    /// Paths or globs (`*`, `?` within one path component), `~` expanded; only existing dirs.
    pub config_dirs: Vec<String>,
    /// `false`: `config_dirs` alone.
    pub discover: bool,
}

impl Default for ConfigDirOptions {
    fn default() -> Self {
        ConfigDirOptions {
            config_dirs: Vec::new(),
            discover: true,
        }
    }
}

/// The directories cswap keeps its profiles under, as cswap finds them (`claude_swap/paths.py`
/// `get_backup_root`): `~/.claude-swap-backup` on macOS and Windows; on Linux
/// `$XDG_DATA_HOME/claude-swap` (an absolute value only, default `~/.local/share/claude-swap`)
/// then the legacy `~/.claude-swap-backup`.
pub fn cswap_roots(home: &Path, env: &BTreeMap<String, String>, os: Os) -> Vec<PathBuf> {
    let legacy = home.join(".claude-swap-backup");
    match os {
        Os::Mac | Os::Windows => vec![legacy],
        Os::Linux => {
            let xdg = env
                .get("XDG_DATA_HOME")
                .map(Path::new)
                .filter(|p| p.is_absolute());
            let primary = match xdg {
                Some(x) => x.join("claude-swap"),
                None => home.join(".local/share/claude-swap"),
            };
            vec![primary, legacy]
        }
    }
}

/// `~`, `~/x` against `home`.
pub fn expand_tilde(p: &str, home: &Path) -> PathBuf {
    if p == "~" {
        return home.to_path_buf();
    }
    match p.strip_prefix("~/").or_else(|| p.strip_prefix("~\\")) {
        Some(rest) => home.join(rest),
        None => PathBuf::from(p),
    }
}

/// `p` as the file system knows it (links resolved), else as it is. On Windows without the
/// `\\?\` prefix `canonicalize` adds.
fn canon(p: &Path) -> PathBuf {
    match std::fs::canonicalize(p) {
        Ok(c) => {
            let s = c.to_string_lossy();
            match s.strip_prefix(r"\\?\") {
                Some(rest) if !rest.starts_with("UNC") => PathBuf::from(rest),
                _ => c,
            }
        }
        Err(_) => native(p),
    }
}

fn wildcard_match(pat: &[char], text: &[char]) -> bool {
    match pat.split_first() {
        None => text.is_empty(),
        Some(('*', rest)) => (0..=text.len()).any(|i| wildcard_match(rest, &text[i..])),
        Some(('?', rest)) => !text.is_empty() && wildcard_match(rest, &text[1..]),
        Some((c, rest)) => text.first() == Some(c) && wildcard_match(rest, &text[1..]),
    }
}

/// The existing directories a path or glob names, sorted. A component with `*` or `?` matches
/// the entries of its parent (hidden ones too); the other components are taken as they are.
fn expand_glob(pattern: &Path) -> Vec<PathBuf> {
    let mut current: Vec<PathBuf> = vec![PathBuf::new()];
    for comp in pattern.components() {
        let name = comp.as_os_str().to_string_lossy().into_owned();
        let wild = matches!(comp, std::path::Component::Normal(_))
            && (name.contains('*') || name.contains('?'));
        let mut next = Vec::new();
        for base in &current {
            if wild {
                let pat: Vec<char> = name.chars().collect();
                if let Ok(rd) = std::fs::read_dir(base) {
                    for e in rd.flatten() {
                        let n: Vec<char> = e.file_name().to_string_lossy().chars().collect();
                        if wildcard_match(&pat, &n) {
                            next.push(base.join(e.file_name()));
                        }
                    }
                }
            } else {
                next.push(base.join(comp.as_os_str()));
            }
        }
        current = next;
    }
    let mut out: Vec<PathBuf> = current.into_iter().filter(|p| p.is_dir()).collect();
    out.sort();
    out
}

/// Every Claude config dir to act on: `~/.claude`, `$CLAUDE_CONFIG_DIR` (when set), every
/// directory under `<cswap root>/sessions/`, then `opts.config_dirs`, de-duplicated by
/// canonical path (the first spelling wins). With `discover = false` only `config_dirs`.
/// `home`, `env` and `os` are injected so every layout can be tested anywhere.
pub fn discover_config_dirs(
    home: &Path,
    env: &BTreeMap<String, String>,
    os: Os,
    opts: &ConfigDirOptions,
) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    if opts.discover {
        found.push(home.join(".claude"));
        if let Some(d) = env.get("CLAUDE_CONFIG_DIR").filter(|d| !d.is_empty()) {
            found.push(expand_tilde(d, home));
        }
        for root in cswap_roots(home, env, os) {
            let Ok(rd) = std::fs::read_dir(root.join("sessions")) else {
                continue;
            };
            let mut profiles: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect();
            profiles.sort();
            found.extend(profiles);
        }
    }
    for pat in &opts.config_dirs {
        found.extend(expand_glob(&expand_tilde(pat, home)));
    }
    let mut seen = Vec::<PathBuf>::new();
    let mut out = Vec::new();
    for d in found {
        let key = canon(&d);
        if !seen.contains(&key) {
            seen.push(key);
            out.push(native(&d));
        }
    }
    out
}

/// `dir` for messages: under `home` as `~/...`.
pub fn display_dir(home: &Path, dir: &Path) -> String {
    match dir.strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
        Ok(rest) => {
            let parts: Vec<String> = rest
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            format!("~/{}", parts.join("/"))
        }
        Err(_) => dir.to_string_lossy().into_owned(),
    }
}

// ---------------------------------------------------------------------------------------------
// Sources
// ---------------------------------------------------------------------------------------------

/// A marketplace source, normalized so spellings compare equal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// `github:<owner/repo>[@ref]`
    Github {
        repo: String,
        git_ref: Option<String>,
    },
    /// `directory:<canonical path>`
    Directory(String),
    /// A kind this module does not model (`git` urls): `<kind>:<value>`, compared as text.
    Other(String),
}

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Source::Github {
                repo,
                git_ref: None,
            } => write!(f, "github:{repo}"),
            Source::Github {
                repo,
                git_ref: Some(r),
            } => write!(f, "github:{repo}@{r}"),
            Source::Directory(p) => write!(f, "directory:{p}"),
            Source::Other(s) => f.write_str(s),
        }
    }
}

impl Source {
    /// A declared source: `kind` is `github` or `directory`, `value` the repo or raw path
    /// (`~` expanded, links resolved).
    pub fn declared(
        kind: &str,
        value: &str,
        git_ref: Option<&str>,
        home: &Path,
    ) -> std::result::Result<Source, String> {
        match kind {
            "github" => Ok(Source::Github {
                repo: value.trim().to_string(),
                git_ref: git_ref.filter(|r| !r.is_empty()).map(str::to_string),
            }),
            "directory" => Ok(Source::Directory(
                canon(&expand_tilde(value.trim(), home))
                    .to_string_lossy()
                    .into_owned(),
            )),
            other => Err(format!("unknown source kind `{other}`")),
        }
    }

    /// A source as Claude writes it: `{ "source": "github", "repo": "o/r" }`,
    /// `{ "source": "directory", "path": "..." }`, `{ "source": "git", "url": "..." }`.
    pub fn from_json(v: &Value, home: &Path) -> Option<Source> {
        let kind = v.get("source")?.as_str()?;
        let text = |k: &str| v.get(k).and_then(Value::as_str);
        match kind {
            "github" => Source::declared("github", text("repo")?, text("ref"), home).ok(),
            "directory" => Source::declared("directory", text("path")?, None, home).ok(),
            other => {
                let val = text("url")
                    .or_else(|| text("repo"))
                    .or_else(|| text("path"))?;
                Some(Source::Other(format!("{other}:{val}")))
            }
        }
    }

    /// Does a registration (`self`) satisfy the declared source? Repos compare without case and
    /// refs exactly (no ref equals no ref): the CLI reports the ref of a `owner/repo#ref`
    /// registration, so a registration without one is another source than a declared ref.
    pub fn satisfies(&self, declared: &Source) -> bool {
        match (self, declared) {
            (
                Source::Github {
                    repo: a,
                    git_ref: ra,
                },
                Source::Github {
                    repo: b,
                    git_ref: rb,
                },
            ) => a.eq_ignore_ascii_case(b) && ra == rb,
            _ => self == declared,
        }
    }
}

/// What a package declares, read from its [`Spec`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    pub plugin: String,
    pub marketplace: String,
    pub source: Source,
    pub enabled: bool,
}

/// The package's native name: the Claude plugin id.
pub fn native_name(plugin: &str, marketplace: &str) -> String {
    format!("{plugin}@{marketplace}")
}

impl Wanted {
    pub fn id(&self) -> String {
        native_name(&self.plugin, &self.marketplace)
    }

    pub fn from_spec(spec: &Spec, home: &Path) -> std::result::Result<Wanted, String> {
        let (name_plugin, name_market) = match spec.name.split_once('@') {
            Some((p, m)) => (p.to_string(), Some(m.to_string())),
            None => (spec.name.clone(), None),
        };
        let plugin = spec.get("plugin").map_or(name_plugin, str::to_string);
        let marketplace = spec
            .get("marketplace")
            .map(str::to_string)
            .or(name_market)
            .ok_or_else(|| format!("{}: `marketplace` is not set", spec.name))?;
        let kind = spec
            .get("source_kind")
            .ok_or_else(|| format!("{}: `source` is not set", spec.name))?;
        let value = spec
            .get("source")
            .ok_or_else(|| format!("{}: `source` is not set", spec.name))?;
        let source = Source::declared(kind, value, spec.get("ref"), home)?;
        Ok(Wanted {
            plugin,
            marketplace,
            source,
            enabled: spec.flag("enabled", true),
        })
    }
}

// ---------------------------------------------------------------------------------------------
// Per-dir state
// ---------------------------------------------------------------------------------------------

/// One installed plugin (scope `user`) of a config dir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginRec {
    pub version: String,
    /// `gitCommitSha` of `plugins/installed_plugins.json`, when the registry has one.
    pub commit: Option<String>,
}

/// Everything read about one config dir.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DirState {
    pub dir: PathBuf,
    /// Registered marketplaces by name, with the source they are registered from.
    pub marketplaces: BTreeMap<String, Source>,
    /// User-scope plugins by id.
    pub plugins: BTreeMap<String, PluginRec>,
    /// `enabledPlugins` of `settings.json`.
    pub enabled: BTreeMap<String, bool>,
    /// `extraKnownMarketplaces` of `settings.json`, by name.
    pub declared: BTreeMap<String, Source>,
}

fn bad(what: &str, dir: &Path, why: impl fmt::Display) -> ProviderError {
    ProviderError::Other(format!(
        "cannot read the Claude plugin state of {what} in {}: {why}",
        dir.display()
    ))
}

/// `claude plugin marketplace list --json`.
pub fn parse_marketplaces(
    json: &str,
    home: &Path,
) -> std::result::Result<BTreeMap<String, Source>, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let arr = v.as_array().ok_or("not a list")?;
    let mut out = BTreeMap::new();
    for e in arr {
        let name = e
            .get("name")
            .and_then(Value::as_str)
            .ok_or("an entry has no name")?;
        let src = Source::from_json(e, home).ok_or_else(|| format!("{name}: unknown source"))?;
        out.insert(name.to_string(), src);
    }
    Ok(out)
}

/// `claude plugin list --json`: the user-scope entries (`scope` absent counts as user).
pub fn parse_plugins(json: &str) -> std::result::Result<BTreeMap<String, PluginRec>, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let arr = v.as_array().ok_or("not a list")?;
    let mut out = BTreeMap::new();
    for e in arr {
        let id = e
            .get("id")
            .and_then(Value::as_str)
            .ok_or("an entry has no id")?;
        if e.get("scope").and_then(Value::as_str).unwrap_or("user") != "user" {
            continue;
        }
        out.insert(
            id.to_string(),
            PluginRec {
                version: e
                    .get("version")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                commit: None,
            },
        );
    }
    Ok(out)
}

/// `plugins/installed_plugins.json`: the commit of each id's user-scope record.
pub fn parse_commits(json: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Ok(v) = serde_json::from_str::<Value>(json) else {
        return out;
    };
    let Some(plugins) = v.get("plugins").and_then(Value::as_object) else {
        return out;
    };
    for (id, recs) in plugins {
        let Some(recs) = recs.as_array() else {
            continue;
        };
        let user = recs
            .iter()
            .find(|r| r.get("scope").and_then(Value::as_str).unwrap_or("user") == "user");
        if let Some(sha) = user
            .and_then(|r| r.get("gitCommitSha"))
            .and_then(Value::as_str)
        {
            out.insert(id.clone(), sha.to_string());
        }
    }
    out
}

type Declared = (BTreeMap<String, bool>, BTreeMap<String, Source>);

/// `settings.json`: `enabledPlugins` and `extraKnownMarketplaces`.
pub fn parse_settings(json: &str, home: &Path) -> std::result::Result<Declared, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let mut enabled = BTreeMap::new();
    if let Some(o) = v.get("enabledPlugins").and_then(Value::as_object) {
        for (k, b) in o {
            if let Some(b) = b.as_bool() {
                enabled.insert(k.clone(), b);
            }
        }
    }
    let mut declared = BTreeMap::new();
    if let Some(o) = v.get("extraKnownMarketplaces").and_then(Value::as_object) {
        for (k, m) in o {
            if let Some(s) = m.get("source").and_then(|s| Source::from_json(s, home)) {
                declared.insert(k.clone(), s);
            }
        }
    }
    Ok((enabled, declared))
}

type StateCache = HashMap<PathBuf, Arc<DirState>>;
static STATE: Mutex<Option<StateCache>> = Mutex::new(None);

/// Drop the per-dir state read so far: the next read asks again. Everything that changes a
/// config dir (an `exec`, the enable writer) calls this.
pub fn forget_state() {
    if let Ok(mut g) = STATE.lock() {
        *g = None;
    }
    if let Ok(mut g) = PLUGINS.lock() {
        *g = None;
    }
}

type Plugins = Arc<BTreeMap<String, PluginRec>>;
static PLUGINS: Mutex<Option<HashMap<PathBuf, Plugins>>> = Mutex::new(None);

/// The user-scope plugins of `dir` (one `claude plugin list --json` and the registry's
/// commits), cached like the state: `installed()` needs only this half.
fn plugins_of(ctx: &Ctx, bin: &Path, dir: &Path) -> Result<Plugins> {
    if let Ok(g) = PLUGINS.lock()
        && let Some(p) = g.as_ref().and_then(|c| c.get(dir))
    {
        return Ok(p.clone());
    }
    let mut plugins = parse_plugins(&claude_json(ctx, bin, dir, &["plugin", "list", "--json"])?)
        .map_err(|e| bad("`claude plugin list --json`", dir, e))?;
    if let Ok(text) = std::fs::read_to_string(dir.join("plugins/installed_plugins.json")) {
        for (id, sha) in parse_commits(&text) {
            if let Some(p) = plugins.get_mut(&id) {
                p.commit = Some(sha);
            }
        }
    }
    let plugins = Arc::new(plugins);
    if let Ok(mut g) = PLUGINS.lock() {
        g.get_or_insert_with(HashMap::new)
            .insert(dir.to_path_buf(), plugins.clone());
    }
    Ok(plugins)
}

fn claude_json(ctx: &Ctx, bin: &Path, dir: &Path, args: &[&str]) -> Result<String> {
    let cmd = Cmd::new(bin)
        .args(args.iter().copied())
        .envs(&command_env(ctx, None))
        .env("CLAUDE_CONFIG_DIR", dir.to_string_lossy())
        .timeout(Some(ctx.query_timeout))
        .cacheable();
    let what = format!("`claude {}`", args.join(" "));
    let out = ctx.runner.run(&cmd)?;
    if out.timed_out {
        return Err(bad(&what, dir, "timed out"));
    }
    if !out.success() {
        let first = out.stderr.lines().next().unwrap_or("");
        return Err(bad(
            &what,
            dir,
            format!("exit status {}: {first}", out.status),
        ));
    }
    Ok(out.stdout)
}

/// The state of `dir`, from the cache or read now (two `claude` calls, two files).
pub fn dir_state(ctx: &Ctx, bin: &Path, dir: &Path) -> Result<Arc<DirState>> {
    if let Ok(g) = STATE.lock()
        && let Some(s) = g.as_ref().and_then(|c| c.get(dir))
    {
        return Ok(s.clone());
    }
    let marketplaces = parse_marketplaces(
        &claude_json(ctx, bin, dir, &["plugin", "marketplace", "list", "--json"])?,
        &ctx.home,
    )
    .map_err(|e| bad("`claude plugin marketplace list --json`", dir, e))?;
    let plugins = plugins_of(ctx, bin, dir)?;
    let (enabled, declared) = match std::fs::read_to_string(dir.join("settings.json")) {
        Ok(text) => parse_settings(&text, &ctx.home).map_err(|e| bad("settings.json", dir, e))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Default::default(),
        Err(e) => return Err(bad("settings.json", dir, e)),
    };
    let state = Arc::new(DirState {
        dir: dir.to_path_buf(),
        marketplaces,
        plugins: (*plugins).clone(),
        enabled,
        declared,
    });
    if let Ok(mut g) = STATE.lock() {
        g.get_or_insert_with(HashMap::new)
            .insert(dir.to_path_buf(), state.clone());
    }
    Ok(state)
}

// ---------------------------------------------------------------------------------------------
// Warnings
// ---------------------------------------------------------------------------------------------

/// A problem the plan warns about, recorded while reading state and collected by the command
/// that planned (`dots-cli` `take_query_warnings`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClaudeWarning {
    /// `claude-marketplace-conflict`: a config dir's user settings declare the package's
    /// marketplace from another source, so Claude drops the marketplace.
    MarketplaceConflict {
        marketplace: String,
        /// The dir, displayed with `~`.
        dir: String,
        /// The source `extraKnownMarketplaces` declares.
        settings: String,
        /// The source the package declares.
        declared: String,
    },
    /// `claude-settings-restored`: a `claude` command changed a user settings file, and dots
    /// wrote the previous content back.
    SettingsRestored {
        /// The command, as typed.
        command: String,
        /// The file that was restored (the link's target), displayed with `~`.
        file: String,
    },
    /// `claude-plugin-tip-not-reached`: `dots upgrade` could not bring a config dir to the
    /// marketplace's newest commit (the marketplace has not fetched it yet, or could not be
    /// refreshed).
    TipNotReached {
        package: String,
        /// The dir, displayed with `~`.
        dir: String,
        /// The commit the dir is at (7 characters).
        reached: String,
        /// The commit `dots upgrade` was after (7 characters).
        tip: String,
        reason: String,
    },
}

static WARNINGS: Mutex<Vec<ClaudeWarning>> = Mutex::new(Vec::new());

pub(crate) fn record_warning(w: ClaudeWarning) {
    if let Ok(mut v) = WARNINGS.lock()
        && !v.contains(&w)
    {
        v.push(w);
    }
}

/// Take the [`ClaudeWarning`]s recorded since the last call.
pub fn take_claude_warnings() -> Vec<ClaudeWarning> {
    WARNINGS
        .lock()
        .map(|mut v| std::mem::take(&mut *v))
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------------------------
// Evaluation: what a package declares against the dirs
// ---------------------------------------------------------------------------------------------

/// How a dir's registration of the marketplace compares with the declared source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Registration {
    Matches,
    Missing,
    /// Registered from this source.
    Other(Source),
}

/// One dir against one package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirEval {
    pub dir: PathBuf,
    pub plugin_installed: bool,
    pub registration: Registration,
    /// The `enabledPlugins` entry equals the declared `enabled`.
    pub enable_ok: bool,
    /// The settings' `extraKnownMarketplaces` source for the marketplace, when it is another
    /// one than the package's.
    pub conflict: Option<Source>,
    /// Why the installed commit does not contain the package's `min_rev` (`built <c> is older
    /// than min_rev <m>`), set by [`check_min_rev`]; `None` when it does or is unknown.
    pub behind: Option<String>,
}

impl DirEval {
    pub fn clean(&self) -> bool {
        self.plugin_installed
            && self.registration == Registration::Matches
            && self.enable_ok
            && self.behind.is_none()
    }
}

/// `wanted` against each dir's state.
pub fn evaluate(states: &[Arc<DirState>], wanted: &Wanted) -> Vec<DirEval> {
    let id = wanted.id();
    states
        .iter()
        .map(|s| DirEval {
            dir: s.dir.clone(),
            plugin_installed: s.plugins.contains_key(&id),
            registration: match s.marketplaces.get(&wanted.marketplace) {
                None => Registration::Missing,
                Some(r) if r.satisfies(&wanted.source) => Registration::Matches,
                Some(r) => Registration::Other(r.clone()),
            },
            enable_ok: s.enabled.get(&id) == Some(&wanted.enabled),
            conflict: s
                .declared
                .get(&wanted.marketplace)
                .filter(|d| !d.satisfies(&wanted.source))
                .cloned(),
            behind: None,
        })
        .collect()
}

/// The reasons the package is stale, one per deviation, naming dirs with `~`.
pub fn reasons(evals: &[DirEval], wanted: &Wanted, home: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for e in evals {
        let d = display_dir(home, &e.dir);
        match &e.registration {
            Registration::Matches => {}
            Registration::Missing => out.push(format!(
                "marketplace {} is not registered in {d}",
                wanted.marketplace
            )),
            Registration::Other(r) => out.push(format!(
                "marketplace {} is registered from {r} in {d}, repo wants {}",
                wanted.marketplace, wanted.source
            )),
        }
        if !e.plugin_installed {
            out.push(format!("{} is not installed in {d}", wanted.id()));
        }
        if let Some(b) = &e.behind {
            out.push(format!("{b} ({d})"));
        }
        if !e.enable_ok {
            out.push(if wanted.enabled {
                format!("not enabled in {d}")
            } else {
                format!("enabled in {d}, repo disables it")
            });
        }
    }
    out
}

/// Where the `github` repo of a plugin source is fetched from: `https://github.com/<repo>`.
/// `DOTS_GITHUB_URL` in the environment replaces the `https://github.com` part (tests point it
/// at a local directory holding `<owner>/<repo>`).
fn github_url(ctx: &Ctx, repo: &str) -> String {
    let base = ctx
        .env
        .get("DOTS_GITHUB_URL")
        .filter(|b| !b.is_empty())
        .map_or("https://github.com", String::as_str);
    format!("{}/{repo}", base.trim_end_matches('/'))
}

/// Does `commit` contain `min_rev`, asked of the mirror of the `github` repo?
fn repo_containment(ctx: &Ctx, repo: &str, min_rev: &str, commit: &str) -> Containment {
    let url = github_url(ctx, repo);
    match mirror(ctx, &url) {
        Ok(dir) => contains_via(ctx, &dir, Some(&url), min_rev, commit),
        Err(e) => Containment::Unknown(e.to_string()),
    }
}

/// For each dir of `evals` that has the plugin installed from the declared `github` source:
/// `Some((commit, containment))` when `spec` declares `min_rev`. A dir whose registry records no
/// commit is unknown (a warning).
fn min_rev_per_dir(
    ctx: &Ctx,
    spec: &Spec,
    wanted: &Wanted,
    states: &[Arc<DirState>],
    evals: &[DirEval],
) -> Vec<Option<(String, Containment)>> {
    let (Some(m), Source::Github { repo, .. }) = (spec.get("min_rev"), &wanted.source) else {
        return evals.iter().map(|_| None).collect();
    };
    let id = wanted.id();
    evals
        .iter()
        .zip(states)
        .map(|(e, s)| {
            if !e.plugin_installed || e.registration != Registration::Matches {
                return None;
            }
            match s.plugins.get(&id).and_then(|p| p.commit.clone()) {
                Some(c) => {
                    let k = repo_containment(ctx, repo, m, &c);
                    Some((c, k))
                }
                None => {
                    unchecked(
                        &spec.name,
                        m,
                        format!(
                            "the registry of {} records no commit for {id}",
                            display_dir(&ctx.home, &s.dir)
                        ),
                    );
                    None
                }
            }
        })
        .collect()
}

/// `min-rev-not-reached`: the plugin of `dir` still does not contain `min_rev` after the update.
fn min_rev_not_reached(
    ctx: &Ctx,
    spec: &Spec,
    dir: &Path,
    reached: &str,
    min_rev: &str,
) -> ProviderError {
    let short = |s: &str| s[..s.len().min(7)].to_string();
    ProviderError::Coded {
        code: "min-rev-not-reached",
        message: format!(
            "{}: reached {} in {}, which does not contain min_rev {}",
            spec.name,
            short(reached),
            display_dir(&ctx.home, dir),
            short(min_rev)
        ),
        log: None,
    }
}

/// Fill [`DirEval::behind`] from the registry commits and the ancestry of `min_rev`.
fn check_min_rev(
    ctx: &Ctx,
    spec: &Spec,
    wanted: &Wanted,
    states: &[Arc<DirState>],
    evals: &mut [DirEval],
) {
    let Some(m) = spec.get("min_rev") else {
        return;
    };
    let per = min_rev_per_dir(ctx, spec, wanted, states, evals);
    for (e, p) in evals.iter_mut().zip(per) {
        if let Some((commit, c)) = p {
            e.behind = stale_reason(&spec.name, m, &commit, c);
        }
    }
}

/// The spec option `dots upgrade` sets on the op of a plugin it moves: the commit the
/// marketplace offers (`git ls-remote`). Never set by `apply`.
pub const UPGRADE_TO: &str = "upgrade_to";

/// Does this dir have the plugin from the declared source at a commit other than `tip`?
fn behind_tip(e: &DirEval, s: &DirState, id: &str, tip: &str) -> bool {
    e.plugin_installed
        && e.registration == Registration::Matches
        && s.plugins
            .get(id)
            .and_then(|p| p.commit.as_deref())
            .is_none_or(|c| commits_differ(c, tip))
}

/// How [`ClaudePluginProvider::move_to_tip`] ended.
enum Moved {
    Done,
    /// `plugin marketplace update` failed: the dir was not moved.
    Unrefreshed,
    Failed,
}

/// Do two commit ids (full or abbreviated, at least 7 characters) name different commits?
fn commits_differ(a: &str, b: &str) -> bool {
    let n = a.len().min(b.len());
    n >= 7 && !a[..n].eq_ignore_ascii_case(&b[..n])
}

fn tip_not_reached(ctx: &Ctx, spec: &Spec, dir: &Path, reached: &str, tip: &str, why: String) {
    let short = |s: &str| s[..s.len().min(7)].to_string();
    record_warning(ClaudeWarning::TipNotReached {
        package: spec.name.clone(),
        dir: display_dir(&ctx.home, dir),
        reached: short(reached),
        tip: short(tip),
        reason: why,
    });
}

fn record_conflicts(evals: &[DirEval], wanted: &Wanted, home: &Path) {
    for e in evals {
        if let Some(c) = &e.conflict {
            record_warning(ClaudeWarning::MarketplaceConflict {
                marketplace: wanted.marketplace.clone(),
                dir: display_dir(home, &e.dir),
                settings: c.to_string(),
                declared: wanted.source.to_string(),
            });
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The provider
// ---------------------------------------------------------------------------------------------

/// Find `claude`: `~/.local/bin/claude`, then `PATH`.
pub fn find_claude(home: &Path, env: &BTreeMap<String, String>, windows: bool) -> Option<PathBuf> {
    let name = bin_file_name(windows);
    let local = home.join(".local/bin").join(name);
    if local.is_file() {
        return Some(native(&local));
    }
    let path = env.get("PATH")?;
    std::env::split_paths(path)
        .map(|d| d.join(name))
        .find(|p| p.is_file())
        .map(|p| native(&p))
}

#[derive(Debug, Clone)]
pub struct ClaudePluginProvider {
    opts: ConfigDirOptions,
    /// `claude`, when found by [`ClaudePluginProvider::for_ctx`]: the program a planned
    /// command starts.
    bin: Option<PathBuf>,
}

impl Default for ClaudePluginProvider {
    fn default() -> Self {
        Self::new(ConfigDirOptions::default())
    }
}

impl ClaudePluginProvider {
    pub fn new(opts: ConfigDirOptions) -> Self {
        ClaudePluginProvider { opts, bin: None }
    }

    /// `opts` come from `dots.toml`; `claude` is found from the context.
    pub fn for_ctx(ctx: &Ctx, opts: ConfigDirOptions) -> Self {
        let mut p = Self::new(opts);
        p.bin = p.resolved(ctx);
        p
    }

    /// The config dirs of this machine.
    pub fn config_dirs(&self, ctx: &Ctx) -> Vec<PathBuf> {
        discover_config_dirs(&ctx.home, &ctx.env, Os::current(), &self.opts)
    }

    fn resolved(&self, ctx: &Ctx) -> Option<PathBuf> {
        find_claude(&ctx.home, &ctx.env, cfg!(windows))
    }

    fn states(&self, ctx: &Ctx, bin: &Path) -> Result<Vec<Arc<DirState>>> {
        self.config_dirs(ctx)
            .iter()
            .map(|d| dir_state(ctx, bin, d))
            .collect()
    }

    /// `spec` against every dir, or `None` when `claude` or the spec cannot be read.
    fn evaluation(&self, ctx: &Ctx, spec: &Spec) -> Option<(Wanted, Vec<DirEval>)> {
        let wanted = Wanted::from_spec(spec, &ctx.home).ok()?;
        let bin = self.resolved(ctx)?;
        let states = self.states(ctx, &bin).ok()?;
        let mut evals = evaluate(&states, &wanted);
        check_min_rev(ctx, spec, &wanted, &states, &mut evals);
        record_conflicts(&evals, &wanted, &ctx.home);
        Some((wanted, evals))
    }

    fn availability_of(found: Option<PathBuf>) -> Availability {
        match found {
            Some(bin_path) => Availability::Ready { bin_path },
            None => Availability::Bootstrap {
                pkg: "claude-code".into(),
            },
        }
    }
}

/// The option a planned `Remove` carries: `false` when no remaining package declares the
/// marketplace, so the registration goes with the last plugin. Absent (`plan` without the wanted
/// set) keeps it.
const KEEP_MARKETPLACE: &str = "marketplace_keep";

/// `(plugin, marketplace)` a spec names; the marketplace is `None` for a bare name.
fn plugin_ref(spec: &Spec) -> (String, Option<String>) {
    let (plugin, market) = match spec.name.split_once('@') {
        Some((p, m)) => (p.to_string(), Some(m.to_string())),
        None => (spec.name.clone(), None),
    };
    (
        spec.get("plugin").map_or(plugin, str::to_string),
        spec.get("marketplace").map(str::to_string).or(market),
    )
}

/// The id `claude plugin install` takes.
fn id_of(spec: &Spec) -> String {
    match plugin_ref(spec) {
        (p, Some(m)) => native_name(&p, &m),
        (p, None) => p,
    }
}

/// dots' scratch directory: the cwd of every `marketplace add` / `remove`, so declarations
/// made with `--scope local` land in its `.claude/settings.local.json` and a later `remove`
/// finds them again.
pub fn scope_dir(ctx: &Ctx) -> PathBuf {
    let base = if ctx.state_dir.as_os_str().is_empty() {
        ctx.home.join(".local/state/dots")
    } else {
        ctx.state_dir.clone()
    };
    base.join("claude-plugin").join("scope")
}

/// The `marketplace add` argument for a declared source: `owner/repo[#ref]` or the path.
fn source_arg(source: &Source) -> String {
    match source {
        Source::Github {
            repo,
            git_ref: Some(r),
        } => format!("{repo}#{r}"),
        Source::Github { repo, .. } => repo.clone(),
        Source::Directory(p) | Source::Other(p) => p.clone(),
    }
}

/// The user settings files of the config dirs, as their bytes were before a `claude` command
/// ran, grouped by the file the links lead to. Files that do not exist are not guarded.
struct Guard {
    files: Vec<(PathBuf, Vec<u8>)>,
}

impl Guard {
    fn snapshot(dirs: &[PathBuf]) -> Guard {
        let mut files: Vec<(PathBuf, Vec<u8>)> = Vec::new();
        for d in dirs {
            let f = d.join("settings.json");
            if !f.is_file() {
                continue;
            }
            let target = canon(&f);
            if files.iter().any(|(p, _)| *p == target) {
                continue;
            }
            if let Ok(bytes) = std::fs::read(&target) {
                files.push((target, bytes));
            }
        }
        Guard { files }
    }

    /// Write back every file that is not as it was, through the link's target, and warn.
    fn restore(&self, command: &str, home: &Path) -> Result<()> {
        for (path, before) in &self.files {
            if std::fs::read(path).ok().as_deref() == Some(before.as_slice()) {
                continue;
            }
            std::fs::write(path, before).map_err(|e| {
                ProviderError::Other(format!("cannot restore {}: {e}", path.display()))
            })?;
            record_warning(ClaudeWarning::SettingsRestored {
                command: command.to_string(),
                file: display_dir(home, path),
            });
        }
        Ok(())
    }
}

/// One `exec`: the `claude` program, the dirs, the log it collects.
struct Run<'a> {
    ctx: &'a Ctx,
    bin: PathBuf,
    dirs: Vec<PathBuf>,
    scope: PathBuf,
    log: String,
}

impl Run<'_> {
    /// One mutating `claude` call for `dir`, guarded: a settings file it changes is written
    /// back. `scoped` runs it from the scratch dir. `Ok(false)` when it exits non-zero.
    fn call(&mut self, dir: &Path, scoped: bool, args: &[&str]) -> Result<bool> {
        let guard = Guard::snapshot(&self.dirs);
        let mut cmd = Cmd::new(&self.bin)
            .args(args.iter().copied())
            .envs(&command_env(self.ctx, None))
            .env("CLAUDE_CONFIG_DIR", dir.to_string_lossy());
        if scoped {
            std::fs::create_dir_all(&self.scope).map_err(|e| {
                ProviderError::Other(format!("cannot create {}: {e}", self.scope.display()))
            })?;
            cmd = cmd.cwd(&self.scope);
        }
        let line = format!("claude {}", args.join(" "));
        let out = self.ctx.runner.run(&cmd);
        let restored = guard.restore(&line, &self.ctx.home);
        let out = out?;
        self.log.push_str(&format!(
            "$ CLAUDE_CONFIG_DIR={} {line}\n{}{}# exit status {}\n",
            dir.display(),
            out.stdout,
            out.stderr,
            out.status
        ));
        restored?;
        Ok(out.success())
    }

    /// Set (or, with `None`, delete) `enabledPlugins.<id>` in every dir's settings file, once
    /// per file the links lead to. Only a file that changes is written.
    fn enable(&mut self, id: &str, value: Option<bool>) -> Result<()> {
        let mut done: Vec<PathBuf> = Vec::new();
        for d in &self.dirs {
            let f = d.join("settings.json");
            let target = if f.exists() { canon(&f) } else { f };
            if done.contains(&target) {
                continue;
            }
            let text = match std::fs::read_to_string(&target) {
                Ok(t) => t,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
                Err(e) => {
                    return Err(ProviderError::Other(format!(
                        "cannot read {}: {e}",
                        target.display()
                    )));
                }
            };
            let new = crate::claude_settings::set_enabled(&text, id, value).map_err(|e| {
                ProviderError::Other(format!("cannot edit {}: {e}", target.display()))
            })?;
            if new != text {
                if let Some(parent) = target.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                std::fs::write(&target, new).map_err(|e| {
                    ProviderError::Other(format!("cannot write {}: {e}", target.display()))
                })?;
                self.log.push_str(&format!(
                    "# enabledPlugins.{id} = {} in {}\n",
                    value.map_or("(removed)".to_string(), |v| v.to_string()),
                    target.display()
                ));
            }
            done.push(target);
        }
        Ok(())
    }
}

impl ClaudePluginProvider {
    fn plan_inner(&self, ops: &[Op], wanted: Option<&[Spec]>) -> Result<Vec<Action>> {
        let bin = self
            .bin
            .as_deref()
            .unwrap_or(Path::new("claude"))
            .to_string_lossy()
            .into_owned();
        ops.iter()
            .map(|op| {
                if op.version.is_some() {
                    return Err(ProviderError::Other(
                        "claude-plugin cannot install a specific version: `claude plugin update` moves a plugin to its marketplace's tip".into(),
                    ));
                }
                let id = id_of(&op.spec);
                let mut op = op.clone();
                let argv: Vec<&str> = match op.kind {
                    OpKind::Install | OpKind::Upgrade => {
                        vec![&bin, "plugin", "install", &id, "--scope", "user"]
                    }
                    OpKind::Remove => {
                        if let (Some(w), (_, Some(m))) = (wanted, plugin_ref(&op.spec)) {
                            let used = w.iter().any(|s| plugin_ref(s).1.as_deref() == Some(&m));
                            op.spec
                                .opts
                                .insert(KEEP_MARKETPLACE.into(), used.to_string());
                        }
                        vec![&bin, "plugin", "uninstall", &id]
                    }
                    OpKind::Pin | OpKind::Unpin => {
                        return Err(ProviderError::Other(format!(
                            "claude-plugin cannot pin `{id}`"
                        )));
                    }
                };
                Ok(Action {
                    kind: op.kind,
                    argv: argv.into_iter().map(String::from).collect(),
                    ops: vec![op],
                    needs_root: false,
                })
            })
            .collect()
    }

    /// Install or upgrade: in each dir that differs, register the marketplace (from the
    /// scratch dir, `--scope local`), install the plugin (`--scope user`) and, when the source
    /// changed under an installed plugin, update it; then set the enable key.
    fn install(&self, run: &mut Run<'_>, spec: &Spec) -> Result<bool> {
        let ctx = run.ctx;
        let id = id_of(spec);
        let wanted = Wanted::from_spec(spec, &ctx.home).ok();
        let states: Vec<Arc<DirState>> = run
            .dirs
            .iter()
            .map(|d| dir_state(ctx, &run.bin, d))
            .collect::<Result<_>>()?;
        let mut evals = match &wanted {
            Some(w) => evaluate(&states, w),
            // A spec that declares no source (a bare id): install where it is missing.
            None => states
                .iter()
                .map(|s| DirEval {
                    dir: s.dir.clone(),
                    plugin_installed: s.plugins.contains_key(&id),
                    registration: Registration::Matches,
                    enable_ok: true,
                    conflict: None,
                    behind: None,
                })
                .collect(),
        };
        if let Some(w) = &wanted {
            check_min_rev(ctx, spec, w, &states, &mut evals);
        }
        // Dirs whose marketplace could not be refreshed: their commit is not judged afterwards.
        let mut unrefreshed: Vec<PathBuf> = Vec::new();
        // `dots upgrade` names the marketplace's newest commit (`upgrade_to`): every dir that has
        // the plugin from the declared source at another commit moves to it.
        let tip = spec.get(UPGRADE_TO).filter(|_| {
            matches!(
                wanted.as_ref().map(|w| &w.source),
                Some(Source::Github { .. })
            )
        });
        let at_other_commit =
            |e: &DirEval, s: &DirState| tip.is_some_and(|t| behind_tip(e, s, &id, t));
        let mut tip_dirs: Vec<PathBuf> = Vec::new();
        for (e, state) in evals.iter().zip(&states) {
            let to_tip = at_other_commit(e, state);
            if e.clean() && !to_tip {
                continue;
            }
            let registration_changes = e.registration != Registration::Matches;
            if let (Some(w), true) = (&wanted, registration_changes) {
                let src = source_arg(&w.source);
                if !run.call(
                    &e.dir,
                    true,
                    &["plugin", "marketplace", "add", &src, "--scope", "local"],
                )? {
                    return Ok(false);
                }
            }
            if (!e.plugin_installed || registration_changes)
                && !run.call(
                    &e.dir,
                    false,
                    &["plugin", "install", &id, "--scope", "user"],
                )?
            {
                return Ok(false);
            }
            if matches!(e.registration, Registration::Other(_))
                && e.plugin_installed
                && !run.call(&e.dir, false, &["plugin", "update", &id])?
            {
                return Ok(false);
            }
            if (e.behind.is_some() || to_tip)
                && let Some(w) = &wanted
            {
                match Self::move_to_tip(run, &w.marketplace, &e.dir, &id)? {
                    Moved::Failed => return Ok(false),
                    Moved::Unrefreshed => {
                        let why = format!(
                            "`claude plugin marketplace update {}` failed in {}",
                            w.marketplace,
                            display_dir(&ctx.home, &e.dir)
                        );
                        if let Some(m) = spec.get("min_rev").filter(|_| e.behind.is_some()) {
                            unchecked(&spec.name, m, why);
                        } else if let Some(t) = tip {
                            let at = state
                                .plugins
                                .get(&id)
                                .and_then(|p| p.commit.clone())
                                .unwrap_or_default();
                            tip_not_reached(ctx, spec, &e.dir, &at, t, why);
                        }
                        unrefreshed.push(e.dir.clone());
                        continue;
                    }
                    Moved::Done => {
                        if to_tip {
                            tip_dirs.push(e.dir.clone());
                        }
                    }
                }
            }
        }
        if let Some(w) = &wanted {
            run.enable(&id, Some(w.enabled))?;
        }
        // Re-read: the step succeeded when every dir now matches.
        forget_state();
        let after: Vec<Arc<DirState>> = run
            .dirs
            .iter()
            .map(|d| dir_state(ctx, &run.bin, d))
            .collect::<Result<_>>()?;
        let mut ok = true;
        match &wanted {
            Some(w) => {
                let evals = evaluate(&after, w);
                for r in reasons(&evals, w, &ctx.home) {
                    run.log.push_str(&format!("# still stale: {r}\n"));
                    ok = false;
                }
                if let (Source::Github { repo, .. }, Some(t)) = (&w.source, tip) {
                    for s in after.iter().filter(|s| tip_dirs.contains(&s.dir)) {
                        let Some(c) = s.plugins.get(&id).and_then(|p| p.commit.as_deref()) else {
                            continue;
                        };
                        if !commits_differ(c, t) {
                            continue;
                        }
                        // A dir that moved past the target (it descends from it) is fine.
                        let why = match repo_containment(ctx, repo, t, c) {
                            Containment::Yes => continue,
                            Containment::Unknown(why) => why,
                            _ => "the marketplace does not offer that commit yet (it has not \
                                  fetched it)"
                                .to_string(),
                        };
                        tip_not_reached(ctx, spec, &s.dir, c, t, why);
                    }
                }
                if ok && let Some(m) = spec.get("min_rev") {
                    let per = min_rev_per_dir(ctx, spec, w, &after, &evals);
                    for (s, p) in after.iter().zip(per) {
                        let Some((commit, c)) = p else { continue };
                        if unrefreshed.contains(&s.dir) {
                            continue;
                        }
                        match c {
                            Containment::Yes => {}
                            Containment::Unknown(why) => unchecked(&spec.name, m, why),
                            Containment::No | Containment::Diverged => {
                                return Err(min_rev_not_reached(ctx, spec, &s.dir, &commit, m));
                            }
                        }
                    }
                }
            }
            None => {
                for s in &after {
                    if !s.plugins.contains_key(&id) {
                        run.log.push_str(&format!(
                            "# {id} is still not installed in {}\n",
                            s.dir.display()
                        ));
                        ok = false;
                    }
                }
            }
        }
        Ok(ok)
    }

    /// Bring the plugin of `dir` to its marketplace's tip: refresh the marketplace, `plugin
    /// update`, and reinstall (`--keep-data`) when the registry commit did not move (`plugin
    /// update` compares versions, and a newer commit keeps the version).
    fn move_to_tip(run: &mut Run<'_>, marketplace: &str, dir: &Path, id: &str) -> Result<Moved> {
        if !run.call(
            dir,
            false,
            &["plugin", "marketplace", "update", marketplace],
        )? {
            return Ok(Moved::Unrefreshed);
        }
        let before = Self::commit_in(run.ctx, &run.bin, dir, id);
        if !run.call(dir, false, &["plugin", "update", id])? {
            return Ok(Moved::Failed);
        }
        if Self::commit_in(run.ctx, &run.bin, dir, id) == before
            && !(run.call(dir, false, &["plugin", "uninstall", id, "--keep-data"])?
                && run.call(dir, false, &["plugin", "install", id, "--scope", "user"])?)
        {
            return Ok(Moved::Failed);
        }
        Ok(Moved::Done)
    }

    /// The registry commit of `id` in `dir`, read fresh (the per-run state is dropped first).
    fn commit_in(ctx: &Ctx, bin: &Path, dir: &Path, id: &str) -> Option<String> {
        forget_state();
        dir_state(ctx, bin, dir)
            .ok()
            .and_then(|s| s.plugins.get(id).and_then(|p| p.commit.clone()))
    }

    /// Remove: uninstall in every dir that has the plugin, drop the enable entry, and
    /// unregister the marketplace (`--scope local`, from the scratch dir) when the plan found
    /// no other package declaring it.
    fn remove(&self, run: &mut Run<'_>, spec: &Spec) -> Result<bool> {
        let ctx = run.ctx;
        let id = id_of(spec);
        let (_, market) = plugin_ref(spec);
        let states: Vec<Arc<DirState>> = run
            .dirs
            .iter()
            .map(|d| dir_state(ctx, &run.bin, d))
            .collect::<Result<_>>()?;
        for s in states.iter().filter(|s| s.plugins.contains_key(&id)) {
            if !run.call(&s.dir, false, &["plugin", "uninstall", &id])? {
                return Ok(false);
            }
        }
        run.enable(&id, None)?;
        if let Some(m) = market.filter(|_| spec.get(KEEP_MARKETPLACE) == Some("false")) {
            for s in states.iter().filter(|s| s.marketplaces.contains_key(&m)) {
                // A registration dots did not declare (not from the scratch dir) is not found
                // by `--scope local`: the plugin is gone, the registration stays, and the log
                // says so.
                if !run.call(
                    &s.dir,
                    true,
                    &["plugin", "marketplace", "remove", &m, "--scope", "local"],
                )? {
                    run.log.push_str(&format!(
                        "# marketplace {m} stays registered in {}\n",
                        s.dir.display()
                    ));
                }
            }
        }
        forget_state();
        let mut ok = true;
        for d in &run.dirs {
            if plugins_of(ctx, &run.bin, d)?.contains_key(&id) {
                run.log
                    .push_str(&format!("# {id} is still installed in {}\n", d.display()));
                ok = false;
            }
        }
        Ok(ok)
    }
}

impl Provider for ClaudePluginProvider {
    fn id(&self) -> &'static str {
        "claude-plugin"
    }

    fn caps(&self) -> Caps {
        Caps {
            batch_install: false,
            exact_version: Support::No,
            pin: false,
            needs_root: false,
            uninstall: true,
            // Concurrent `claude` calls write the same registry files.
            exclusive_lock: true,
        }
    }

    fn availability(&self, facts: &Facts) -> Availability {
        Self::availability_of(find_claude(
            Path::new(&facts.home),
            &BTreeMap::new(),
            cfg!(windows),
        ))
    }

    fn availability_in(&self, ctx: &Ctx, _facts: &Facts) -> Availability {
        Self::availability_of(self.resolved(ctx))
    }

    fn installed(&self, ctx: &Ctx) -> Result<BTreeMap<String, Installed>> {
        // No `claude` yet, so no plugins: the `claude-code` package is what makes it appear.
        let Some(bin) = self.resolved(ctx) else {
            return Ok(BTreeMap::new());
        };
        let per_dir: Vec<Plugins> = self
            .config_dirs(ctx)
            .iter()
            .map(|d| plugins_of(ctx, &bin, d))
            .collect::<Result<_>>()?;
        let Some((first, rest)) = per_dir.split_first() else {
            return Ok(BTreeMap::new());
        };
        let mut out = BTreeMap::new();
        for (id, rec) in first.iter() {
            if rest.iter().all(|p| p.contains_key(id)) {
                out.insert(
                    id.clone(),
                    Installed {
                        version: rec.version.clone(),
                        pinned: false,
                        source: rec.commit.clone(),
                    },
                );
            }
        }
        Ok(out)
    }

    /// The newest commit of a `github` plugin's marketplace: the tip of the declared `ref`, or
    /// of the remote's default branch (`git ls-remote`). Nothing offline, for a directory
    /// source, or when the remote does not answer. It names a commit, not a version.
    fn latest(&self, ctx: &Ctx, specs: &[Spec]) -> Result<BTreeMap<String, Latest>> {
        let mut out = BTreeMap::new();
        for s in specs {
            let Ok(Wanted {
                source: Source::Github { repo, git_ref },
                ..
            }) = Wanted::from_spec(s, &ctx.home)
            else {
                continue;
            };
            let url = github_url(ctx, &repo);
            if let Some(version) = crate::ancestry::remote_tip(ctx, &url, git_ref.as_deref()) {
                out.insert(s.name.clone(), Latest { version });
            }
        }
        Ok(out)
    }

    fn plan(&self, ops: &[Op]) -> Result<Vec<Action>> {
        self.plan_inner(ops, None)
    }

    fn plan_with_wanted(&self, ops: &[Op], wanted: &[Spec]) -> Result<Vec<Action>> {
        self.plan_inner(ops, Some(wanted))
    }

    fn exec(&self, ctx: &Ctx, action: &Action) -> Result<Outcome> {
        if ctx.dry_run {
            return Ok(Outcome {
                success: true,
                log: None,
            });
        }
        let op = action
            .ops
            .first()
            .ok_or_else(|| ProviderError::Other("claude-plugin: an action without an op".into()))?;
        let bin = match action.argv.first().map(PathBuf::from) {
            Some(b) if b.is_absolute() => b,
            _ => self
                .resolved(ctx)
                .ok_or_else(|| ProviderError::Unavailable {
                    provider: "claude-plugin".into(),
                    reason: "`claude` not found (~/.local/bin/claude or PATH)".into(),
                })?,
        };
        let mut run = Run {
            ctx,
            bin,
            dirs: self.config_dirs(ctx),
            scope: scope_dir(ctx),
            log: String::new(),
        };
        let ok = match op.kind {
            OpKind::Install | OpKind::Upgrade => self.install(&mut run, &op.spec),
            OpKind::Remove => self.remove(&mut run, &op.spec),
            OpKind::Pin | OpKind::Unpin => Err(ProviderError::Other(
                "claude-plugin cannot pin a plugin".into(),
            )),
        };
        // Whatever happened, the next read asks `claude` again.
        forget_state();
        let ok = ok?;
        let stem = id_of(&op.spec).replace(['/', '\\'], "_");
        let kind = format!("{:?}", action.kind).to_lowercase();
        let path = ctx.log_dir.join(format!("{stem}.{kind}.log"));
        std::fs::create_dir_all(&ctx.log_dir)
            .and_then(|()| std::fs::write(&path, &run.log))
            .map_err(|e| ProviderError::Other(format!("cannot write {}: {e}", path.display())))?;
        Ok(Outcome {
            success: ok,
            log: Some(path),
        })
    }

    fn stale_reason(&self, ctx: &Ctx, spec: &Spec) -> Option<String> {
        let (wanted, evals) = self.evaluation(ctx, spec)?;
        let r = reasons(&evals, &wanted, &ctx.home);
        (!r.is_empty()).then(|| r.join("; "))
    }

    /// Every config dir that has the plugin from the declared source is at `commit`.
    fn at_commit(&self, ctx: &Ctx, spec: &Spec, commit: &str) -> Option<bool> {
        let wanted = Wanted::from_spec(spec, &ctx.home).ok()?;
        let bin = self.resolved(ctx)?;
        let states = self.states(ctx, &bin).ok()?;
        let evals = evaluate(&states, &wanted);
        let id = id_of(spec);
        Some(
            !evals
                .iter()
                .zip(&states)
                .any(|(e, s)| behind_tip(e, s, &id, commit)),
        )
    }

    /// The registry commit of `~/.claude` when it is one of the config dirs, else of the first.
    fn built_commit(
        &self,
        ctx: &Ctx,
        spec: &Spec,
    ) -> std::result::Result<crate::BuiltCommit, String> {
        let wanted = Wanted::from_spec(spec, &ctx.home)?;
        let bin = self.resolved(ctx).ok_or("`claude` is not installed")?;
        let dirs = self.config_dirs(ctx);
        let default = canon(&ctx.home.join(".claude"));
        let dir = dirs
            .iter()
            .find(|d| canon(d) == default)
            .or_else(|| dirs.first())
            .ok_or("there is no Claude config dir")?;
        let plugins = plugins_of(ctx, &bin, dir).map_err(|e| e.to_string())?;
        let shown = display_dir(&ctx.home, dir);
        let rec = plugins
            .get(&wanted.id())
            .ok_or_else(|| format!("{} is not installed in {shown}", wanted.id()))?;
        rec.commit
            .clone()
            .map(|commit| crate::BuiltCommit {
                commit,
                dirty: false,
            })
            .ok_or_else(|| format!("the registry of {shown} records no commit"))
    }

    fn commit_contains(&self, ctx: &Ctx, spec: &Spec, min_rev: &str, commit: &str) -> Containment {
        match Wanted::from_spec(spec, &ctx.home).map(|w| w.source) {
            Ok(Source::Github { repo, .. }) => repo_containment(ctx, &repo, min_rev, commit),
            _ => Containment::Unknown("the plugin's source is not a `github` repo".into()),
        }
    }

    /// `branch` is the declared `ref`; empty means the remote's default branch (its `HEAD`,
    /// from `git ls-remote --symref`), which is unknown offline.
    fn commit_on_remote(&self, ctx: &Ctx, spec: &Spec, commit: &str, branch: &str) -> Option<bool> {
        let Source::Github { repo, .. } = Wanted::from_spec(spec, &ctx.home).ok()?.source else {
            return None;
        };
        let url = github_url(ctx, &repo);
        let dir = mirror(ctx, &url).ok()?;
        let branch = if branch.is_empty() {
            crate::ancestry::remote_default_branch(ctx, &url)?
        } else {
            branch.to_string()
        };
        on_remote_via(ctx, &dir, Some(&url), commit, &branch)
    }

    fn step_note(&self, ctx: &Ctx, spec: &Spec) -> Option<String> {
        let (_, evals) = self.evaluation(ctx, spec)?;
        let dirs: Vec<String> = evals
            .iter()
            .filter(|e| !e.clean())
            .map(|e| display_dir(&ctx.home, &e.dir))
            .collect();
        (!dirs.is_empty()).then(|| format!("changes {}", dirs.join(", ")))
    }

    fn bins(&self, _ctx: &Ctx, _installed: &BTreeMap<String, Installed>) -> Result<Vec<BinEntry>> {
        Ok(Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Output, Runner};
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn mkdir(p: &Path) {
        std::fs::create_dir_all(p).unwrap();
    }

    fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn names(home: &Path, dirs: &[PathBuf]) -> Vec<String> {
        dirs.iter().map(|d| display_dir(home, d)).collect()
    }

    fn chars(s: &str) -> Vec<char> {
        s.chars().collect()
    }

    // -- discovery -----------------------------------------------------------------------------

    #[test]
    fn cswap_profiles_found() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path();
        mkdir(&home.join(".claude-swap-backup/sessions/1-a_example.com"));
        mkdir(&home.join(".claude-swap-backup/sessions/2-b_example.com"));
        std::fs::write(home.join(".claude-swap-backup/sessions/notes.txt"), "").unwrap();
        let dirs = discover_config_dirs(home, &env(&[]), Os::Mac, &ConfigDirOptions::default());
        assert_eq!(
            names(home, &dirs),
            [
                "~/.claude",
                "~/.claude-swap-backup/sessions/1-a_example.com",
                "~/.claude-swap-backup/sessions/2-b_example.com"
            ]
        );
    }

    #[test]
    fn without_cswap_only_the_default_dir() {
        let t = tempfile::tempdir().unwrap();
        let dirs = discover_config_dirs(t.path(), &env(&[]), Os::Mac, &ConfigDirOptions::default());
        assert_eq!(names(t.path(), &dirs), ["~/.claude"]);
    }

    #[test]
    fn discovery_off_uses_config_dirs_alone() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path();
        mkdir(&home.join(".claude"));
        mkdir(&home.join(".claude-swap-backup/sessions/1-a"));
        mkdir(&home.join("extra/one"));
        mkdir(&home.join("extra/two"));
        let opts = ConfigDirOptions {
            config_dirs: vec!["~/.claude".into(), "~/extra/*".into(), "~/missing".into()],
            discover: false,
        };
        let dirs = discover_config_dirs(home, &env(&[]), Os::Mac, &opts);
        assert_eq!(
            names(home, &dirs),
            ["~/.claude", "~/extra/one", "~/extra/two"]
        );
        // `discover = false` with nothing listed acts on nothing.
        let none = ConfigDirOptions {
            config_dirs: vec![],
            discover: false,
        };
        assert!(discover_config_dirs(home, &env(&[]), Os::Mac, &none).is_empty());
    }

    #[test]
    fn config_dirs_add_to_discovered_without_duplicates() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path();
        mkdir(&home.join(".claude"));
        mkdir(&home.join(".claude-swap-backup/sessions/1-a"));
        let opts = ConfigDirOptions {
            config_dirs: vec![
                "~/.claude-swap-backup/sessions/*".into(),
                "~/.claude".into(),
            ],
            discover: true,
        };
        let dirs = discover_config_dirs(home, &env(&[]), Os::Mac, &opts);
        assert_eq!(
            names(home, &dirs),
            ["~/.claude", "~/.claude-swap-backup/sessions/1-a"]
        );
    }

    #[test]
    fn linux_xdg_root_and_legacy_root() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path();
        mkdir(&home.join(".local/share/claude-swap/sessions/1-a"));
        mkdir(&home.join(".claude-swap-backup/sessions/2-legacy"));
        let dirs = discover_config_dirs(home, &env(&[]), Os::Linux, &ConfigDirOptions::default());
        assert_eq!(
            names(home, &dirs),
            [
                "~/.claude",
                "~/.local/share/claude-swap/sessions/1-a",
                "~/.claude-swap-backup/sessions/2-legacy"
            ]
        );
        // An absolute XDG_DATA_HOME moves the root; a relative one is ignored.
        let xdg = home.join("xdg");
        mkdir(&xdg.join("claude-swap/sessions/9-x"));
        let abs = env(&[("XDG_DATA_HOME", &xdg.to_string_lossy())]);
        let dirs = discover_config_dirs(home, &abs, Os::Linux, &ConfigDirOptions::default());
        assert!(
            dirs.contains(&xdg.join("claude-swap/sessions/9-x")),
            "{dirs:?}"
        );
        let n = names(home, &dirs);
        assert!(!n.contains(&"~/.local/share/claude-swap/sessions/1-a".to_string()));
        let rel = env(&[("XDG_DATA_HOME", "relative/dir")]);
        let dirs = discover_config_dirs(home, &rel, Os::Linux, &ConfigDirOptions::default());
        let n = names(home, &dirs);
        assert!(n.contains(&"~/.local/share/claude-swap/sessions/1-a".to_string()));
    }

    #[test]
    fn cswap_roots_per_os() {
        let home = Path::new("/h");
        let xdg = env(&[("XDG_DATA_HOME", "/x")]);
        let legacy = PathBuf::from("/h").join(".claude-swap-backup");
        assert_eq!(
            cswap_roots(home, &xdg, Os::Windows),
            std::slice::from_ref(&legacy)
        );
        assert_eq!(
            cswap_roots(home, &xdg, Os::Mac),
            std::slice::from_ref(&legacy)
        );
        assert_eq!(
            cswap_roots(home, &xdg, Os::Linux),
            [PathBuf::from("/x").join("claude-swap"), legacy]
        );
    }

    #[test]
    fn claude_config_dir_equal_to_a_profile_counts_once() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path();
        let p = home.join(".claude-swap-backup/sessions/1-a");
        mkdir(&p);
        let e = env(&[("CLAUDE_CONFIG_DIR", &p.to_string_lossy())]);
        let dirs = discover_config_dirs(home, &e, Os::Mac, &ConfigDirOptions::default());
        assert_eq!(dirs.len(), 2, "{dirs:?}");
        assert_eq!(dirs.iter().filter(|d| d.ends_with("1-a")).count(), 1);
        // Another CLAUDE_CONFIG_DIR is one more, listed before the profiles.
        let other = home.join("other");
        mkdir(&other);
        let e = env(&[("CLAUDE_CONFIG_DIR", &other.to_string_lossy())]);
        let dirs = discover_config_dirs(home, &e, Os::Mac, &ConfigDirOptions::default());
        assert_eq!(
            names(home, &dirs),
            ["~/.claude", "~/other", "~/.claude-swap-backup/sessions/1-a"]
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_a_profile_counts_once() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path();
        let p = home.join(".claude-swap-backup/sessions/1-a");
        mkdir(&p);
        std::os::unix::fs::symlink(&p, home.join("alias")).unwrap();
        let opts = ConfigDirOptions {
            config_dirs: vec!["~/alias".into()],
            discover: true,
        };
        let dirs = discover_config_dirs(home, &env(&[]), Os::Mac, &opts);
        assert_eq!(dirs.len(), 2, "{dirs:?}");
    }

    #[test]
    fn wildcards_match_within_a_component() {
        assert!(wildcard_match(&chars("1-*"), &chars("1-a_x.com")));
        assert!(!wildcard_match(&chars("1-*"), &chars("2-a")));
        assert!(wildcard_match(&chars("?x*y"), &chars("axy")));
    }

    // -- fixtures: recorded from Claude Code's CLI ----------------------------------------------

    const MARKETPLACES: &str = r#"[
      {"name":"claude-markdown-viewer","source":"github","repo":"ofirgall/claude-markdown-viewer","installLocation":"/h/.claude/plugins/marketplaces/claude-markdown-viewer"},
      {"name":"claude-plugins-official","source":"github","repo":"anthropics/claude-plugins-official","installLocation":"/h/.claude/plugins/marketplaces/claude-plugins-official"},
      {"name":"ofir-mods","source":"directory","path":"/h/.claude/mods","installLocation":"/h/.claude/mods"}
    ]"#;

    const PLUGINS: &str = r#"[
      {"id":"markdown-preview@claude-markdown-viewer","version":"1.0.0","scope":"user","enabled":true,"installPath":"/h/.claude/plugins/cache/x","installedAt":"2026-11-04T15:00:37.249Z","lastUpdated":"2026-12-01T15:06:21.799Z"},
      {"id":"chrome-devtools-mcp@claude-plugins-official","version":"1.11.0","scope":"local","enabled":true,"installPath":"/h/p","projectPath":"/h/work/proj","projectEnabled":false},
      {"id":"question-frame@ofir-mods","version":"0.1.0","scope":"user","enabled":true,"installPath":"/h/.claude/mods/question-frame"}
    ]"#;

    const INSTALLED: &str = r#"{"version":2,"plugins":{
      "markdown-preview@claude-markdown-viewer":[{"scope":"user","installPath":"/h/x","version":"1.0.0","installedAt":"t","lastUpdated":"t","gitCommitSha":"9f8e7d6c5b4a39281706f5e4d3c2b1a098765432"}],
      "question-frame@ofir-mods":[{"scope":"user","installPath":"/h/y","version":"0.1.0"}]
    }}"#;

    const SETTINGS: &str = r#"{"enabledPlugins":{"markdown-preview@claude-markdown-viewer":true,"question-frame@ofir-mods":true,"superpowers@claude-plugins-official":false},
      "extraKnownMarketplaces":{
        "ofir-mods":{"source":{"source":"directory","path":"~/.claude/mods"}},
        "claude-markdown-viewer":{"source":{"source":"github","repo":"ofirgall/claude-markdown-viewer"}}}}"#;

    const EMPTY: &str = "[]";

    #[test]
    fn parses_the_cli_output() {
        let home = Path::new("/h");
        let m = parse_marketplaces(MARKETPLACES, home).unwrap();
        assert_eq!(m.len(), 3);
        assert_eq!(
            m["claude-markdown-viewer"].to_string(),
            "github:ofirgall/claude-markdown-viewer"
        );
        assert!(m["ofir-mods"].to_string().starts_with("directory:"));
        // Only user-scope plugins count; a local-scope record of another project does not.
        let p = parse_plugins(PLUGINS).unwrap();
        assert_eq!(
            p.keys().map(String::as_str).collect::<Vec<_>>(),
            [
                "markdown-preview@claude-markdown-viewer",
                "question-frame@ofir-mods"
            ]
        );
        assert_eq!(
            p["markdown-preview@claude-markdown-viewer"].version,
            "1.0.0"
        );
        let c = parse_commits(INSTALLED);
        assert_eq!(
            c["markdown-preview@claude-markdown-viewer"],
            "9f8e7d6c5b4a39281706f5e4d3c2b1a098765432"
        );
        assert!(!c.contains_key("question-frame@ofir-mods"));
        let (en, decl) = parse_settings(SETTINGS, home).unwrap();
        assert!(!en["superpowers@claude-plugins-official"]);
        assert_eq!(decl.len(), 2);
        // Unknown shapes are errors, not an empty answer.
        assert!(parse_marketplaces("{}", home).is_err());
        assert!(parse_plugins("not json").is_err());
        assert!(parse_marketplaces(r#"[{"name":"x"}]"#, home).is_err());
    }

    #[test]
    fn sources_normalize() {
        let t = tempfile::tempdir().unwrap();
        let home = canon(t.path());
        mkdir(&home.join("x"));
        let a = Source::declared("directory", "~/x", None, &home).unwrap();
        let b =
            Source::declared("directory", &home.join("x").to_string_lossy(), None, &home).unwrap();
        assert_eq!(a, b);
        let gh = Source::declared("github", "Owner/Repo", Some("dev"), &home).unwrap();
        assert_eq!(gh.to_string(), "github:Owner/Repo@dev");
        let reg = Source::Github {
            repo: "owner/repo".into(),
            git_ref: None,
        };
        // Refs compare exactly (no ref is not a ref); case of the repo does not matter.
        assert!(!reg.satisfies(&gh));
        let same = Source::Github {
            repo: "owner/repo".into(),
            git_ref: Some("dev".into()),
        };
        assert!(same.satisfies(&gh));
        let other = Source::Github {
            repo: "owner/repo".into(),
            git_ref: Some("main".into()),
        };
        assert!(!other.satisfies(&gh));
        assert!(reg.satisfies(&Source::declared("github", "OWNER/repo", None, &home).unwrap()));
        assert!(!other.satisfies(&Source::declared("github", "owner/repo", None, &home).unwrap()));
        let parsed = parse_marketplaces(
            r#"[{"name":"p","source":"github","repo":"o/p","ref":"main"}]"#,
            &home,
        )
        .unwrap();
        assert_eq!(
            parsed["p"],
            Source::Github {
                repo: "o/p".into(),
                git_ref: Some("main".into())
            }
        );
        assert!(Source::declared("npm", "x", None, &home).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn directory_sources_resolve_links() {
        let t = tempfile::tempdir().unwrap();
        let home = canon(t.path());
        mkdir(&home.join("real"));
        std::os::unix::fs::symlink(home.join("real"), home.join("link")).unwrap();
        assert_eq!(
            Source::declared("directory", "~/link", None, &home).unwrap(),
            Source::declared("directory", "~/real", None, &home).unwrap()
        );
    }

    // -- the provider against a fake claude ------------------------------------------------------

    /// Answers the two list commands per `CLAUDE_CONFIG_DIR` and counts calls.
    #[derive(Debug, Default)]
    struct FakeClaude {
        by_dir: Mutex<BTreeMap<String, (String, String)>>,
        calls: AtomicUsize,
    }

    impl Runner for FakeClaude {
        fn run(&self, cmd: &Cmd) -> Result<Output> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let dir = cmd
                .env
                .get("CLAUDE_CONFIG_DIR")
                .cloned()
                .unwrap_or_default();
            let g = self.by_dir.lock().unwrap();
            let Some((m, p)) = g.get(&dir) else {
                return Ok(Output {
                    status: 1,
                    stdout: String::new(),
                    stderr: format!("unexpected dir {dir}"),
                    timed_out: false,
                });
            };
            let out = match cmd.args.join(" ").as_str() {
                "plugin marketplace list --json" => m,
                "plugin list --json" => p,
                other => panic!("unexpected command {other}"),
            };
            Ok(Output::ok(out))
        }
    }

    struct World {
        _t: tempfile::TempDir,
        home: PathBuf,
        fake: Arc<FakeClaude>,
        ctx: Ctx,
        provider: ClaudePluginProvider,
    }

    /// A home with `claude` installed and one config dir per entry: (name under home,
    /// marketplaces json, plugins json, settings json; empty: no settings file).
    fn world(dirs: &[(&str, &str, &str, &str)]) -> World {
        let t = tempfile::tempdir().unwrap();
        let home = canon(t.path());
        let bin = home.join(".local/bin").join(bin_file_name(cfg!(windows)));
        mkdir(bin.parent().unwrap());
        std::fs::write(&bin, "").unwrap();
        let fake = Arc::new(FakeClaude::default());
        for (name, m, p, s) in dirs {
            let d = home.join(name);
            mkdir(&d.join("plugins"));
            if !s.is_empty() {
                std::fs::write(d.join("settings.json"), s).unwrap();
            }
            std::fs::write(d.join("plugins/installed_plugins.json"), INSTALLED).unwrap();
            fake.by_dir.lock().unwrap().insert(
                d.to_string_lossy().into_owned(),
                (m.to_string(), p.to_string()),
            );
        }
        let ctx = Ctx {
            home: home.clone(),
            runner: fake.clone(),
            ..Ctx::default()
        };
        let provider = ClaudePluginProvider::new(ConfigDirOptions {
            config_dirs: dirs.iter().map(|d| format!("~/{}", d.0)).collect(),
            discover: false,
        });
        World {
            _t: t,
            home,
            fake,
            ctx,
            provider,
        }
    }

    fn github_spec() -> Spec {
        Spec::new("markdown-preview@claude-markdown-viewer")
            .opt("plugin", "markdown-preview")
            .opt("marketplace", "claude-markdown-viewer")
            .opt("source_kind", "github")
            .opt("source", "ofirgall/claude-markdown-viewer")
    }

    fn calls(w: &World) -> usize {
        w.fake.calls.load(Ordering::SeqCst)
    }

    #[test]
    fn state_is_one_call_pair_per_dir_and_cached() {
        let w = world(&[
            (".claude", MARKETPLACES, PLUGINS, SETTINGS),
            ("p1", MARKETPLACES, PLUGINS, SETTINGS),
        ]);
        // `installed` asks only for the plugins: one call per dir.
        let inst = w.provider.installed(&w.ctx).unwrap();
        assert_eq!(calls(&w), 2);
        let rec = &inst["markdown-preview@claude-markdown-viewer"];
        assert_eq!(rec.version, "1.0.0");
        assert_eq!(
            rec.source.as_deref(),
            Some("9f8e7d6c5b4a39281706f5e4d3c2b1a098765432")
        );
        // Another read, a stale_reason and a step_note reuse the same state.
        w.provider.installed(&w.ctx).unwrap();
        w.provider.stale_reason(&w.ctx, &github_spec());
        w.provider.step_note(&w.ctx, &github_spec());
        // The marketplaces are the other half of the pair.
        assert_eq!(calls(&w), 4);
        // forget_state asks again.
        forget_state();
        w.provider.installed(&w.ctx).unwrap();
        assert_eq!(calls(&w), 6);
    }

    #[test]
    fn missing_claude_is_bootstrap_and_installs_nothing() {
        let t = tempfile::tempdir().unwrap();
        let ctx = Ctx {
            home: t.path().to_path_buf(),
            ..Ctx::default()
        };
        let p = ClaudePluginProvider::default();
        assert_eq!(
            p.availability_in(&ctx, &Facts::default()),
            Availability::Bootstrap {
                pkg: "claude-code".into()
            }
        );
        assert!(p.installed(&ctx).unwrap().is_empty());
        let bin = t.path().join(".local/bin");
        mkdir(&bin);
        std::fs::write(bin.join(bin_file_name(cfg!(windows))), "").unwrap();
        assert!(matches!(
            p.availability_in(&ctx, &Facts::default()),
            Availability::Ready { .. }
        ));
    }

    #[test]
    fn a_failing_list_is_an_error_not_an_empty_state() {
        let w = world(&[(".claude", MARKETPLACES, PLUGINS, SETTINGS)]);
        // A dir the fake does not know makes `claude` exit non-zero.
        w.fake.by_dir.lock().unwrap().clear();
        assert!(w.provider.installed(&w.ctx).is_err());
    }

    #[test]
    fn two_config_dirs_one_missing_the_plugin() {
        let w = world(&[
            (".claude", MARKETPLACES, PLUGINS, SETTINGS),
            ("p1", MARKETPLACES, EMPTY, SETTINGS),
        ]);
        // Not installed (it must be in every dir): an install step naming the profile only.
        assert!(
            !w.provider
                .installed(&w.ctx)
                .unwrap()
                .contains_key("markdown-preview@claude-markdown-viewer")
        );
        assert_eq!(
            w.provider.step_note(&w.ctx, &github_spec()).as_deref(),
            Some("changes ~/p1")
        );
    }

    #[test]
    fn directory_back_to_github() {
        let reg = r#"[{"name":"claude-markdown-viewer","source":"directory","path":"/h/workspace/personal/claude-markdown-viewer","installLocation":"/h/workspace/personal/claude-markdown-viewer"}]"#;
        let w = world(&[
            (".claude", MARKETPLACES, PLUGINS, SETTINGS),
            ("p1", reg, PLUGINS, SETTINGS),
        ]);
        let inst = w.provider.installed(&w.ctx).unwrap();
        assert!(inst.contains_key("markdown-preview@claude-markdown-viewer"));
        let from = Source::declared(
            "directory",
            "/h/workspace/personal/claude-markdown-viewer",
            None,
            &w.home,
        )
        .unwrap();
        assert_eq!(
            w.provider.stale_reason(&w.ctx, &github_spec()).unwrap(),
            format!(
                "marketplace claude-markdown-viewer is registered from {from} in ~/p1, repo wants github:ofirgall/claude-markdown-viewer"
            )
        );
        assert_eq!(
            w.provider.step_note(&w.ctx, &github_spec()).as_deref(),
            Some("changes ~/p1")
        );
    }

    #[test]
    fn a_declared_ref_needs_the_registered_ref() {
        let reg = |r: &str| {
            format!(
                r#"[{{"name":"claude-markdown-viewer","source":"github","repo":"ofirgall/claude-markdown-viewer"{r}}}]"#
            )
        };
        // No `extraKnownMarketplaces`: the process-wide conflict warnings stay untouched.
        const NO_DECL: &str =
            r#"{"enabledPlugins":{"markdown-preview@claude-markdown-viewer":true}}"#;
        let spec = github_spec().opt("ref", "main");
        // Registered without the ref: stale, the registration is re-made from the declared one.
        let w = world(&[(".claude", &reg(""), PLUGINS, NO_DECL)]);
        let why = w.provider.stale_reason(&w.ctx, &spec).unwrap();
        assert!(
            why.contains("registered from github:ofirgall/claude-markdown-viewer in ~/.claude")
                && why.contains("repo wants github:ofirgall/claude-markdown-viewer@main"),
            "{why}"
        );
        // The ref the CLI reports for `owner/repo#ref` matches; another one does not.
        let w = world(&[(".claude", &reg(r#","ref":"main""#), PLUGINS, NO_DECL)]);
        assert_eq!(w.provider.stale_reason(&w.ctx, &spec), None);
        let w = world(&[(".claude", &reg(r#","ref":"dev""#), PLUGINS, NO_DECL)]);
        assert!(w.provider.stale_reason(&w.ctx, &spec).is_some());
        // And a registration with a ref is not the declared plain repo.
        assert!(w.provider.stale_reason(&w.ctx, &github_spec()).is_some());
    }

    #[test]
    fn in_sync_has_no_reason_and_no_note() {
        let w = world(&[(".claude", MARKETPLACES, PLUGINS, SETTINGS)]);
        assert_eq!(w.provider.stale_reason(&w.ctx, &github_spec()), None);
        assert_eq!(w.provider.step_note(&w.ctx, &github_spec()), None);
    }

    #[test]
    fn not_enabled_and_repo_disables() {
        let no_entry = r#"{"enabledPlugins":{"question-frame@ofir-mods":true}}"#;
        let w = world(&[
            (".claude", MARKETPLACES, PLUGINS, SETTINGS),
            ("p1", MARKETPLACES, PLUGINS, no_entry),
            ("p2", MARKETPLACES, PLUGINS, ""),
        ]);
        let reason = w.provider.stale_reason(&w.ctx, &github_spec()).unwrap();
        assert_eq!(reason, "not enabled in ~/p1; not enabled in ~/p2");
        assert_eq!(
            w.provider.step_note(&w.ctx, &github_spec()).as_deref(),
            Some("changes ~/p1, ~/p2")
        );

        let w = world(&[(".claude", MARKETPLACES, PLUGINS, SETTINGS)]);
        let off = github_spec().opt("enabled", "false");
        assert_eq!(
            w.provider.stale_reason(&w.ctx, &off).as_deref(),
            Some("enabled in ~/.claude, repo disables it")
        );
        let ok_off = world(&[(
            ".claude",
            MARKETPLACES,
            PLUGINS,
            r#"{"enabledPlugins":{"markdown-preview@claude-markdown-viewer":false}}"#,
        )]);
        assert_eq!(ok_off.provider.stale_reason(&ok_off.ctx, &off), None);
    }

    #[test]
    fn settings_declaring_another_source_warn() {
        // The settings declare the marketplace from a directory; the package wants github.
        let s = r#"{"enabledPlugins":{"markdown-preview@claude-markdown-viewer":true},
          "extraKnownMarketplaces":{"claude-markdown-viewer":{"source":{"source":"directory","path":"/h/mdp"}}}}"#;
        let w = world(&[(".claude", MARKETPLACES, PLUGINS, s)]);
        let _ = take_claude_warnings();
        // The step still plans: the conflict warns, it does not make the package stale.
        assert_eq!(w.provider.stale_reason(&w.ctx, &github_spec()), None);
        let got = take_claude_warnings();
        let settings = Source::declared("directory", "/h/mdp", None, &w.home).unwrap();
        let want = ClaudeWarning::MarketplaceConflict {
            marketplace: "claude-markdown-viewer".into(),
            dir: "~/.claude".into(),
            settings: settings.to_string(),
            declared: "github:ofirgall/claude-markdown-viewer".into(),
        };
        assert!(got.contains(&want), "{got:?}");
        // Asking again does not repeat it before it is taken.
        w.provider.stale_reason(&w.ctx, &github_spec());
        w.provider.step_note(&w.ctx, &github_spec());
        assert_eq!(take_claude_warnings(), [want]);
    }

    #[test]
    fn marketplace_not_registered_in_a_dir() {
        let w = world(&[(".claude", EMPTY, PLUGINS, SETTINGS)]);
        assert_eq!(
            w.provider.stale_reason(&w.ctx, &github_spec()).as_deref(),
            Some("marketplace claude-markdown-viewer is not registered in ~/.claude")
        );
    }

    #[test]
    fn spec_reading() {
        let home = Path::new("/h");
        let w = Wanted::from_spec(&github_spec(), home).unwrap();
        assert_eq!(w.id(), "markdown-preview@claude-markdown-viewer");
        assert!(w.enabled);
        // A plain name is the plugin.
        let s = Spec::new("prismantis")
            .opt("marketplace", "prismantis")
            .opt("source_kind", "github")
            .opt("source", "ofirgall/prismantis")
            .opt("ref", "dev");
        let w = Wanted::from_spec(&s, home).unwrap();
        assert_eq!(w.id(), "prismantis@prismantis");
        assert_eq!(w.source.to_string(), "github:ofirgall/prismantis@dev");
        assert!(Wanted::from_spec(&Spec::new("x"), home).is_err());
    }
}
