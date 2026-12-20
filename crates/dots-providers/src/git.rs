//! The `git` provider: a package is a repository cloned to a destination at a revision.
//!
//! Repositories are registered on the provider ([`GitProvider::repo`]): the logical package
//! name maps to a clone `url` and a `dest`. `Spec::opts` (`url`, `dest`) override per op.
//! `Op::version` is the revision: a tag, a branch, or a commit hash.
//!
//! `installed()` reads each registered clone from disk with ZERO processes: `<dest>/.git/HEAD`
//! (symbolic or detached), the ref file or `packed-refs`, then tags. The version is the tag at
//! HEAD when there is one (a loose lightweight tag, a packed tag, or a packed annotated tag via
//! its peeled `^sha` line), else the full commit hash. A loose annotated tag would need object
//! parsing; it is not detected and the sha is reported instead. No network except in `latest`.
//! A single `Action` is a single command, so checkouts of a commit hash use `/bin/sh -c` with
//! positional arguments (shown verbatim in the plan); tags, branches and "latest" are direct.
//! `exec()` resolves a bare `git` (from [`GitProvider::new`]) through the known locations.
//!
//! A package with `branch` or `build` is a *working copy* (spec `provider-contract`, "Git
//! working copies" and "Git build step"): the clone is the user's, dots only fast-forwards it
//! when it is clean and on the branch, and never resets, stashes, switches or deletes it. Its
//! install and upgrade are ONE action (a shell script that decides at run time, shown verbatim
//! in the plan) that syncs the clone and then runs `build` through the same execution path as
//! a script install ([`crate::script::ScriptProvider::run_logged`]: shell, `DOTS_*`
//! environment, timeout, `<pkg>.build.log`, then `check`). A package with `build` records what
//! it built in `<state>/git-builds.json` (only after the build and `check` succeed), and
//! `installed()` reports that commit.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use dots_facts::Facts;
use serde_json::{Value, json};

use crate::ancestry::{self, Containment};
use crate::cargo::{command_env, exec_action, first_file, resolve_bare};
use crate::script::{Run, ScriptConfig, ScriptEnv, ScriptProvider, shell_quote};
use crate::verify::hex_sha256;
use crate::{
    Action, Availability, BinEntry, Caps, Cmd, Ctx, Installed, Latest, Op, OpKind, Outcome,
    Provider, ProviderError, Result, Spec, Support,
};

pub(crate) fn resolve_bin(home: &Path) -> Option<PathBuf> {
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut c = vec![
        home.join(".nix-profile/bin/git"),
        PathBuf::from("/opt/homebrew/bin/git"),
        PathBuf::from("/usr/local/bin/git"),
        PathBuf::from("/usr/bin/git"),
    ];
    // Git for Windows: machine-wide (`ProgramFiles`) or per-user (`LOCALAPPDATA\Programs`).
    #[cfg(windows)]
    {
        c.extend(crate::cargo::windows_dirs(
            &["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"],
            r"Git\cmd\git",
        ));
        c.extend(crate::cargo::windows_dirs(
            &["LOCALAPPDATA"],
            r"Programs\Git\cmd\git",
        ));
    }
    first_file(c)
}

fn availability(home: &Path) -> Availability {
    match resolve_bin(home) {
        Some(bin_path) => Availability::Ready { bin_path },
        None => Availability::Bootstrap { pkg: "git".into() },
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitRepo {
    pub url: String,
    pub dest: PathBuf,
}

/// The working-copy keys of a git package (`[providers.git]`): `branch` and the build keys.
/// `Spec::opts` carries the same keys under the same names and overrides what was registered.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GitOpts {
    pub branch: Option<String>,
    pub build: Option<String>,
    pub check: Option<String>,
    pub uninstall: Option<String>,
    pub shell: Option<String>,
    pub timeout: Option<String>,
    /// The oldest commit the build may be built from (change `pin-config-dependencies`).
    pub min_rev: Option<String>,
}

impl GitOpts {
    fn from_spec(spec: &Spec, base: &GitOpts) -> GitOpts {
        let pick = |k: &str, b: &Option<String>| spec.get(k).map(str::to_string).or(b.clone());
        GitOpts {
            branch: pick("branch", &base.branch),
            build: pick("build", &base.build),
            check: pick("check", &base.check),
            uninstall: pick("uninstall", &base.uninstall),
            shell: pick("shell", &base.shell),
            timeout: pick("timeout", &base.timeout),
            min_rev: pick("min_rev", &base.min_rev),
        }
    }

    /// A working copy: the user's clone, updated by fast-forward only.
    fn working_copy(&self) -> bool {
        self.branch.is_some() || self.build.is_some()
    }
}

#[derive(Debug, Clone)]
pub struct GitProvider {
    bin: PathBuf,
    repos: BTreeMap<String, GitRepo>,
    opts: BTreeMap<String, GitOpts>,
    /// The runtime environment of a `build` (the `DOTS_*` variables), set by the CLI.
    script_env: ScriptEnv,
    facts: Facts,
}

/// What a package's clone looks like to an upgrade.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Pull {
    /// Clean and on its branch: the upgrade fast-forwards it.
    Yes,
    /// Uncommitted changes (to tracked files).
    LocalChanges,
    /// Another branch (or a detached HEAD) is checked out.
    Other(String),
}

