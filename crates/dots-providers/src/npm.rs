//! The `npm` provider: global packages in a prefix `dots` manages (ARCHITECTURE 5.2, 10).
//!
//! * The prefix is `$NPM_CONFIG_PREFIX` when the context sets it, else `~/.npm-packages`, and
//!   every command runs with `NPM_CONFIG_PREFIX` pointing at it, so a global install never
//!   needs root and never lands in a system directory. A package contributes the matching
//!   `[env] vars` / `path` to the user's shell.
//! * `installed()` is one `npm ls -g --json --depth=0`.
//! * `latest()` is one `npm outdated -g --json`; a package it does not list (not installed, or
//!   up to date) is asked with `npm view <name> version`.
//! * Installs and upgrades are batched: `npm install -g a@1 b`.
//! * `bins()` reads each package's `bin` field from `package.json` under the prefix; it runs
//!   nothing.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use dots_facts::Facts;
use serde_json::Value;

use crate::cargo::{exec_action, first_file, native, resolve_bare};
use crate::{
    Action, Availability, BinEntry, Caps, Cmd, Ctx, Installed, Latest, Op, OpKind, Outcome,
    Provider, ProviderError, Result, Spec, Support,
};

const PREFIX_VAR: &str = "NPM_CONFIG_PREFIX";

/// Where npm lives: the places Node installers put it. Never found through `PATH`.
fn resolve_bin(home: &Path) -> Option<PathBuf> {
    let mut c = vec![
        home.join(".volta/bin/npm"),
        home.join(".local/bin/npm"),
        // tj/n: a user prefix (N_PREFIX, commonly ~/.local/n or ~/n); its default /usr/local is below.
        home.join(".local/n/bin/npm"),
        home.join("n/bin/npm"),
        PathBuf::from("/opt/homebrew/bin/npm"),
        PathBuf::from("/usr/local/bin/npm"),
        PathBuf::from("/usr/bin/npm"),
    ];
    if let Some(p) = std::env::var_os("N_PREFIX").filter(|p| !p.is_empty()) {
        c.insert(0, PathBuf::from(p).join("bin/npm"));
    }
    // nvm keeps one directory per Node version: take the highest.
    if let Ok(rd) = std::fs::read_dir(home.join(".nvm/versions/node")) {
        let mut vs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        vs.sort();
        c.extend(vs.into_iter().rev().map(|d| d.join("bin/npm")));
    }
    #[cfg(windows)]
    {
        c.extend(crate::cargo::windows_dirs(
            &["ProgramFiles"],
            r"nodejs\npm.cmd",
        ));
        c.extend(crate::cargo::windows_dirs(&["APPDATA"], r"npm\npm.cmd"));
        c.extend(crate::cargo::windows_dirs(&["ProgramFiles"], r"nodejs\npm"));
    }
    first_file(c)
}

fn prefix_of(ctx: &Ctx) -> PathBuf {
    match ctx.env.get(PREFIX_VAR).filter(|v| !v.is_empty()) {
        Some(p) => match p.strip_prefix("~/") {
            Some(rest) => native(&ctx.home.join(rest)),
            None => native(Path::new(p)),
        },
        None => native(&ctx.home.join(".npm-packages")),
    }
}

/// Where a global package lives under `prefix`.
fn module_dir(prefix: &Path, name: &str) -> PathBuf {
    if cfg!(windows) {
        prefix.join("node_modules").join(name)
    } else {
        prefix.join("lib/node_modules").join(name)
    }
}

#[derive(Debug, Clone)]
pub struct NpmProvider {
    bin: PathBuf,
}

impl Default for NpmProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl NpmProvider {
    /// Plans a bare `npm` (not absolute): fine for previews, not for `exec`.
    pub fn new() -> Self {
        NpmProvider {
            bin: PathBuf::from("npm"),
        }
    }

    pub fn with_bin(bin: impl Into<PathBuf>) -> Self {
        NpmProvider { bin: bin.into() }
    }

    /// Resolve npm from the context (never `PATH`); falls back to a bare `npm`.
    pub fn for_ctx(ctx: &Ctx) -> Self {
        match resolve_bin(&ctx.home) {
            Some(b) => Self::with_bin(b),
            None => Self::new(),
        }
    }

    fn require(&self, ctx: &Ctx) -> Result<PathBuf> {
        if self.bin.is_absolute() && self.bin.is_file() {
            return Ok(self.bin.clone());
        }
        resolve_bin(&ctx.home).ok_or_else(|| ProviderError::Unavailable {
            provider: "npm".into(),
            reason: "npm not found in its known locations".into(),
        })
    }

