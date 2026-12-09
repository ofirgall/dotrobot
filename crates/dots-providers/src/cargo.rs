//! The `cargo` provider: `cargo install` for crates (registry or git).
//!
//! - `installed()` parses `$CARGO_HOME/.crates2.json` with zero processes (it is exact and
//!   faster than `cargo install --list`); only when that file is missing does it make ONE
//!   `cargo install --list` call. [`Provider::bins`] reads the same file.
//! - `exec()` resolves a bare `cargo` in `argv[0]` (from [`CargoProvider::new`]) through the
//!   same known-locations lookup, never `PATH`.
//! - Per-package options are `Spec::opts` keys: `git=<url>`, `rev=<sha>` or `branch=<name>`, `features=a,b`,
//!   `locked=false`. `locked` defaults to true.
//! - Because `plan` is pure and has no `Ctx`, the provider carries the cargo binary it plans
//!   for: build it with [`CargoProvider::for_ctx`]. [`CargoProvider::new`] plans a bare `cargo`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use dots_facts::Facts;

use crate::pathsrc;
use crate::{
    Action, Availability, BinEntry, Caps, Cmd, Ctx, Installed, Latest, Op, OpKind, Outcome,
    Provider, ProviderError, Result, Spec, Support,
};

/// Carries `VAR=value` in front of a command in a plan. Windows has no `env`: there the
/// variable travels in the process environment instead (see `exec`).
#[cfg(unix)]
const ENV: &str = "/usr/bin/env";
const FETCH_WITH_CLI: &str = "CARGO_NET_GIT_FETCH_WITH_CLI";
const REVS_FILE: &str = ".dots-path-revs.json";

#[cfg(unix)]
pub(crate) const SYSTEM_PATH: &str =
    "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin";
/// What a Windows tool needs to start: the system directories (the `PATH` search order cannot
/// be relied on in a sanitized environment).
#[cfg(windows)]
pub(crate) const SYSTEM_PATH: &str = r"C:\Windows\System32;C:\Windows";

/// First existing file among `candidates`. On Windows `cargo` also finds `cargo.exe`, and the
/// path returned is the real file.
pub(crate) fn first_file(candidates: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    candidates.into_iter().find_map(|p| {
        if p.is_file() {
            return Some(native(&p));
        }
        if cfg!(windows) {
            let mut exe = p.into_os_string();
            exe.push(".exe");
            let exe = PathBuf::from(exe);
            return exe.is_file().then(|| native(&exe));
        }
        None
    })
}

/// `p` with the platform's separators throughout: a path built by joining `"bin/cargo"` onto
/// a Windows home mixes `\` and `/`, which works but reads badly in plans and logs.
pub(crate) fn native(p: &Path) -> PathBuf {
    p.components().collect()
}

/// A Windows program directory (`ProgramFiles`, `LOCALAPPDATA`, ...) joined with `sub`:
/// the places installers put tools, found from the environment instead of a hardcoded drive.
#[cfg(windows)]
pub(crate) fn windows_dirs(vars: &[&str], sub: &str) -> Vec<PathBuf> {
    vars.iter()
        .filter_map(std::env::var_os)
        .map(|d| PathBuf::from(d).join(sub))
        .collect()
}

/// A version requirement as a command-line suffix: `1.2.3` becomes `==1.2.3`; anything that
/// already starts with an operator is kept.
pub(crate) fn pep440_req(v: &str) -> String {
    if v.starts_with(['=', '<', '>', '~', '!']) {
        v.to_string()
    } else {
        format!("=={v}")
    }
}

/// The environment commands run with: the context's, plus a usable `PATH` and `HOME`.
pub(crate) fn command_env(ctx: &Ctx, prefix: Option<&Path>) -> BTreeMap<String, String> {
    let mut env = ctx.env.clone();
    let mut parts: Vec<String> = Vec::new();
    if let Some(p) = prefix {
        parts.push(p.to_string_lossy().into_owned());
    }
    if let Some(p) = env.get("PATH").filter(|p| !p.is_empty()) {
        parts.push(p.clone());
    }
    parts.push(SYSTEM_PATH.to_string());
    let sep = if cfg!(windows) { ";" } else { ":" };
    env.insert("PATH".into(), parts.join(sep));
    if !env.contains_key("HOME") && !ctx.home.as_os_str().is_empty() {
        env.insert("HOME".into(), ctx.home.to_string_lossy().into_owned());
    }
    env
}

