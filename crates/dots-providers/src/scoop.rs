//! The `scoop` provider (Windows user-level package manager).
//!
//! * Packages are named by their scoop app name (`ripgrep`), optionally with a bucket:
//!   `[providers.scoop] bucket = "extras"` (and `bucket_url = "..."` for a bucket scoop does
//!   not know by name). A `scoop bucket add` action precedes the installs that need it.
//! * `installed()` is one `scoop export` call: JSON (`apps[]{Name, Version, Info}`) on current
//!   scoop, `name (v:version) [bucket]` lines on older ones. A held app (`Info` mentions
//!   "Held") is pinned.
//! * `latest()` reads one `scoop status` table (outdated apps), takes the installed version for
//!   the apps it does not list, and asks `scoop info` for what is not installed.
//! * Install runs `scoop install [bucket/]app[@version]`. Scoop cannot move an installed app to
//!   an exact older or newer version in place, so an upgrade to a version is an uninstall (the
//!   app's persisted data stays) followed by that versioned install; an upgrade without one
//!   is `scoop update app`. Pin is `scoop hold`, unpin `scoop unhold`.
//! * scoop never prompts, and "already installed" is success (exit 0).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use dots_facts::Facts;

use crate::cargo::{command_env, exec_action_ok, resolve_bare};
use crate::{
    Action, Availability, BinEntry, Caps, Cmd, Ctx, Installed, Latest, Op, OpKind, Outcome,
    Provider, ProviderError, Result, Spec, Support,
};

/// Where scoop lives: its shims directory under `SCOOP`, else `~/scoop`. Never `PATH`.
fn resolve_bin(ctx_home: &Path, env: &BTreeMap<String, String>) -> Option<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(s) = env.get("SCOOP").filter(|v| !v.is_empty()) {
        roots.push(PathBuf::from(s));
    }
    roots.push(ctx_home.join("scoop"));
    #[cfg(windows)]
    if !env.contains_key("SCOOP") {
        roots.extend(crate::cargo::windows_dirs(&["SCOOP"], ""));
        roots.extend(crate::cargo::windows_dirs(&["USERPROFILE"], "scoop"));
    }
    roots
        .iter()
        .flat_map(|r| {
            ["scoop.cmd", "scoop.exe", "scoop.ps1"]
                .map(|f| r.join("shims").join(f))
                .into_iter()
        })
        .find(|p| p.is_file())
        .map(|p| crate::cargo::native(&p))
}

#[derive(Debug, Clone)]
pub struct ScoopProvider {
    bin: PathBuf,
}

impl Default for ScoopProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl ScoopProvider {
    /// Plans a bare `scoop` (not absolute): fine for previews, not for `exec`.
    pub fn new() -> Self {
        ScoopProvider {
            bin: PathBuf::from("scoop"),
        }
    }

    pub fn with_bin(bin: impl Into<PathBuf>) -> Self {
        ScoopProvider { bin: bin.into() }
    }

    /// Resolve scoop from the context; falls back to a bare `scoop`.
    pub fn for_ctx(ctx: &Ctx) -> Self {
        match resolve_bin(&ctx.home, &ctx.env) {
            Some(b) => Self::with_bin(b),
            None => Self::new(),
        }
    }

    fn bin_for(&self, ctx: &Ctx) -> Result<PathBuf> {
        if self.bin.is_absolute() {
            return Ok(self.bin.clone());
        }
        resolve_bin(&ctx.home, &ctx.env).ok_or_else(|| ProviderError::Unavailable {
            provider: "scoop".into(),
            reason: "scoop not found in its known locations".into(),
        })
    }

    fn query(&self, ctx: &Ctx, args: &[&str]) -> Result<crate::Output> {
        let bin = self.bin_for(ctx)?;
        let mut cmd = Cmd::new(bin)
            .args(args.iter().copied())
            .envs(&command_env(ctx, None));
        cmd.timeout = Some(ctx.query_timeout.max(std::time::Duration::from_secs(120)));
        ctx.runner.run(&cmd)
    }
}

/// `bucket/app[@version]` as scoop is given it.
fn target(spec: &Spec, version: Option<&str>) -> Result<String> {
    let bad = |s: &str| s.is_empty() || s.starts_with('-') || s.contains(char::is_whitespace);
    if bad(&spec.name) {
        return Err(ProviderError::Other(format!(
            "scoop: invalid package name `{}`",
            spec.name
        )));
    }
    let mut t = String::new();
    if let Some(b) = spec.source.as_deref() {
        if bad(b) || b.contains(['/', '@']) {
            return Err(ProviderError::Other(format!(
                "scoop: invalid bucket `{b}` for `{}`",
                spec.name
            )));
        }
        if !spec.name.contains('/') {
            t.push_str(b);
            t.push('/');
        }
    }
    t.push_str(&spec.name);
    if let Some(v) = version {
        if bad(v) || v.contains('@') {
            return Err(ProviderError::Other(format!(
                "scoop: invalid version `{v}` for `{}`",
                spec.name
            )));
        }
        t.push('@');
        t.push_str(v);
    }
    Ok(t)
}