impl Pull {
    /// The plan label of a clone that will not be pulled.
    fn label(&self) -> Option<String> {
        match self {
            Pull::Yes => None,
            Pull::LocalChanges => Some("local changes, not pulled".into()),
            Pull::Other(b) => Some(format!("on {b}, not pulled")),
        }
    }
}

/// What one successful build recorded (`<state>/git-builds.json`).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Receipt {
    commit: String,
    /// The clone had uncommitted changes when the build started.
    dirty: bool,
    dst: String,
    built_at: u64,
    /// Fingerprint of the uncommitted state after the build: a later change is "new local
    /// changes since the build" even when the clone was already dirty.
    state: String,
}

static RECEIPT_LOCK: Mutex<()> = Mutex::new(());

impl Default for GitProvider {
    fn default() -> Self {
        Self::new()
    }
}

fn is_sha(rev: &str) -> bool {
    (7..=40).contains(&rev.len()) && rev.chars().all(|c| c.is_ascii_hexdigit())
}

impl GitProvider {
    /// Plans a bare `git` (not absolute): fine for previews, not for `exec`.
    pub fn new() -> Self {
        Self::with_bin("git")
    }

    pub fn with_bin(bin: impl Into<PathBuf>) -> Self {
        GitProvider {
            bin: bin.into(),
            repos: BTreeMap::new(),
            opts: BTreeMap::new(),
            script_env: ScriptEnv::default(),
            facts: Facts::default(),
        }
    }

    /// The environment a `build` runs in (the `DOTS_*` variables) and the machine facts.
    pub fn with_script_env(mut self, env: ScriptEnv, facts: &Facts) -> Self {
        self.script_env = env;
        self.facts = facts.clone();
        self
    }

    /// Register the working-copy keys of a package (see [`GitOpts`]).
    pub fn working_copy(mut self, name: &str, opts: GitOpts) -> Self {
        self.opts.insert(name.to_string(), opts);
        self
    }

    /// Resolve git from the context (never `PATH`); falls back to a bare `git`.
    pub fn for_ctx(ctx: &Ctx) -> Self {
        match resolve_bin(&ctx.home) {
            Some(b) => Self::with_bin(b),
            None => Self::new(),
        }
    }

    /// Register a managed repository under its package name.
    pub fn repo(mut self, name: &str, url: &str, dest: impl Into<PathBuf>) -> Self {
        self.repos.insert(
            name.to_string(),
            GitRepo {
                url: url.to_string(),
                dest: dest.into(),
            },
        );
        self
    }

    fn opts_for(&self, spec: &Spec) -> GitOpts {
        GitOpts::from_spec(
            spec,
            &self.opts.get(&spec.name).cloned().unwrap_or_default(),
        )
    }

    fn resolve(&self, spec: &Spec) -> Result<GitRepo> {
        let o = &spec.opts;
        let reg = self.repos.get(&spec.name);
        let url = o.get("url").cloned().or_else(|| reg.map(|r| r.url.clone()));
        let dest = o
            .get("dest")
            .map(PathBuf::from)
            .or_else(|| reg.map(|r| r.dest.clone()));
        match (url, dest) {
            (Some(url), Some(dest)) => Ok(GitRepo { url, dest }),
            _ => Err(ProviderError::Other(format!(
                "git: no url/dest known for `{}`",
                spec.name
            ))),
        }
    }
}