/// Run exactly `action.argv`, write `<pkg>.<action>.log` under the run's log dir.
pub(crate) fn exec_action(
    ctx: &Ctx,
    action: &Action,
    prefix: Option<&Path>,
    extra_env: &[(&str, &str)],
) -> Result<Outcome> {
    exec_action_ok(ctx, action, prefix, extra_env, &[])
}

/// As [`exec_action`], counting the exit statuses in `also_ok` as success (a package manager
/// that exits non-zero for "already installed").
pub(crate) fn exec_action_ok(
    ctx: &Ctx,
    action: &Action,
    prefix: Option<&Path>,
    extra_env: &[(&str, &str)],
    also_ok: &[i32],
) -> Result<Outcome> {
    if ctx.dry_run {
        return Ok(Outcome {
            success: true,
            log: None,
        });
    }
    let mut cmd = Cmd::from_argv(&action.argv)
        .ok_or_else(|| ProviderError::Other("empty argv".into()))?
        .envs(&command_env(ctx, prefix));
    for (k, v) in extra_env {
        cmd = cmd.env(*k, *v);
    }
    let out = ctx.runner.run(&cmd)?;
    let stem = match action.ops.as_slice() {
        [one] => one.spec.name.replace(['/', '\\'], "_"),
        _ => "batch".to_string(),
    };
    let kind = format!("{:?}", action.kind).to_lowercase();
    let path = ctx.log_dir.join(format!("{stem}.{kind}.log"));
    let text = format!(
        "$ {}\n{}{}# exit status {}\n",
        action.argv.join(" "),
        out.stdout,
        out.stderr,
        out.status
    );
    std::fs::create_dir_all(&ctx.log_dir)
        .and_then(|()| std::fs::write(&path, text))
        .map_err(|e| ProviderError::Other(format!("cannot write {}: {e}", path.display())))?;
    Ok(Outcome {
        success: out.success() || also_ok.contains(&out.status),
        log: Some(path),
    })
}

/// `CARGO_NET_GIT_FETCH_WITH_CLI=true` for every cargo command, unless the user's environment
/// already says something. cargo's built-in libgit2 cannot use the ssh agent or a gitconfig
/// `url.<ssh>.insteadOf` rewrite ("no authentication methods succeeded"); the `git` CLI can.
fn fetch_with_cli(ctx: &Ctx) -> Option<&'static str> {
    (!ctx.env.contains_key(FETCH_WITH_CLI)).then_some("true")
}

fn cargo_home(home: &Path, env: &BTreeMap<String, String>) -> PathBuf {
    match env.get("CARGO_HOME").filter(|v| !v.is_empty()) {
        Some(c) => PathBuf::from(c),
        None => home.join(".cargo"),
    }
}

fn resolve_bin(home: &Path, env: &BTreeMap<String, String>) -> Option<PathBuf> {
    first_file([
        cargo_home(home, env).join("bin/cargo"),
        home.join(".cargo/bin/cargo"),
        PathBuf::from("/opt/homebrew/bin/cargo"),
        PathBuf::from("/usr/local/bin/cargo"),
        PathBuf::from("/usr/bin/cargo"),
    ])
}

#[derive(Debug, Clone)]
pub struct CargoProvider {
    bin: PathBuf,
}

impl Default for CargoProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl CargoProvider {
    /// Plans a bare `cargo` (not absolute): fine for `plan -v` previews, not for `exec`.
    pub fn new() -> Self {
        CargoProvider {
            bin: PathBuf::from("cargo"),
        }
    }

    pub fn with_bin(bin: impl Into<PathBuf>) -> Self {
        CargoProvider { bin: bin.into() }
    }

    /// Resolve cargo from the context (never `PATH`); falls back to a bare `cargo`.
    pub fn for_ctx(ctx: &Ctx) -> Self {
        match resolve_bin(&ctx.home, &ctx.env) {
            Some(b) => Self::with_bin(b),
            None => Self::new(),
        }
    }
}