impl Provider for ScoopProvider {
    fn id(&self) -> &'static str {
        "scoop"
    }

    fn caps(&self) -> Caps {
        Caps {
            batch_install: false,
            exact_version: Support::Limited,
            pin: true,
            needs_root: false,
            uninstall: true,
            exclusive_lock: false,
        }
    }

    fn availability(&self, facts: &Facts) -> Availability {
        match resolve_bin(Path::new(&facts.home), &BTreeMap::new()) {
            Some(bin_path) => Availability::Ready { bin_path },
            None => Availability::Unsupported,
        }
    }

    fn availability_in(&self, ctx: &Ctx, _facts: &Facts) -> Availability {
        match resolve_bin(&ctx.home, &ctx.env) {
            Some(bin_path) => Availability::Ready { bin_path },
            None => Availability::Unsupported,
        }
    }

    fn installed(&self, ctx: &Ctx) -> Result<BTreeMap<String, Installed>> {
        let out = self.query(ctx, &["export"])?;
        if !out.success() {
            return Err(ProviderError::CommandFailed {
                command: "scoop export".into(),
                status: out.status,
            });
        }
        Ok(parse_export(&out.stdout))
    }

    fn latest(&self, ctx: &Ctx, specs: &[Spec]) -> Result<BTreeMap<String, Latest>> {
        let mut map = BTreeMap::new();
        if ctx.offline || specs.is_empty() {
            return Ok(map);
        }
        // Outdated apps, from the one status table.
        let status = self.query(ctx, &["status"])?;
        let outdated = if status.success() {
            parse_status(&status.stdout)
        } else {
            BTreeMap::new()
        };
        let installed = self.installed(ctx)?;
        for s in specs {
            if let Some(v) = outdated.get(&s.name) {
                map.insert(s.name.clone(), Latest { version: v.clone() });
            } else if let Some(i) = installed.get(&s.name) {
                // Installed and not listed as outdated: it is the latest.
                map.insert(
                    s.name.clone(),
                    Latest {
                        version: i.version.clone(),
                    },
                );
            } else {
                let t = target(s, None)?;
                let out = self.query(ctx, &["info", &t])?;
                if out.success()
                    && let Some(v) = parse_info_version(&out.stdout)
                {
                    map.insert(s.name.clone(), Latest { version: v });
                }
            }
        }
        Ok(map)
    }

    fn plan(&self, ops: &[Op]) -> Result<Vec<Action>> {
        let bin = self.bin.to_string_lossy().into_owned();
        let mut actions = Vec::new();
        let mut buckets = BTreeSet::new();
        let mk = |kind: OpKind, ops: Vec<Op>, rest: Vec<String>| {
            let mut argv = vec![bin.clone()];
            argv.extend(rest);
            Action {
                kind,
                ops,
                argv,
                needs_root: false,
            }
        };
        for op in ops {
            let name = op.spec.name.clone();
            match op.kind {
                OpKind::Install | OpKind::Upgrade => {
                    let t = target(&op.spec, op.version.as_deref())?;
                    if let Some(b) = op.spec.source.as_deref()
                        && buckets.insert(b.to_string())
                    {
                        let mut add = vec!["bucket".into(), "add".into(), b.to_string()];
                        if let Some(u) = op.spec.get("bucket_url") {
                            add.push(u.to_string());
                        }
                        actions.push(mk(OpKind::Install, Vec::new(), add));
                    }
                    match (op.kind, op.version.is_some()) {
                        (OpKind::Install, _) => {
                            actions.push(mk(op.kind, vec![op.clone()], vec!["install".into(), t]))
                        }
                        // No in-place move to an exact version: reinstall at it.
                        (_, true) => {
                            let one = vec![op.clone()];
                            actions.push(mk(
                                OpKind::Remove,
                                one.clone(),
                                vec!["uninstall".into(), name],
                            ));
                            actions.push(mk(OpKind::Install, one, vec!["install".into(), t]));
                        }
                        (_, false) => {
                            actions.push(mk(op.kind, vec![op.clone()], vec!["update".into(), name]))
                        }
                    }
                }
                OpKind::Remove => actions.push(mk(
                    op.kind,
                    vec![op.clone()],
                    vec!["uninstall".into(), name],
                )),
                OpKind::Pin => {
                    actions.push(mk(op.kind, vec![op.clone()], vec!["hold".into(), name]))
                }
                OpKind::Unpin => {
                    actions.push(mk(op.kind, vec![op.clone()], vec!["unhold".into(), name]))
                }
            }
        }
        Ok(actions)
    }

    fn exec(&self, ctx: &Ctx, action: &Action) -> Result<Outcome> {
        let bin = resolve_bin(&ctx.home, &ctx.env);
        let action = &resolve_bare(action, 0, "scoop", bin)?;
        exec_action_ok(ctx, action, None, &[], &[])
    }

    fn bins(&self, _ctx: &Ctx, _installed: &BTreeMap<String, Installed>) -> Result<Vec<BinEntry>> {
        // scoop puts shims in one directory but does not say which belong to an app.
        Ok(Vec::new())
    }
}