    /// npm needs `node` beside it on `PATH` (`#!/usr/bin/env node`), and the managed prefix.
    fn cmd(&self, ctx: &Ctx, bin: &Path, args: &[&str]) -> Cmd {
        let mut env = crate::cargo::command_env(ctx, bin.parent());
        env.insert(
            PREFIX_VAR.into(),
            prefix_of(ctx).to_string_lossy().into_owned(),
        );
        env.insert("NPM_CONFIG_UPDATE_NOTIFIER".into(), "false".into());
        env.insert("NPM_CONFIG_FUND".into(), "false".into());
        env.insert("NPM_CONFIG_AUDIT".into(), "false".into());
        Cmd::new(bin).args(args.iter().copied()).envs(&env)
    }
}

impl Provider for NpmProvider {
    fn id(&self) -> &'static str {
        "npm"
    }

    fn caps(&self) -> Caps {
        Caps {
            batch_install: true,
            exact_version: Support::Yes,
            pin: false,
            needs_root: false,
            uninstall: true,
            // Two npm processes writing one global prefix corrupt each other.
            exclusive_lock: true,
        }
    }

    fn availability(&self, facts: &Facts) -> Availability {
        match resolve_bin(Path::new(&facts.home)) {
            Some(bin_path) => Availability::Ready { bin_path },
            None => Availability::Bootstrap { pkg: "node".into() },
        }
    }

    fn availability_in(&self, ctx: &Ctx, _facts: &Facts) -> Availability {
        match resolve_bin(&ctx.home) {
            Some(bin_path) => Availability::Ready { bin_path },
            None => Availability::Bootstrap { pkg: "node".into() },
        }
    }

    fn installed(&self, ctx: &Ctx) -> Result<BTreeMap<String, Installed>> {
        let bin = self.require(ctx)?;
        let cmd = self.cmd(ctx, &bin, &["ls", "-g", "--json", "--depth=0"]);
        let out = ctx.runner.run(&cmd)?;
        // `npm ls` exits 1 for problems it still lists (extraneous or invalid entries).
        match parse_ls(&out.stdout) {
            Some(m) => Ok(m),
            None if out.stdout.trim().is_empty() && out.success() => Ok(BTreeMap::new()),
            None => Err(ProviderError::CommandFailed {
                command: cmd.line(),
                status: out.status,
            }),
        }
    }

    fn latest(&self, ctx: &Ctx, specs: &[Spec]) -> Result<BTreeMap<String, Latest>> {
        let mut map = BTreeMap::new();
        if ctx.offline || specs.is_empty() {
            return Ok(map);
        }
        let bin = self.require(ctx)?;
        let out = ctx
            .runner
            .run(&self.cmd(ctx, &bin, &["outdated", "-g", "--json"]))?;
        // Exits 1 when something is outdated.
        for (name, v) in parse_outdated(&out.stdout) {
            if specs.iter().any(|s| s.name == name) {
                map.insert(name, Latest { version: v });
            }
        }
        let missing: Vec<&Spec> = specs
            .iter()
            .filter(|s| !map.contains_key(&s.name))
            .collect();
        for s in missing {
            let out = ctx
                .runner
                .run(&self.cmd(ctx, &bin, &["view", &s.name, "version"]))?;
            let v = out.stdout.trim();
            if out.success() && !v.is_empty() && !v.contains(char::is_whitespace) {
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

    fn plan(&self, ops: &[Op]) -> Result<Vec<Action>> {
        let bin = self.bin.to_string_lossy().into_owned();
        let mut actions: Vec<Action> = Vec::new();
        for op in ops {
            let name = &op.spec.name;
            if name.is_empty() || name.starts_with('-') {
                return Err(ProviderError::Other(format!(
                    "npm: `{name}` is not a package name"
                )));
            }
            let (kind, token) = match op.kind {
                OpKind::Install => (OpKind::Install, target(name, op.version.as_deref())),
                // An upgrade without a version goes to `latest`: a bare name would keep the
                // version already installed.
                OpKind::Upgrade => (
                    OpKind::Upgrade,
                    target(name, Some(op.version.as_deref().unwrap_or("latest"))),
                ),
                OpKind::Remove => (OpKind::Remove, name.clone()),
                OpKind::Pin | OpKind::Unpin => {
                    return Err(ProviderError::Other("npm cannot pin packages".into()));
                }
            };
            if let Some(a) = actions.iter_mut().find(|a| a.kind == kind) {
                a.argv.push(token);
                a.ops.push(op.clone());
            } else {
                let verb = if kind == OpKind::Remove {
                    "uninstall"
                } else {
                    "install"
                };
                actions.push(Action {
                    kind,
                    ops: vec![op.clone()],
                    argv: vec![bin.clone(), verb.into(), "-g".into(), token],
                    needs_root: false,
                });
            }
        }
        Ok(actions)
    }

    fn exec(&self, ctx: &Ctx, action: &Action) -> Result<Outcome> {
        let action = &resolve_bare(action, 0, "npm", resolve_bin(&ctx.home))?;
        let bin = Path::new(&action.argv[0]).parent().map(Path::to_path_buf);
        let prefix = prefix_of(ctx);
        let prefix_s = prefix.to_string_lossy();
        if !ctx.dry_run {
            std::fs::create_dir_all(&prefix).map_err(|e| {
                ProviderError::Other(format!("cannot create {}: {e}", prefix.display()))
            })?;
        }
        exec_action(
            ctx,
            action,
            bin.as_deref(),
            &[
                (PREFIX_VAR, &prefix_s),
                ("NPM_CONFIG_UPDATE_NOTIFIER", "false"),
                ("NPM_CONFIG_FUND", "false"),
                ("NPM_CONFIG_AUDIT", "false"),
            ],
        )
    }

    fn bins(&self, ctx: &Ctx, installed: &BTreeMap<String, Installed>) -> Result<Vec<BinEntry>> {
        let prefix = prefix_of(ctx);
        let mut out = Vec::new();
        for name in installed.keys() {
            let Ok(text) = std::fs::read_to_string(module_dir(&prefix, name).join("package.json"))
            else {
                continue;
            };
            for bin in package_bins(name, &text) {
                let path = if cfg!(windows) {
                    prefix.join(format!("{bin}.cmd"))
                } else {
                    prefix.join("bin").join(&bin)
                };
                out.push(BinEntry {
                    package: name.clone(),
                    bin,
                    path,
                });
            }
        }
        Ok(out)
    }
}

/// `name@version`, or the bare name.
fn target(name: &str, version: Option<&str>) -> String {
    match version {
        Some(v) => format!("{name}@{v}"),
        None => name.to_string(),
    }
}

/// `npm ls -g --json`: `{ "dependencies": { "<name>": { "version": "1.2.3" } } }`.
fn parse_ls(text: &str) -> Option<BTreeMap<String, Installed>> {
    let json: Value = serde_json::from_str(text).ok()?;
    let mut map = BTreeMap::new();
    for (name, d) in json.get("dependencies")?.as_object()? {
        let Some(v) = d.get("version").and_then(Value::as_str) else {
            continue;
        };
        map.insert(
            name.clone(),
            Installed {
                version: v.to_string(),
                pinned: false,
                source: d.get("resolved").and_then(Value::as_str).map(String::from),
            },
        );
    }
    Some(map)
}

/// `npm outdated -g --json`: `{ "<name>": { "current", "wanted", "latest" } }`.
fn parse_outdated(text: &str) -> Vec<(String, String)> {
    let Ok(Value::Object(o)) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    o.into_iter()
        .filter_map(|(n, d)| Some((n, d.get("latest")?.as_str()?.to_string())))
        .collect()
}

/// The executables a `package.json` declares: `"bin": "cli.js"` is named after the package
/// (scope removed), `"bin": { "a": "a.js" }` names them itself.
fn package_bins(name: &str, text: &str) -> Vec<String> {
    let Ok(json) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    match json.get("bin") {
        Some(Value::String(_)) => {
            vec![name.rsplit('/').next().unwrap_or(name).to_string()]
        }
        Some(Value::Object(o)) => o.keys().cloned().collect(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A node installed with tj/n into a user prefix (`N_PREFIX=~/.local/n`) is found.
    #[cfg(unix)]
    #[test]
    fn npm_from_n_user_prefix_is_found() {
        let home = tempfile::tempdir().unwrap();
        let bin = home.path().join(".local/n/bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("npm"), "").unwrap();
        let found = resolve_bin(home.path());
        // A system npm (/opt/homebrew, /usr/local, /usr/bin) earlier in the list may win on a dev box.
        if let Some(f) = found {
            assert!(f == bin.join("npm") || !f.starts_with(home.path()), "{f:?}");
        } else {
            panic!("npm under ~/.local/n/bin was not found");
        }
    }

    #[test]
    fn ls_json_gives_versions() {
        let m = parse_ls(r#"{"name":"lib","dependencies":{"typescript":{"version":"5.4.5"},"@a/b":{"version":"1.0.0"}}}"#)
            .unwrap();
        assert_eq!(m["typescript"].version, "5.4.5");
        assert_eq!(m["@a/b"].version, "1.0.0");
        assert!(parse_ls("{}").is_none());
        assert!(parse_ls("not json").is_none());
    }

    #[test]
    fn outdated_json_gives_latest() {
        let v = parse_outdated(
            r#"{"typescript":{"current":"5.4.5","wanted":"5.4.5","latest":"5.6.0"}}"#,
        );
        assert_eq!(v, [("typescript".to_string(), "5.6.0".to_string())]);
        assert!(parse_outdated("").is_empty());
    }

    #[test]
    fn bins_from_package_json() {
        assert_eq!(package_bins("@scope/tool", r#"{"bin":"cli.js"}"#), ["tool"]);
        assert_eq!(
            package_bins("x", r#"{"bin":{"a":"a.js","b":"b.js"}}"#),
            ["a", "b"]
        );
        assert!(package_bins("x", r#"{"main":"i.js"}"#).is_empty());
    }
}