impl Provider for CargoProvider {
    fn id(&self) -> &'static str {
        "cargo"
    }

    fn caps(&self) -> Caps {
        Caps {
            batch_install: false,
            exact_version: Support::Yes,
            pin: false,
            needs_root: false,
            uninstall: true,
            exclusive_lock: true,
        }
    }

    fn availability(&self, facts: &Facts) -> Availability {
        availability(Path::new(&facts.home), &BTreeMap::new())
    }

    fn availability_in(&self, ctx: &Ctx, _facts: &Facts) -> Availability {
        availability(&ctx.home, &ctx.env)
    }

    fn installed(&self, ctx: &Ctx) -> Result<BTreeMap<String, Installed>> {
        if let Ok(text) =
            std::fs::read_to_string(cargo_home(&ctx.home, &ctx.env).join(".crates2.json"))
            && let Some(map) = parse_crates2(&text)
        {
            return Ok(with_path_revs(ctx, map));
        }
        let bin = resolve_bin(&ctx.home, &ctx.env).ok_or_else(|| ProviderError::Unavailable {
            provider: "cargo".into(),
            reason: "cargo not found".into(),
        })?;
        let mut cmd = Cmd::new(&bin)
            .args(["install", "--list"])
            .envs(&command_env(ctx, bin.parent()));
        if let Some(v) = fetch_with_cli(ctx) {
            cmd.env.insert(FETCH_WITH_CLI.into(), v.into());
        }
        cmd.env.insert(
            "CARGO_HOME".into(),
            cargo_home(&ctx.home, &ctx.env)
                .to_string_lossy()
                .into_owned(),
        );
        let out = ctx.runner.run(&cmd)?;
        if !out.success() {
            return Err(ProviderError::CommandFailed {
                command: cmd.line(),
                status: out.status,
            });
        }
        Ok(with_path_revs(ctx, parse_install_list(&out.stdout)))
    }

    fn latest(&self, ctx: &Ctx, specs: &[Spec]) -> Result<BTreeMap<String, Latest>> {
        let mut map = BTreeMap::new();
        // A local crate's "latest" is its working tree: no network, no cargo.
        for s in specs {
            if let Some(dir) = pathsrc::source_dir(s)
                && let Some(version) = pathsrc::source_version(ctx, &dir)
            {
                map.insert(s.name.clone(), Latest { version });
            }
        }
        // A git crate tracking a branch: its "latest" is the branch tip (unknown offline).
        for s in specs {
            if let (Some(url), Some(branch)) = (s.get("git"), s.get("branch"))
                && !s.opts.contains_key("path")
                && !s.opts.contains_key("rev")
                && let Some(tip) = branch_tip(ctx, url, branch)
            {
                map.insert(s.name.clone(), Latest { version: tip });
            }
        }
        let Some(bin) = resolve_bin(&ctx.home, &ctx.env) else {
            return Ok(map);
        };
        if ctx.offline {
            return Ok(map);
        }
        for s in specs {
            if s.opts.contains_key("git") || s.opts.contains_key("path") {
                continue;
            }
            let mut cmd = Cmd::new(&bin)
                .args(["search", "--limit", "1", &s.name])
                .envs(&command_env(ctx, bin.parent()));
            if let Some(v) = fetch_with_cli(ctx) {
                cmd.env.insert(FETCH_WITH_CLI.into(), v.into());
            }
            let out = ctx.runner.run(&cmd)?;
            if !out.success() {
                continue;
            }
            // `name = "1.2.3"    # description`
            if let Some(line) = out.stdout.lines().next()
                && let Some((n, rest)) = line.split_once(" = \"")
                && n == s.name
                && let Some((v, _)) = rest.split_once('"')
            {
                map.insert(
                    s.name.clone(),
                    Latest {
                        version: v.to_string(),
                    },
                );
            }
        }
        Ok(map)
    }

    fn built_commit(
        &self,
        ctx: &Ctx,
        spec: &Spec,
    ) -> std::result::Result<crate::BuiltCommit, String> {
        let raw = installed_source(&cargo_home(&ctx.home, &ctx.env), &spec.name)
            .ok_or("it is not in cargo's install record")?;
        installed_commit_of(&raw)
            .map(|c| crate::BuiltCommit {
                commit: c.to_string(),
                dirty: false,
            })
            .ok_or_else(|| "the install record has no git commit".to_string())
    }

    fn commit_contains(
        &self,
        ctx: &Ctx,
        spec: &Spec,
        min_rev: &str,
        commit: &str,
    ) -> crate::Containment {
        match spec.get("git") {
            Some(url) => min_rev_containment(ctx, url, min_rev, commit),
            None => crate::Containment::Unknown("the crate has no `git` url".into()),
        }
    }

    fn commit_on_remote(&self, ctx: &Ctx, spec: &Spec, commit: &str, branch: &str) -> Option<bool> {
        let url = spec.get("git")?;
        let dir = crate::ancestry::mirror(ctx, url).ok()?;
        crate::ancestry::on_remote_via(ctx, &dir, Some(url), commit, branch)
    }

    fn stale_reason(&self, ctx: &Ctx, spec: &Spec) -> Option<String> {
        let wanted = Wanted::of(spec)?;
        let raw = installed_source(&cargo_home(&ctx.home, &ctx.env), &spec.name)?;
        wanted
            .mismatch(&raw)
            .or_else(|| min_rev_reason(ctx, spec, &raw))
    }

    fn plan(&self, ops: &[Op]) -> Result<Vec<Action>> {
        let bin = self.bin.to_string_lossy().into_owned();
        ops.iter()
            .map(|op| {
                let name = &op.spec.name;
                let argv = match op.kind {
                    OpKind::Install | OpKind::Upgrade => {
                        let o = &op.spec.opts;
                        let mut a = Vec::new();
                        #[cfg(unix)]
                        if op.spec.flag("git_fetch_with_cli", false) {
                            a.extend([ENV.to_string(), format!("{FETCH_WITH_CLI}=true")]);
                        }
                        a.extend([bin.clone(), "install".to_string()]);
                        if o.contains_key("git") && o.contains_key("path") {
                            return Err(ProviderError::Other(format!(
                                "cargo: `{name}` sets both `git` and `path`; pick one"
                            )));
                        }
                        if o.get("locked").map(String::as_str) != Some("false") {
                            a.push("--locked".into());
                        }
                        let target = if let Some(dir) = pathsrc::source_dir(&op.spec) {
                            if op.version.is_some() {
                                return Err(ProviderError::Other(format!(
                                    "cargo: `{name}` is installed from a local path; its version comes from the crate"
                                )));
                            }
                            if op.kind == OpKind::Upgrade {
                                a.push("--force".into());
                            }
                            a.extend(["--path".into(), dir.to_string_lossy().into_owned()]);
                            String::new()
                        } else if let Some(git) = o.get("git") {
                            if op.version.is_some() {
                                return Err(ProviderError::Other(format!(
                                    "cargo: `{name}` is installed from git; pin it with rev=, not a version"
                                )));
                            }
                            if op.kind == OpKind::Upgrade {
                                // Replaces an install from another source (a local path, a
                                // fork), which cargo refuses without it.
                                a.push("--force".into());
                            }
                            a.extend(["--git".into(), git.clone()]);
                            if let Some(rev) = o.get("rev") {
                                a.extend(["--rev".into(), rev.clone()]);
                            } else if let Some(branch) = o.get("branch") {
                                a.extend(["--branch".into(), branch.clone()]);
                            }
                            name.clone()
                        } else {
                            match &op.version {
                                Some(v) => format!("{name}@{v}"),
                                None => name.clone(),
                            }
                        };
                        if let Some(f) = o.get("features").filter(|f| !f.is_empty()) {
                            a.extend(["--features".into(), f.clone()]);
                        }
                        if !target.is_empty() {
                            a.push(target);
                        }
                        a
                    }
                    OpKind::Remove => vec![bin.clone(), "uninstall".into(), name.clone()],
                    OpKind::Pin | OpKind::Unpin => {
                        return Err(ProviderError::Other(
                            "cargo cannot pin packages".to_string(),
                        ));
                    }
                };
                Ok(Action {
                    kind: op.kind,
                    ops: vec![op.clone()],
                    argv,
                    needs_root: false,
                })
            })
            .collect()
    }

    fn exec(&self, ctx: &Ctx, action: &Action) -> Result<Outcome> {
        let home = cargo_home(&ctx.home, &ctx.env);
        // `env VAR=1 cargo ...` carries the program at index 2.
        #[cfg(unix)]
        let idx = if action.argv.first().map(String::as_str) == Some(ENV) {
            action
                .argv
                .iter()
                .skip(1)
                .position(|a| !a.contains('='))
                .map_or(0, |i| i + 1)
        } else {
            0
        };
        #[cfg(not(unix))]
        let idx = 0;
        let action = &resolve_bare(action, idx, "cargo", resolve_bin(&ctx.home, &ctx.env))?;
        let bin_dir = Path::new(&action.argv[idx]).parent().map(Path::to_path_buf);
        let home_str = home.to_string_lossy();
        let mut extra: Vec<(&str, &str)> = vec![("CARGO_HOME", &home_str)];
        if let Some(v) = fetch_with_cli(ctx) {
            extra.push((FETCH_WITH_CLI, v));
        }
        // Where the plan has no `env VAR=1` prefix (Windows), the variable goes in the process
        // environment.
        if cfg!(not(unix))
            && action
                .ops
                .iter()
                .any(|o| o.spec.flag("git_fetch_with_cli", false))
        {
            extra.push((FETCH_WITH_CLI, "true"));
        }
        let out = exec_action(ctx, action, bin_dir.as_deref(), &extra)?;
        if !out.success && !ctx.dry_run && action.argv.iter().any(|a| a == "--locked") {
            let text = out
                .log
                .as_ref()
                .and_then(|l| std::fs::read_to_string(l).ok())
                .unwrap_or_default();
            if is_compile_error(&text) {
                return Err(ProviderError::Other(format!(
                    "`{}` failed to compile with the crate's locked dependencies; an old \
                     lockfile may not build with the current rustc. Try `locked = false` in \
                     [providers.cargo]{}",
                    action.argv.join(" "),
                    out.log
                        .map(|l| format!(" (log: {})", l.display()))
                        .unwrap_or_default()
                )));
            }
        }
        if out.success && !ctx.dry_run {
            for op in &action.ops {
                if matches!(op.kind, OpKind::Install | OpKind::Upgrade)
                    && let Some(m) = op.spec.get("min_rev")
                    && let Some(url) = op.spec.get("git")
                    && let Some(raw) = installed_source(&home, &op.spec.name)
                    && let Some(reached) = installed_commit_of(&raw)
                {
                    let c = min_rev_containment(ctx, url, m, reached);
                    crate::ancestry::require(&op.spec.name, m, reached, c)?;
                }
            }
            let revs = home.join(REVS_FILE);
            for op in &action.ops {
                match op.kind {
                    OpKind::Remove => pathsrc::forget_rev(&revs, &op.spec.name),
                    _ => {
                        if let Some(dir) = pathsrc::source_dir(&op.spec)
                            && let Some(v) = pathsrc::source_version(ctx, &dir)
                        {
                            pathsrc::record_rev(&revs, &op.spec.name, &v);
                        }
                    }
                }
            }
        }
        Ok(out)
    }

    fn bins(&self, ctx: &Ctx, installed: &BTreeMap<String, Installed>) -> Result<Vec<BinEntry>> {
        let home = cargo_home(&ctx.home, &ctx.env);
        let Ok(text) = std::fs::read_to_string(home.join(".crates2.json")) else {
            return Ok(Vec::new());
        };
        let json: serde_json::Value = serde_json::from_str(&text)
            .map_err(|e| ProviderError::Other(format!(".crates2.json is not valid JSON: {e}")))?;
        let mut out = Vec::new();
        if let Some(installs) = json.get("installs").and_then(|v| v.as_object()) {
            for (key, entry) in installs {
                let Some(name) = key.split(' ').next() else {
                    continue;
                };
                if !installed.contains_key(name) {
                    continue;
                }
                for b in entry
                    .get("bins")
                    .and_then(|b| b.as_array())
                    .into_iter()
                    .flatten()
                    .filter_map(|b| b.as_str())
                {
                    out.push(BinEntry {
                        package: name.to_string(),
                        bin: b.to_string(),
                        path: home.join("bin").join(b),
                    });
                }
            }
        }
        out.sort_by(|a, b| (&a.package, &a.bin).cmp(&(&b.package, &b.bin)));
        Ok(out)
    }
}