/// `scoop export`: JSON `{"apps":[{"Name","Version","Info"}]}`, else `name (v:ver) [bucket]`
/// lines of older scoops.
fn parse_export(text: &str) -> BTreeMap<String, Installed> {
    let mut map = BTreeMap::new();
    let json_at = text.find('{');
    if let Some(i) = json_at
        && let Ok(v) = serde_json::from_str::<serde_json::Value>(&text[i..])
    {
        for app in v
            .get("apps")
            .and_then(|a| a.as_array())
            .into_iter()
            .flatten()
        {
            let Some(name) = app.get("Name").and_then(|n| n.as_str()) else {
                continue;
            };
            let version = app
                .get("Version")
                .and_then(|n| n.as_str())
                .filter(|v| !v.is_empty())
                .unwrap_or("unknown");
            let held = app
                .get("Info")
                .and_then(|n| n.as_str())
                .is_some_and(|i| i.contains("Held"));
            map.entry(name.to_string()).or_insert(Installed {
                version: version.to_string(),
                pinned: held,
                source: app
                    .get("Source")
                    .and_then(|s| s.as_str())
                    .filter(|s| !s.is_empty())
                    .map(String::from),
            });
        }
        return map;
    }
    for line in text.lines() {
        // `git (v:2.47.1.windows.1) *global* [main]`
        let Some((name, rest)) = line.trim().split_once(" (") else {
            continue;
        };
        let Some((ver, tail)) = rest.split_once(')') else {
            continue;
        };
        let ver = ver.strip_prefix("v:").unwrap_or(ver).trim();
        let bucket = tail
            .rsplit_once('[')
            .and_then(|(_, b)| b.strip_suffix(']'))
            .map(String::from);
        if name.is_empty() || name.contains(char::is_whitespace) || ver.is_empty() {
            continue;
        }
        map.entry(name.to_string()).or_insert(Installed {
            version: ver.to_string(),
            pinned: false,
            source: bucket,
        });
    }
    map
}

/// The `scoop status` table (`Name  Installed Version  Latest Version  ...`): app to latest
/// version. Rows: name, installed, latest, then optional columns.
fn parse_status(text: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let mut rows = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("----") {
            rows = true;
            continue;
        }
        if !rows || t.is_empty() {
            continue;
        }
        let mut it = t.split_whitespace();
        if let (Some(name), Some(_installed), Some(latest)) = (it.next(), it.next(), it.next()) {
            map.insert(name.to_string(), latest.to_string());
        }
    }
    map
}

/// The `Version : 1.2.3` line of `scoop info`.
fn parse_info_version(text: &str) -> Option<String> {
    text.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        (k.trim() == "Version")
            .then(|| v.trim().to_string())?
            .into()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_json_gives_versions_and_holds() {
        let m = parse_export(
            r#"{"buckets":[{"Name":"main"}],"apps":[{"Info":"Held package","Source":"main","Name":"ripgrep","Version":"14.1.0"},{"Info":"","Source":"extras","Name":"x","Version":""}]}"#,
        );
        assert_eq!(m["ripgrep"].version, "14.1.0");
        assert!(m["ripgrep"].pinned);
        assert_eq!(m["ripgrep"].source.as_deref(), Some("main"));
        assert_eq!(m["x"].version, "unknown");
        assert!(!m["x"].pinned);
    }

    #[test]
    fn export_text_of_older_scoop() {
        let m = parse_export("git (v:2.47.1.windows.1) *global* [main]\n7zip (24.09) [main]\n");
        assert_eq!(m["git"].version, "2.47.1.windows.1");
        assert_eq!(m["git"].source.as_deref(), Some("main"));
        assert_eq!(m["7zip"].version, "24.09");
    }

    #[test]
    fn status_table_lists_the_outdated() {
        let t = "Scoop is up to date.\nName    Installed Version Latest Version Missing Dependencies Info\n----    ----------------- -------------- -------------------- ----\nripgrep 14.0.0            14.1.0\n";
        let m = parse_status(t);
        assert_eq!(m["ripgrep"], "14.1.0");
        assert_eq!(m.len(), 1);
    }

    #[test]
    fn info_version_line() {
        assert_eq!(
            parse_info_version("Name        : ripgrep\nVersion     : 14.1.0\n"),
            Some("14.1.0".into())
        );
    }
}