impl Provider for GitProvider {
    fn id(&self) -> &'static str {
        "git"
    }

    fn caps(&self) -> Caps {
        Caps {
            batch_install: false,
            exact_version: Support::Yes,
            pin: false,
            needs_root: false,
            uninstall: self
                .opts
                .values()
                .any(|o| o.build.is_some() && o.uninstall.is_some()),
            exclusive_lock: false,
        }
    }

    fn availability(&self, facts: &Facts) -> Availability {
        availability(Path::new(&facts.home))
    }

    fn availability_in(&self, ctx: &Ctx, _facts: &Facts) -> Availability {
        availability(&ctx.home)
    }

    fn installed(&self, ctx: &Ctx) -> Result<BTreeMap<String, Installed>> {
        let mut map = BTreeMap::new();
        let receipts = read_receipts(ctx);
        for (name, repo) in &self.repos {
            let o = self.opts.get(name).cloned().unwrap_or_default();
            if o.build.is_some() {
                // What counts is what was last built, not what is checked out.
                let Some(r) = receipts.get(name) else {
                    continue;
                };
                if Path::new(&r.dst) != repo.dest || !repo.dest.join(".git").exists() {
                    continue;
                }
                if !self.runner(name, &repo.dest, &o)?.check_passes(ctx)? {
                    continue;
                }
                map.insert(
                    name.clone(),
                    Installed {
                        version: version_label(&r.commit, r.dirty),
                        pinned: false,
                        source: Some(r.commit.clone()),
                    },
                );
                continue;
            }
            if let Some((sha, tag)) = read_head(&repo.dest.join(".git")) {
                map.insert(
                    name.clone(),
                    Installed {
                        version: tag.unwrap_or_else(|| sha.clone()),
                        pinned: false,
                        source: Some(sha),
                    },
                );
            }
        }
        Ok(map)
    }

    fn latest(&self, ctx: &Ctx, specs: &[Spec]) -> Result<BTreeMap<String, Latest>> {
        let mut map = BTreeMap::new();
        let Some(bin) = self.bin_for(ctx) else {
            return Ok(map);
        };
        if ctx.offline {
            return Ok(map);
        }
        for s in specs {
            let Ok(repo) = self.resolve(s) else { continue };
            let o = self.opts_for(s);
            // A working copy that would not be pulled is not outdated because of the remote.
            if o.working_copy()
                && repo.dest.join(".git").exists()
                && self.pull_state(ctx, &bin, &repo.dest, &o) != Pull::Yes
            {
                continue;
            }
            let want = o
                .branch
                .as_deref()
                .map_or_else(|| "HEAD".to_string(), |b| format!("refs/heads/{b}"));
            let cmd = Cmd::new(&bin)
                .args(["ls-remote", &repo.url, &want])
                .envs(&command_env(ctx, bin.parent()))
                .env("GIT_TERMINAL_PROMPT", "0");
            let out = ctx.runner.run(&cmd)?;
            if out.success()
                && let Some(sha) = out.stdout.split_whitespace().next()
            {
                map.insert(
                    s.name.clone(),
                    Latest {
                        version: sha.to_string(),
                    },
                );
            }
        }
        Ok(map)
    }

    fn plan(&self, ops: &[Op]) -> Result<Vec<Action>> {
        let git = self.bin.to_string_lossy().into_owned();
        ops.iter()
            .map(|op| {
                let o = self.opts_for(&op.spec);
                if matches!(op.kind, OpKind::Remove) {
                    if o.build.is_some() && o.uninstall.is_some() {
                        return self.uninstall_action(op, &o);
                    }
                    return Err(ProviderError::Other(
                        "git cannot uninstall: delete the clone by hand".into(),
                    ));
                }
                if matches!(op.kind, OpKind::Pin | OpKind::Unpin) {
                    return Err(ProviderError::Other("git cannot pin; set a rev".into()));
                }
                let repo = self.resolve(&op.spec)?;
                if o.working_copy() {
                    return self.working_copy_action(op, &repo, &o);
                }
                let dest = repo.dest.to_string_lossy().into_owned();
                let git = git.clone();
                let s = |x: &str| x.to_string();
                // Two commands in one action need a shell; on Windows that is PowerShell
                // (`& 'git'` is rewritten to the resolved path by `exec`).
                #[cfg(windows)]
                let two_step = |script: String| -> Vec<String> {
                    let (sh, flags) = crate::script::platform_shell();
                    let mut v = vec![sh.to_string_lossy().into_owned()];
                    v.extend(flags.iter().map(|f| f.to_string()));
                    v.push(format!("{script}\nexit $LASTEXITCODE"));
                    v
                };
                #[cfg(windows)]
                let pq = |x: &str| format!("'{}'", x.replace('\'', "''"));
                let argv: Vec<String> = match (op.kind, op.version.as_deref()) {
                    (OpKind::Install, None) => vec![git, s("clone"), repo.url, dest],
                    (OpKind::Install, Some(rev)) if !is_sha(rev) => {
                        vec![git, s("clone"), s("--branch"), s(rev), repo.url, dest]
                    }
                    #[cfg(windows)]
                    (OpKind::Install, Some(rev)) => two_step(format!(
                        "& 'git' clone {u} {d}\nif ($LASTEXITCODE -eq 0) {{ & 'git' -C {d} checkout --detach {r} }}",
                        u = pq(&repo.url),
                        d = pq(&dest),
                        r = pq(rev)
                    )),
                    #[cfg(not(windows))]
                    (OpKind::Install, Some(rev)) => vec![
                        s("/bin/sh"),
                        s("-c"),
                        s(r#""$0" clone "$1" "$2" && "$0" -C "$2" checkout --detach "$3""#),
                        git,
                        repo.url,
                        dest,
                        s(rev),
                    ],
                    (_, None) => vec![git, s("-C"), dest, s("pull"), s("--ff-only")],
                    #[cfg(windows)]
                    (_, Some(rev)) => two_step(format!(
                        "& 'git' -C {d} fetch --tags --force origin\nif ($LASTEXITCODE -eq 0) {{\n  & 'git' -C {d} checkout --detach ('origin/' + {r}) 2>$null\n  if ($LASTEXITCODE -ne 0) {{ & 'git' -C {d} checkout --detach {r} }}\n}}",
                        d = pq(&dest),
                        r = pq(rev)
                    )),
                    #[cfg(not(windows))]
                    (_, Some(rev)) => vec![
                        s("/bin/sh"),
                        s("-c"),
                        s(concat!(
                            r#""$0" -C "$1" fetch --tags --force origin && "#,
                            r#"{ "$0" -C "$1" checkout --detach "origin/$2" 2>/dev/null || "#,
                            r#""$0" -C "$1" checkout --detach "$2"; }"#
                        )),
                        git,
                        dest,
                        s(rev),
                    ],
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
        if let [op] = action.ops.as_slice() {
            let o = self.opts_for(&op.spec);
            if matches!(op.kind, OpKind::Remove) && o.build.is_some() && o.uninstall.is_some() {
                return self.exec_uninstall(ctx, op, &o);
            }
            if o.working_copy() && matches!(op.kind, OpKind::Install | OpKind::Upgrade) {
                return self.exec_working_copy(ctx, action, op, &o);
            }
            // Any other install into a folder that is already there: adopt it or refuse it.
            if matches!(op.kind, OpKind::Install)
                && !ctx.dry_run
                && let Ok(repo) = self.resolve(&op.spec)
                && self.adopt_check(ctx, &repo)?
            {
                return Ok(Outcome {
                    success: true,
                    log: None,
                });
            }
        }
        let git = resolve_bin(&ctx.home);
        let mut fixed = resolve_bare(action, 0, "git", git.clone())?;
        // `/bin/sh -c <script> git ...`: `$0` is the git binary.
        if fixed.argv.first().map(String::as_str) == Some("/bin/sh") {
            fixed = resolve_bare(&fixed, 3, "git", git.clone())?;
        }
        // Windows two-step actions carry `& 'git'` inside the PowerShell text.
        #[cfg(windows)]
        if let (Some(g), Some(last)) = (&git, fixed.argv.last_mut())
            && last.contains("& 'git'")
        {
            *last = last.replace(
                "& 'git'",
                &format!("& '{}'", g.to_string_lossy().replace('\'', "''")),
            );
        }
        let action = &fixed;
        exec_action(ctx, action, None, &[("GIT_TERMINAL_PROMPT", "0")])
    }

    fn stale_reason(&self, ctx: &Ctx, spec: &Spec) -> Option<String> {
        let o = self.opts_for(spec);
        if o.build.is_none() && o.min_rev.is_none() {
            return None;
        }
        let repo = self.resolve(spec).ok()?;
        // What counts as installed: what was last built, else what is checked out.
        let receipt = match o.build {
            Some(_) => Some(read_receipts(ctx).remove(&spec.name)?),
            None => None,
        };
        let bin = resolve_bin(&ctx.home)?;
        let head = read_head(&repo.dest.join(".git"))?.0;
        let installed = receipt.as_ref().map_or(&head, |r| &r.commit);
        let below_min = o.min_rev.as_deref().and_then(|m| {
            let c = ancestry::contains(ctx, &repo.dest, m, installed);
            ancestry::stale_reason(&spec.name, m, installed, c)
        });
        let reason = if let Some(why) = below_min {
            why
        } else if let Some(r) = &receipt {
            if head != r.commit {
                format!(
                    "HEAD {} differs from built {}",
                    &head[..7.min(head.len())],
                    &r.commit[..7.min(r.commit.len())]
                )
            } else if !r.state.is_empty()
                && self
                    .fingerprint(ctx, &bin, &repo.dest)
                    .is_some_and(|f| f != r.state)
            {
                "uncommitted changes since the build".to_string()
            } else {
                return None;
            }
        } else {
            return None;
        };
        Some(match self.pull_state(ctx, &bin, &repo.dest, &o).label() {
            Some(l) => format!("{reason}; {l}"),
            None => reason,
        })
    }

    fn built_commit(
        &self,
        ctx: &Ctx,
        spec: &Spec,
    ) -> std::result::Result<crate::BuiltCommit, String> {
        let o = self.opts_for(spec);
        if o.build.is_some() {
            return read_receipts(ctx)
                .remove(&spec.name)
                .map(|r| crate::BuiltCommit {
                    commit: r.commit,
                    dirty: r.dirty,
                })
                .ok_or_else(|| "no build is recorded for it on this machine".to_string());
        }
        // Without a `build` the checkout is the install.
        let repo = self.resolve(spec).map_err(|e| e.to_string())?;
        read_head(&repo.dest.join(".git"))
            .map(|(commit, _)| crate::BuiltCommit {
                commit,
                dirty: false,
            })
            .ok_or_else(|| format!("{} is not a clone", repo.dest.display()))
    }

    fn commit_contains(&self, ctx: &Ctx, spec: &Spec, min_rev: &str, commit: &str) -> Containment {
        match self.resolve(spec) {
            Ok(r) => ancestry::contains(ctx, &r.dest, min_rev, commit),
            Err(e) => Containment::Unknown(e.to_string()),
        }
    }

    fn commit_on_remote(&self, ctx: &Ctx, spec: &Spec, commit: &str, branch: &str) -> Option<bool> {
        let r = self.resolve(spec).ok()?;
        ancestry::on_remote(ctx, &r.dest, commit, branch)
    }

    fn step_note(&self, ctx: &Ctx, spec: &Spec) -> Option<String> {
        let o = self.opts_for(spec);
        if !o.working_copy() {
            return None;
        }
        let repo = self.resolve(spec).ok()?;
        if !repo.dest.join(".git").exists() {
            return None;
        }
        let bin = resolve_bin(&ctx.home)?;
        self.pull_state(ctx, &bin, &repo.dest, &o).label()
    }

    fn bins(&self, _ctx: &Ctx, _installed: &BTreeMap<String, Installed>) -> Result<Vec<BinEntry>> {
        Ok(Vec::new())
    }
}

fn is_hex_sha(s: &str) -> bool {
    s.len() >= 40 && s.chars().all(|c| c.is_ascii_hexdigit())
}

fn read_trim(p: &Path) -> Option<String> {
    Some(std::fs::read_to_string(p).ok()?.trim().to_string())
}

/// Resolve a full ref name to a sha: the loose file, else `packed-refs`.
fn resolve_ref(gitdir: &Path, name: &str) -> Option<String> {
    if let Some(v) = read_trim(&gitdir.join(name)).filter(|v| is_hex_sha(v)) {
        return Some(v);
    }
    let packed = std::fs::read_to_string(gitdir.join("packed-refs")).ok()?;
    packed.lines().find_map(|l| {
        let (sha, r) = l.split_once(' ')?;
        (r == name && is_hex_sha(sha)).then(|| sha.to_string())
    })
}

fn collect_loose_tags(dir: &Path, prefix: &str, sha: &str, out: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let name = format!("{prefix}{}", e.file_name().to_string_lossy());
        let p = e.path();
        if p.is_dir() {
            collect_loose_tags(&p, &format!("{name}/"), sha, out);
        } else if read_trim(&p).as_deref() == Some(sha) {
            out.push(name);
        }
    }
}

/// `(sha of HEAD, a tag pointing at it)` for the git dir, or `None` when unreadable.
fn read_head(gitdir: &Path) -> Option<(String, Option<String>)> {
    let head = read_trim(&gitdir.join("HEAD"))?;
    let sha = match head.strip_prefix("ref: ") {
        Some(r) => resolve_ref(gitdir, r)?,
        None if is_hex_sha(&head) => head,
        None => return None,
    };
    let mut tags = Vec::new();
    collect_loose_tags(&gitdir.join("refs/tags"), "", &sha, &mut tags);
    if let Ok(packed) = std::fs::read_to_string(gitdir.join("packed-refs")) {
        let mut last_tag: Option<&str> = None;
        for l in packed.lines() {
            if let Some(peeled) = l.strip_prefix('^') {
                if peeled.trim() == sha
                    && let Some(t) = last_tag
                {
                    tags.push(t.to_string());
                }
                continue;
            }
            last_tag = None;
            if let Some((s, r)) = l.split_once(' ')
                && let Some(t) = r.strip_prefix("refs/tags/")
            {
                last_tag = Some(t);
                if s == sha {
                    tags.push(t.to_string());
                }
            }
        }
    }
    tags.sort();
    Some((sha, tags.into_iter().next()))
}

// ------------------------------------------------------------------ working copies and builds

fn version_label(commit: &str, dirty: bool) -> String {
    let short = &commit[..7.min(commit.len())];
    if dirty {
        format!("{short}-dirty")
    } else {
        short.to_string()
    }
}

/// `host/owner/repo` of a clone url (scheme, user, `.git` and case dropped), so
/// `git@github.com:o/r.git` and `https://github.com/o/r` name the same repository.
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

/// Do two clone urls name the same repository (or the same local directory)?
fn same_remote(a: &str, b: &str) -> bool {
    if normalize_git_url(a) == normalize_git_url(b) {
        return true;
    }
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

fn receipts_state_dir(ctx: &Ctx) -> PathBuf {
    if ctx.state_dir.as_os_str().is_empty() {
        ctx.home.join(".local/state/dots")
    } else {
        ctx.state_dir.clone()
    }
}

fn receipts_path(ctx: &Ctx) -> PathBuf {
    receipts_state_dir(ctx).join("git-builds.json")
}

fn read_receipts(ctx: &Ctx) -> BTreeMap<String, Receipt> {
    let Some(v) = std::fs::read_to_string(receipts_path(ctx))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
    else {
        return BTreeMap::new();
    };
    v.as_object()
        .into_iter()
        .flatten()
        .filter_map(|(k, e)| {
            Some((
                k.clone(),
                Receipt {
                    commit: e.get("commit")?.as_str()?.to_string(),
                    dirty: e.get("dirty")?.as_bool()?,
                    dst: e.get("dst")?.as_str()?.to_string(),
                    built_at: e.get("built_at").and_then(Value::as_u64).unwrap_or(0),
                    state: e
                        .get("state")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                },
            ))
        })
        .collect()
}

/// Set (or, with `None`, drop) one package's receipt. Written to a temporary file and renamed,
/// under a lock: packages of different batches may finish at the same time.
fn write_receipt(ctx: &Ctx, name: &str, receipt: Option<Receipt>) -> Result<()> {
    let _g = RECEIPT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = read_receipts(ctx);
    match receipt {
        Some(r) => {
            all.insert(name.to_string(), r);
        }
        None => {
            all.remove(name);
        }
    }
    let obj: serde_json::Map<String, Value> = all
        .into_iter()
        .map(|(k, r)| {
            (
                k,
                json!({
                    "commit": r.commit,
                    "dirty": r.dirty,
                    "dst": r.dst,
                    "built_at": r.built_at,
                    "state": r.state,
                }),
            )
        })
        .collect();
    let path = receipts_path(ctx);
    let io =
        |e: std::io::Error| ProviderError::Other(format!("cannot write {}: {e}", path.display()));
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(io)?;
    }
    let tmp = path.with_extension("json.tmp");
    let text = serde_json::to_string_pretty(&Value::Object(obj)).unwrap_or_default();
    std::fs::write(&tmp, format!("{text}\n")).map_err(io)?;
    std::fs::rename(&tmp, &path).map_err(io)
}

impl GitProvider {
    /// An absolute git: the one this provider was built with, else the one found for `ctx`.
    fn bin_for(&self, ctx: &Ctx) -> Option<PathBuf> {
        if self.bin.is_absolute() {
            Some(self.bin.clone())
        } else {
            resolve_bin(&ctx.home)
        }
    }

    /// The runner of a package's `build`, `check` and `uninstall`: the script machinery.
    fn runner(&self, name: &str, dest: &Path, o: &GitOpts) -> Result<ScriptProvider> {
        ScriptProvider::for_build(
            name,
            ScriptConfig {
                check: o.check.clone(),
                install: o.build.clone(),
                uninstall: o.uninstall.clone(),
                shell: o.shell.clone(),
                timeout: o.timeout.clone(),
                versionless: true,
                ..ScriptConfig::default()
            },
            self.script_env.clone(),
            &self.facts,
            dest.to_path_buf(),
        )
    }

    /// stdout of a read-only `git -C <dest> <args>`; `None` when it fails.
    fn git_out(&self, ctx: &Ctx, bin: &Path, dest: &Path, args: &[&str]) -> Option<String> {
        let cmd = Cmd::new(bin)
            .arg("-C")
            .arg(dest.to_string_lossy())
            .args(args.iter().copied())
            .envs(&command_env(ctx, bin.parent()))
            .env("GIT_TERMINAL_PROMPT", "0");
        let out = ctx.runner.run(&cmd).ok()?;
        out.success().then_some(out.stdout)
    }

    /// Tracked files changed? (Untracked files, such as build output, do not count.)
    fn is_dirty(&self, ctx: &Ctx, bin: &Path, dest: &Path) -> Option<bool> {
        self.git_out(ctx, bin, dest, &["status", "--porcelain", "-uno"])
            .map(|s| !s.trim().is_empty())
    }

    /// Would an upgrade fast-forward this clone?
    fn pull_state(&self, ctx: &Ctx, bin: &Path, dest: &Path, o: &GitOpts) -> Pull {
        if self.is_dirty(ctx, bin, dest) != Some(false) {
            return Pull::LocalChanges;
        }
        let cur = current_branch(&dest.join(".git"));
        match (&cur, &o.branch) {
            (Some(c), Some(b)) if c == b => Pull::Yes,
            (Some(_), None) => Pull::Yes,
            (Some(c), Some(_)) => Pull::Other(format!("branch {c}")),
            (None, _) => Pull::Other("a detached HEAD".into()),
        }
    }

    /// A hash of the uncommitted state of tracked files.
    fn fingerprint(&self, ctx: &Ctx, bin: &Path, dest: &Path) -> Option<String> {
        let status = self.git_out(ctx, bin, dest, &["status", "--porcelain", "-uno"])?;
        let diff = self
            .git_out(ctx, bin, dest, &["diff", "HEAD"])
            .unwrap_or_default();
        Some(hex_sha256(format!("{status}\0{diff}").as_bytes()))
    }

    /// `dst` already exists: `Ok(true)` when it is a clone of `url` (adopt it), `Ok(false)`
    /// when there is nothing yet (or an empty folder), and an error naming the folder and the
    /// `origin` found when it is something else. Never changes the folder.
    fn adopt_check(&self, ctx: &Ctx, repo: &GitRepo) -> Result<bool> {
        let dest = &repo.dest;
        if !dest.join(".git").exists() {
            let busy = std::fs::read_dir(dest).is_ok_and(|mut d| d.next().is_some());
            if dest.exists() && (busy || dest.is_file()) {
                return Err(ProviderError::Other(format!(
                    "{} exists and is not a git clone of {}; it is left as it is",
                    dest.display(),
                    repo.url
                )));
            }
            return Ok(false);
        }
        let bin = self
            .bin_for(ctx)
            .ok_or_else(|| ProviderError::Unavailable {
                provider: "git".into(),
                reason: "git not found in its known locations".into(),
            })?;
        let found = self
            .git_out(ctx, &bin, dest, &["remote", "get-url", "origin"])
            .map(|s| s.trim().to_string());
        match found {
            Some(f) if same_remote(&f, &repo.url) => Ok(true),
            Some(f) => Err(ProviderError::Other(format!(
                "{} is a clone of {f}, not {}; it is left as it is",
                dest.display(),
                repo.url
            ))),
            None => Err(ProviderError::Other(format!(
                "{} is a git folder with no `origin` remote (want {}); it is left as it is",
                dest.display(),
                repo.url
            ))),
        }
    }

    /// The install or upgrade of a working copy: one script, in the package's shell.
    fn working_copy_action(&self, op: &Op, repo: &GitRepo, o: &GitOpts) -> Result<Action> {
        let argv = self.script_argv(&self.bin.to_string_lossy(), op, repo, o)?;
        Ok(Action {
            kind: op.kind,
            ops: vec![op.clone()],
            argv,
            needs_root: false,
        })
    }

    /// The script argv with `git` as the given program (`exec` plans again with the resolved
    /// binary, so the run is the plan with an absolute path).
    fn script_argv(&self, git: &str, op: &Op, repo: &GitRepo, o: &GitOpts) -> Result<Vec<String>> {
        let runner = self.runner(&op.spec.name, &repo.dest, o)?;
        let shell = runner
            .shell_path()
            .ok_or_else(|| ProviderError::Unavailable {
                provider: "git".into(),
                reason: format!("no `{}` found to run the build", runner.shell_kind()),
            })?;
        let build = o.build.as_deref().map(|b| runner.resolve_text(b));
        let text = working_copy_script(
            runner.shell_kind() == "pwsh",
            git,
            &repo.url,
            &repo.dest.to_string_lossy(),
            o.branch.as_deref(),
            // Only a declared `rev` is ever checked out: a locked rev is never put into a
            // working copy (it would detach the user's branch).
            op.spec.get("rev"),
            op.kind,
            build.as_deref(),
        );
        Ok(runner.shell_argv(&shell, &text))
    }

    fn uninstall_action(&self, op: &Op, o: &GitOpts) -> Result<Action> {
        let repo = self.resolve(&op.spec)?;
        let runner = self.runner(&op.spec.name, &repo.dest, o)?;
        let shell = runner
            .shell_path()
            .ok_or_else(|| ProviderError::Unavailable {
                provider: "git".into(),
                reason: format!("no `{}` found to run the uninstall", runner.shell_kind()),
            })?;
        let text = runner.text_for(OpKind::Remove).unwrap_or_default();
        Ok(Action {
            kind: OpKind::Remove,
            ops: vec![op.clone()],
            argv: runner.shell_argv(&shell, &text),
            needs_root: false,
        })
    }

    fn exec_working_copy(
        &self,
        ctx: &Ctx,
        action: &Action,
        op: &Op,
        o: &GitOpts,
    ) -> Result<Outcome> {
        if ctx.dry_run {
            return Ok(Outcome {
                success: true,
                log: None,
            });
        }
        let _ = action;
        let repo = self.resolve(&op.spec)?;
        let git = self
            .bin_for(ctx)
            .ok_or_else(|| ProviderError::Unavailable {
                provider: "git".into(),
                reason: "git not found in its known locations".into(),
            })?;
        if matches!(op.kind, OpKind::Install) {
            self.adopt_check(ctx, &repo)?;
        }
        let argv = self.script_argv(&git.to_string_lossy(), op, &repo, o)?;
        let runner = self.runner(&op.spec.name, &repo.dest, o)?;
        // A clone that will not be pulled is built as it is, unless it has to reach `min_rev`:
        // then it stays as it is, and the action fails.
        if let Some(m) = o.min_rev.as_deref()
            && repo.dest.join(".git").exists()
            && let Some(why) = self.pull_state(ctx, &git, &repo.dest, o).label()
            && let Some((head, _)) = read_head(&repo.dest.join(".git"))
            && matches!(
                ancestry::contains(ctx, &repo.dest, m, &head),
                Containment::No | Containment::Diverged
            )
        {
            return Err(ancestry::not_movable(&op.spec.name, m, &why));
        }
        // Whether the user's edits are in the build, read before anything moves.
        let dirty = repo.dest.join(".git").exists()
            && self.is_dirty(ctx, &git, &repo.dest).unwrap_or(false);
        let stem = op.spec.name.replace(['/', '\\'], "_");
        let log = ctx.log_dir.join(format!("{stem}.build.log"));
        std::fs::create_dir_all(&ctx.log_dir)
            .map_err(|e| ProviderError::Other(format!("cannot create log dir: {e}")))?;
        let _ = std::fs::write(&log, "");
        let out = runner.run_logged(
            ctx,
            &Run {
                argv: &argv,
                log: &log,
                label: "build",
                wanted: None,
                check: true,
                extra_env: &[("GIT_TERMINAL_PROMPT", "0")],
            },
        )?;
        if out.success && o.build.is_some() {
            let commit = read_head(&repo.dest.join(".git"))
                .map(|(sha, _)| sha)
                .ok_or_else(|| {
                    ProviderError::Other(format!("cannot read HEAD of {}", repo.dest.display()))
                })?;
            write_receipt(
                ctx,
                &op.spec.name,
                Some(Receipt {
                    commit,
                    dirty,
                    dst: repo.dest.to_string_lossy().into_owned(),
                    built_at: std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| d.as_secs()),
                    state: self.fingerprint(ctx, &git, &repo.dest).unwrap_or_default(),
                }),
            )?;
        }
        if out.success
            && let Some(m) = o.min_rev.as_deref()
            && let Some((reached, _)) = read_head(&repo.dest.join(".git"))
        {
            let c = ancestry::contains(ctx, &repo.dest, m, &reached);
            ancestry::require(&op.spec.name, m, &reached, c)?;
        }
        Ok(out)
    }

    fn exec_uninstall(&self, ctx: &Ctx, op: &Op, o: &GitOpts) -> Result<Outcome> {
        if ctx.dry_run {
            return Ok(Outcome {
                success: true,
                log: None,
            });
        }
        let repo = self.resolve(&op.spec)?;
        let runner = self.runner(&op.spec.name, &repo.dest, o)?;
        let action = self.uninstall_action(op, o)?;
        let stem = op.spec.name.replace(['/', '\\'], "_");
        let log = ctx.log_dir.join(format!("{stem}.uninstall.log"));
        std::fs::create_dir_all(&ctx.log_dir)
            .map_err(|e| ProviderError::Other(format!("cannot create log dir: {e}")))?;
        let _ = std::fs::write(&log, "");
        let out = runner.run_logged(
            ctx,
            &Run {
                argv: &action.argv,
                log: &log,
                label: "uninstall",
                wanted: None,
                check: false,
                extra_env: &[],
            },
        )?;
        if out.success {
            // The clone stays; only the record of what was built goes.
            write_receipt(ctx, &op.spec.name, None)?;
        }
        Ok(out)
    }
}

/// `refs/heads/<b>` that `HEAD` names, read without a process.
fn current_branch(gitdir: &Path) -> Option<String> {
    read_trim(&gitdir.join("HEAD"))?
        .strip_prefix("ref: refs/heads/")
        .map(str::to_string)
}

/// The text of the one action that installs or upgrades a working copy, then builds it. It
/// decides at run time (the user edits the clone between plan and apply): a clean clone on its
/// branch is fast-forwarded, anything else is built as it is. An install that finds a clone
/// already in `dst` (adopted) syncs it the same way before building. `git` is the program as
/// written in the plan.
#[allow(clippy::too_many_arguments)]
fn working_copy_script(
    pwsh: bool,
    git: &str,
    url: &str,
    dst: &str,
    branch: Option<&str>,
    rev: Option<&str>,
    kind: OpKind,
    build: Option<&str>,
) -> String {
    let mut t = String::new();
    if pwsh {
        let q = |x: &str| format!("'{}'", x.replace('\'', "''"));
        let (g, d, u) = (q(git), q(dst), q(url));
        let sync = if let (None, Some(r)) = (branch, rev) {
            let r = q(r);
            format!(
                "& {g} -C {d} fetch --tags --force origin\nif ($LASTEXITCODE -ne 0) {{ exit $LASTEXITCODE }}\n& {g} -C {d} checkout --detach ('origin/' + {r}) 2>$null\nif ($LASTEXITCODE -ne 0) {{ & {g} -C {d} checkout --detach {r}\n  if ($LASTEXITCODE -ne 0) {{ exit $LASTEXITCODE }} }}\n"
            )
        } else {
            let want = branch.map_or("$true".to_string(), |b| format!("($cur -eq {})", q(b)));
            format!(
                "$cur = & {g} -C {d} symbolic-ref -q --short HEAD\n$dirty = & {g} -C {d} status --porcelain -uno\nif (-not $dirty -and $cur -and {want}) {{\n  & {g} -C {d} pull --ff-only origin $cur\n  if ($LASTEXITCODE -ne 0) {{ exit $LASTEXITCODE }}\n}} else {{\n  $where = if ($cur) {{ $cur }} else {{ 'a detached HEAD' }}\n  Write-Output ('dots: ' + {d} + ' has local changes (or is on ' + $where + '); building it as is')\n}}\n"
            )
        };
        if matches!(kind, OpKind::Install) {
            let branch_arg = branch
                .map(|b| format!(" --branch {}", q(b)))
                .unwrap_or_default();
            let co = rev.map_or(String::new(), |r| {
                format!(
                    "\n  & {g} -C {d} checkout --detach {r}\n  if ($LASTEXITCODE -ne 0) {{ exit $LASTEXITCODE }}",
                    r = q(r)
                )
            });
            t.push_str(&format!(
                "if (Test-Path -LiteralPath ({d} + '\\.git')) {{\n  Write-Output ('dots: ' + {d} + ' is already a clone; syncing it, then building')\n{sync}}} else {{\n  & {g} clone{branch_arg} {u} {d}\n  if ($LASTEXITCODE -ne 0) {{ exit $LASTEXITCODE }}{co}\n}}\n"
            ));
        } else {
            t.push_str(&sync);
        }
        t.push_str(&format!("Set-Location -LiteralPath {d}\n"));
        match build {
            Some(b) => t.push_str(b),
            None => t.push_str("exit 0"),
        }
        return t;
    }
    let q = |x: &str| shell_quote(x, false);
    let (g, d, u) = (q(git), q(dst), q(url));
    let sync = if let (None, Some(r)) = (branch, rev) {
        let r = q(r);
        format!(
            "{g} -C {d} fetch --tags --force origin\n{{ {g} -C {d} checkout --detach origin/{r} 2>/dev/null || {g} -C {d} checkout --detach {r}; }}\n"
        )
    } else {
        let (on_branch, pull_ref) = match branch {
            Some(b) => (format!("[ \"$cur\" = {} ]", q(b)), q(b)),
            None => ("[ -n \"$cur\" ]".to_string(), "\"$cur\"".to_string()),
        };
        format!(
            "cur=$({g} -C {d} symbolic-ref -q --short HEAD || true)\nif [ -z \"$({g} -C {d} status --porcelain -uno)\" ] && {on_branch}; then\n  {g} -C {d} pull --ff-only origin {pull_ref}\nelse\n  echo \"dots: \"{d}\" has local changes (or is on ${{cur:-a detached HEAD}}); building it as is\"\nfi\n"
        )
    };
    if matches!(kind, OpKind::Install) {
        let branch_arg = branch
            .map(|b| format!(" --branch {}", q(b)))
            .unwrap_or_default();
        let co = rev.map_or(String::new(), |r| {
            format!("\n  {g} -C {d} checkout --detach {}", q(r))
        });
        t.push_str(&format!(
            "if [ -e {d}/.git ]; then\n  echo \"dots: \"{d}\" is already a clone; syncing it, then building\"\n{sync}else\n  {g} clone{branch_arg} {u} {d}{co}\nfi\n"
        ));
    } else {
        t.push_str(&sync);
    }
    t.push_str(&format!("cd {d}\n"));
    if let Some(b) = build {
        t.push_str(b);
    }
    t
}