/// The raw install source of crate `name` (`git+https://...#<sha>`, `path+file:///...`,
/// `registry+...`) from `.crates2.json`, or `.crates.toml` when that is missing. `None`: not
/// installed, or neither file can be read.
fn installed_source(cargo_home: &Path, name: &str) -> Option<String> {
    let of_key = |key: &str| -> Option<String> {
        let mut it = key.splitn(3, ' ');
        if it.next()? != name {
            return None;
        }
        it.next()?;
        Some(it.next()?.trim_matches(['(', ')']).to_string())
    };
    if let Ok(text) = std::fs::read_to_string(cargo_home.join(".crates2.json"))
        && let Ok(json) = serde_json::from_str::<serde_json::Value>(&text)
        && let Some(installs) = json.get("installs").and_then(|v| v.as_object())
    {
        return installs.keys().find_map(|k| of_key(k));
    }
    // `.crates.toml`: `[v1]` then `"name 1.0.0 (source)" = ["bin"]`.
    let text = std::fs::read_to_string(cargo_home.join(".crates.toml")).ok()?;
    text.lines().find_map(|l| {
        let key = l.trim().strip_prefix('"')?.split_once('"')?.0;
        of_key(key)
    })
}

/// The commit of a git install record (`git+<url>?branch=b#<commit>`).
fn installed_commit_of(raw: &str) -> Option<&str> {
    let sha = raw.strip_prefix("git+")?.split_once('#')?.1;
    (!sha.is_empty()).then_some(sha)
}

/// Does `commit` contain `min_rev`, asked of the mirror of the crate's `git` url?
fn min_rev_containment(
    ctx: &Ctx,
    url: &str,
    min_rev: &str,
    commit: &str,
) -> crate::ancestry::Containment {
    use crate::ancestry::{Containment, contains_via, mirror};
    match mirror(ctx, url) {
        Ok(dir) => contains_via(ctx, &dir, Some(url), min_rev, commit),
        Err(e) => Containment::Unknown(e.to_string()),
    }
}

/// Why the install recorded as `raw` does not contain the spec's `min_rev`.
fn min_rev_reason(ctx: &Ctx, spec: &Spec, raw: &str) -> Option<String> {
    let (m, url) = (spec.get("min_rev")?, spec.get("git")?);
    let commit = installed_commit_of(raw)?;
    crate::ancestry::stale_reason(
        &spec.name,
        m,
        commit,
        min_rev_containment(ctx, url, m, commit),
    )
}

/// The sha `refs/heads/<branch>` points at on the remote `url`, or `None` when it cannot be
/// known: offline, no git, or an unreachable remote or missing branch. Never prompts.
fn branch_tip(ctx: &Ctx, url: &str, branch: &str) -> Option<String> {
    if ctx.offline {
        return None;
    }
    let git = crate::git::resolve_bin(&ctx.home)?;
    let mut cmd = Cmd::new(&git)
        .args(["ls-remote", url, &format!("refs/heads/{branch}")])
        .envs(&command_env(ctx, git.parent()));
    cmd.env.insert("GIT_TERMINAL_PROMPT".into(), "0".into());
    let out = ctx.runner.run(&cmd).ok().filter(|o| o.success())?;
    let sha = out.stdout.lines().next()?.split_whitespace().next()?;
    (sha.len() >= 7 && sha.bytes().all(|b| b.is_ascii_hexdigit())).then(|| sha.to_string())
}

/// What a spec declares about where its crate comes from (`git` or `path`).
enum Wanted {
    Git {
        url: String,
        rev: Option<String>,
        branch: Option<String>,
    },
    Path(PathBuf),
}

impl Wanted {
    fn of(spec: &Spec) -> Option<Wanted> {
        if let Some(dir) = pathsrc::source_dir(spec) {
            return Some(Wanted::Path(dir));
        }
        Some(Wanted::Git {
            url: spec.get("git")?.to_string(),
            rev: spec.get("rev").map(str::to_string),
            branch: spec.get("branch").map(str::to_string),
        })
    }

    fn describe(&self) -> String {
        match self {
            Wanted::Git { url, rev, branch } => {
                let n = normalize_git_url(url);
                let short = n.strip_prefix("github.com/").unwrap_or(&n);
                match (rev, branch) {
                    (Some(r), _) => format!("git {short}@{}", &r[..r.len().min(7)]),
                    (None, Some(b)) => format!("git {short} branch {b}"),
                    (None, None) => format!("git {short}"),
                }
            }
            Wanted::Path(p) => format!("path {}", p.display()),
        }
    }

    /// Why an install from `raw` is not what the spec declares, or `None` when it is.
    fn mismatch(&self, raw: &str) -> Option<String> {
        let differs = match self {
            Wanted::Path(dir) => match raw.strip_prefix("path+file://") {
                Some(_) => !same_dir(Path::new(&file_url_path(raw)), dir),
                None => true,
            },
            Wanted::Git { url, rev, branch } => match raw.strip_prefix("git+") {
                None => true,
                Some(g) => {
                    let (before, sha) = g.split_once('#').unwrap_or((g, ""));
                    let (inst_url, query) = before.split_once('?').unwrap_or((before, ""));
                    let inst_rev = query
                        .split('&')
                        .find_map(|kv| kv.strip_prefix("rev="))
                        .unwrap_or("");
                    let inst_branch = query
                        .split('&')
                        .find_map(|kv| kv.strip_prefix("branch="))
                        .unwrap_or("");
                    normalize_git_url(inst_url) != normalize_git_url(url)
                        || branch.as_ref().is_some_and(|b| inst_branch != b)
                        || rev.as_ref().is_some_and(|r| {
                            let matches = |s: &str| {
                                !s.is_empty() && (s.starts_with(r.as_str()) || r.starts_with(s))
                            };
                            // Nothing recorded to compare with: leave it alone.
                            (!sha.is_empty() || !inst_rev.is_empty())
                                && !matches(sha)
                                && !matches(inst_rev)
                        })
                }
            },
        };
        differs.then(|| format!("installed from {raw}, repo wants {}", self.describe()))
    }
}

/// The local path inside a `path+file://` / `file://` url: percent-escapes decoded and, for
/// the `/C:/...` drive form, the slash before the drive letter dropped. `/Users/x` is unchanged.
fn file_url_path(url: &str) -> String {
    let rest = url
        .strip_prefix("path+file://")
        .or_else(|| url.strip_prefix("file://"))
        .unwrap_or(url);
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2]))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    let decoded = String::from_utf8_lossy(&out).into_owned();
    let b = decoded.as_bytes();
    if b.len() >= 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b':' {
        decoded[1..].to_string()
    } else {
        decoded
    }
}

fn same_dir(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| match dots_core::paths::canonicalize(p) {
        Ok(c) => c.to_string_lossy().into_owned(),
        Err(_) => p.to_string_lossy().into_owned(),
    };
    // Lexical form: forward slashes, no trailing slash, and on Windows case-insensitive.
    let lex = |p: &Path| {
        let s = norm(p).replace('\\', "/");
        let s = s.trim_end_matches('/').to_string();
        if cfg!(windows) { s.to_lowercase() } else { s }
    };
    lex(a) == lex(b)
}

/// `host/owner/repo` for any spelling of a git url: `https://`, `ssh://git@`, `git@host:`,
/// with or without `.git` and a trailing slash, case-insensitive.
fn normalize_git_url(url: &str) -> String {
    let u = url.trim().trim_start_matches("git+");
    let u = match u.split_once("://") {
        Some((_, rest)) => rest.to_string(),
        // scp-like `git@github.com:owner/repo`
        None => u.replacen(':', "/", 1),
    };
    let u = u.rsplit_once('@').map_or(u.as_str(), |(_, rest)| rest);
    u.trim_end_matches('/')
        .trim_end_matches(".git")
        .trim_end_matches('/')
        .to_lowercase()
}

/// Does cargo output show a rustc compile failure (as opposed to a network or resolve error)?
fn is_compile_error(text: &str) -> bool {
    text.contains("could not compile") || text.lines().any(|l| l.starts_with("error[E"))
}

/// Path-installed crates report `<crate version>.<n>+<rev>` as of their last install.
fn with_path_revs(ctx: &Ctx, mut map: BTreeMap<String, Installed>) -> BTreeMap<String, Installed> {
    let revs = pathsrc::read_revs(&cargo_home(&ctx.home, &ctx.env).join(REVS_FILE));
    for (name, i) in map.iter_mut() {
        if i.source.as_deref().is_some_and(|s| {
            s.starts_with('/')
                || s.as_bytes()
                    .get(1..3)
                    .is_some_and(|d| d[0] == b':' && d[1] == b'/')
        }) && let Some(v) = revs.get(name)
        {
            i.version = v.clone();
        }
    }
    map
}

fn availability(home: &Path, env: &BTreeMap<String, String>) -> Availability {
    match resolve_bin(home, env) {
        Some(bin_path) => Availability::Ready { bin_path },
        None => Availability::Bootstrap {
            pkg: "rustup".into(),
        },
    }
}

/// Parse `.crates2.json`: keys are `name version (source)`.
fn parse_crates2(text: &str) -> Option<BTreeMap<String, Installed>> {
    let json: serde_json::Value = serde_json::from_str(text).ok()?;
    let installs = json.get("installs")?.as_object()?;
    let mut map = BTreeMap::new();
    for key in installs.keys() {
        let mut it = key.splitn(3, ' ');
        let (Some(name), Some(version)) = (it.next(), it.next()) else {
            continue;
        };
        let source = it.next().map(|s| s.trim_matches(['(', ')'])).and_then(|s| {
            if s.starts_with("registry+") || s.starts_with("sparse+") {
                None
            } else {
                Some(match s.strip_prefix("git+") {
                    Some(g) => g.to_string(),
                    None if s.starts_with("path+file://") => file_url_path(s),
                    None => s.to_string(),
                })
            }
        });
        map.insert(
            name.to_string(),
            Installed {
                version: version.to_string(),
                pinned: false,
                source,
            },
        );
    }
    Some(map)
}

/// A copy of `action` whose `argv[idx]`, when it is the bare program name `bare`, is replaced
/// by the resolved absolute binary. Errors when the binary cannot be found.
pub(crate) fn resolve_bare(
    action: &Action,
    idx: usize,
    bare: &str,
    resolved: Option<PathBuf>,
) -> Result<Action> {
    let mut a = action.clone();
    if a.argv.get(idx).map(String::as_str) == Some(bare) {
        let bin = resolved.ok_or_else(|| ProviderError::Unavailable {
            provider: bare.to_string(),
            reason: format!("{bare} not found in its known locations"),
        })?;
        a.argv[idx] = bin.to_string_lossy().into_owned();
    }
    Ok(a)
}

/// Parse `cargo install --list`:
/// `name vX.Y.Z:` or `name vX.Y.Z (source):`, followed by indented binary names.
pub(crate) fn parse_install_list(text: &str) -> BTreeMap<String, Installed> {
    let mut map = BTreeMap::new();
    for line in text.lines() {
        if line.starts_with(char::is_whitespace) || !line.ends_with(':') {
            continue;
        }
        let head = line.trim_end_matches(':');
        let mut it = head.splitn(3, ' ');
        let (Some(name), Some(ver)) = (it.next(), it.next()) else {
            continue;
        };
        let Some(version) = ver.strip_prefix('v') else {
            continue;
        };
        let source = it
            .next()
            .map(|s| s.trim_matches(['(', ')']).to_string())
            .filter(|s| !s.is_empty());
        map.insert(
            name.to_string(),
            Installed {
                version: version.to_string(),
                pinned: false,
                source,
            },
        );
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_install_list() {
        let m = parse_install_list(
            "bottom v0.14.4:\n    btm\nfoo v0.1.0 (https://github.com/x/y#abc123):\n    foo\n",
        );
        assert_eq!(m["bottom"].version, "0.14.4");
        assert_eq!(m["bottom"].source, None);
        assert_eq!(
            m["foo"].source.as_deref(),
            Some("https://github.com/x/y#abc123")
        );
    }

    #[test]
    fn file_url_paths() {
        let f = file_url_path;
        assert_eq!(
            f("path+file:///C:/Users/Ofir/dotfiles/packages/herdr-last-tab"),
            "C:/Users/Ofir/dotfiles/packages/herdr-last-tab"
        );
        assert_eq!(f("path+file:///C:/My%20Dir/x"), "C:/My Dir/x");
        assert_eq!(f("path+file:///Users/x/y"), "/Users/x/y");
        assert_eq!(f("file:///Users/x%20y/z"), "/Users/x y/z");
    }

    #[test]
    fn matching_path_install_is_not_a_mismatch() {
        let dir = tempfile::tempdir().unwrap();
        let w = Wanted::Path(dir.path().to_path_buf());
        let url = |p: &str| {
            format!(
                "path+file://{}",
                if p.starts_with('/') {
                    p.to_string()
                } else {
                    format!("/{p}")
                }
            )
        };
        let p = dots_core::paths::canonicalize(dir.path()).unwrap();
        let p = p.to_string_lossy().replace('\\', "/");
        assert_eq!(w.mismatch(&url(&p)), None);
        assert!(w.mismatch(&url("/nowhere/else")).is_some());
    }
}
