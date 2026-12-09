//! Commit ancestry for `min_rev` (change `pin-config-dependencies`): "does this install contain
//! that commit". Shared by the git, cargo and script providers.
//!
//! * [`contains`] answers from a repository directory (a git provider's working copy, a script's
//!   `repo`), fetching `origin` once per run when `min_rev` is not known locally.
//! * [`mirror`] keeps a bare repository per url for cargo, which has no clone of its own, and
//!   [`contains_via`] / [`on_remote_via`] query it with the url as the fetch source.
//!
//! Every plan-time fetch is bounded by `Ctx::query_timeout` (a timeout is recorded like the
//! other query timeouts), skipped when `Ctx::offline`, run with `GIT_TERMINAL_PROMPT=0`, and
//! attempted at most once per directory and run. A failed fetch makes the answer
//! [`Containment::Unknown`], never "satisfied".

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::cargo::command_env;
use crate::git::resolve_bin;
use crate::verify::hex_sha256;
use crate::{Cmd, Ctx, Output, ProviderError, QueryTimeout, Result};

/// Whether `commit` contains `min_rev`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Containment {
    /// `min_rev` is `commit` or one of its ancestors: satisfied.
    Yes,
    /// `commit` is a strict ancestor of `min_rev`: the build is behind.
    No,
    /// Neither is an ancestor of the other.
    Diverged,
    /// The answer could not be determined (reason for the warning).
    Unknown(String),
}

type Key = (PathBuf, String, String);

/// Directories whose fetch was attempted this run, and whether it worked.
static FETCHED: Mutex<Option<HashMap<PathBuf, std::result::Result<(), String>>>> = Mutex::new(None);
/// Definite answers (never `Unknown`) per (dir, min_rev, commit).
static ANSWERS: Mutex<Option<HashMap<Key, Containment>>> = Mutex::new(None);

fn fetch_state(dir: &Path) -> Option<std::result::Result<(), String>> {
    FETCHED.lock().ok()?.as_ref()?.get(dir).cloned()
}

fn set_fetch_state(dir: &Path, r: std::result::Result<(), String>) {
    if let Ok(mut g) = FETCHED.lock() {
        g.get_or_insert_with(HashMap::new)
            .insert(dir.to_path_buf(), r);
    }
}

/// Does `commit` contain `min_rev`? Both may be short ids (7 to 40 hex digits). `repo_dir` is a
/// clone whose remote is `origin`.
pub(crate) fn contains(ctx: &Ctx, repo_dir: &Path, min_rev: &str, commit: &str) -> Containment {
    contains_via(ctx, repo_dir, None, min_rev, commit)
}

/// [`contains`] with an explicit fetch source: `None` fetches `origin`, `Some(url)` fetches that
/// url into the branches of a bare [`mirror`] (which has no `origin`).
pub(crate) fn contains_via(
    ctx: &Ctx,
    repo_dir: &Path,
    source: Option<&str>,
    min_rev: &str,
    commit: &str,
) -> Containment {
    let key: Key = (
        repo_dir.to_path_buf(),
        min_rev.to_string(),
        commit.to_string(),
    );
    if let Some(a) = ANSWERS
        .lock()
        .ok()
        .and_then(|g| g.as_ref()?.get(&key).cloned())
    {
        return a;
    }
    let answer = compute(ctx, repo_dir, source, min_rev, commit);
    if !matches!(answer, Containment::Unknown(_))
        && let Ok(mut g) = ANSWERS.lock()
    {
        g.get_or_insert_with(HashMap::new)
            .insert(key, answer.clone());
    }
    answer
}

fn compute(
    ctx: &Ctx,
    dir: &Path,
    source: Option<&str>,
    min_rev: &str,
    commit: &str,
) -> Containment {
    for (what, id) in [("min_rev", min_rev), ("commit", commit)] {
        if !is_commit_id(id) {
            return Containment::Unknown(format!("{what} `{id}` is not a commit id"));
        }
    }
    let Some(bin) = resolve_bin(&ctx.home) else {
        return Containment::Unknown("git is not installed".into());
    };
    let mut min = resolve(ctx, &bin, dir, min_rev);
    let mut com = resolve(ctx, &bin, dir, commit);
    let mut fetch_err = None;
    if min.is_none() || com.is_none() {
        fetch_err = ensure_fetched(ctx, &bin, dir, source).err();
        min = min.or_else(|| resolve(ctx, &bin, dir, min_rev));
        com = com.or_else(|| resolve(ctx, &bin, dir, commit));
    }
    let (Some(min), Some(com)) = (min, com) else {
        return Containment::Unknown(
            fetch_err.unwrap_or_else(|| format!("{min_rev} or {commit} is not in the repository")),
        );
    };
    match is_ancestor(ctx, &bin, dir, &min, &com) {
        Some(true) => Containment::Yes,
        Some(false) => match is_ancestor(ctx, &bin, dir, &com, &min) {
            Some(true) => Containment::No,
            Some(false) => Containment::Diverged,
            None => Containment::Unknown("git merge-base failed".into()),
        },
        None => Containment::Unknown("git merge-base failed".into()),
    }
}

fn short(id: &str) -> &str {
    &id[..id.len().min(7)]
}

/// The plan reason for an install at `commit` that does not contain `min_rev`; `None` when it
/// does. An unknown answer is no reason: it is recorded as a warning naming `package`.
pub(crate) fn stale_reason(
    package: &str,
    min_rev: &str,
    commit: &str,
    c: Containment,
) -> Option<String> {
    match c {
        Containment::Yes => None,
        Containment::No => Some(format!(
            "built {} is older than min_rev {}",
            short(commit),
            short(min_rev)
        )),
        Containment::Diverged => Some(format!(
            "built {} has diverged from min_rev {}",
            short(commit),
            short(min_rev)
        )),
        Containment::Unknown(reason) => {
            unchecked(package, min_rev, reason);
            None
        }
    }
}

pub(crate) fn unchecked(package: &str, min_rev: &str, reason: String) {
    crate::record_min_rev_unchecked(crate::MinRevUnchecked {
        package: package.to_string(),
        min_rev: short(min_rev).to_string(),
        reason,
    });
}

/// The failure of an install that was brought forward and still does not contain `min_rev`.
pub(crate) fn not_reached(package: &str, reached: &str, min_rev: &str) -> ProviderError {
    ProviderError::Coded {
        code: "min-rev-not-reached",
        message: format!(
            "{package}: reached {}, which does not contain min_rev {}",
            short(reached),
            short(min_rev)
        ),
        log: None,
    }
}

/// The failure of an install that could not be moved (`why`: `local changes, not pulled`).
pub(crate) fn not_movable(package: &str, min_rev: &str, why: &str) -> ProviderError {
    ProviderError::Coded {
        code: "min-rev-not-reached",
        message: format!("{package}: cannot reach min_rev {}: {why}", short(min_rev)),
        log: None,
    }
}

/// After an install or upgrade: fail unless `commit` contains `min_rev`. Unknown is a warning.
pub(crate) fn require(package: &str, min_rev: &str, commit: &str, c: Containment) -> Result<()> {
    match c {
        Containment::Yes => Ok(()),
        Containment::No | Containment::Diverged => Err(not_reached(package, commit, min_rev)),
        Containment::Unknown(reason) => {
            unchecked(package, min_rev, reason);
            Ok(())
        }
    }
}

/// Is `commit` on `origin/<branch>` (as of the once-per-run fetch)? `None` when unknown.
pub(crate) fn on_remote(ctx: &Ctx, repo_dir: &Path, commit: &str, branch: &str) -> Option<bool> {
    on_remote_via(ctx, repo_dir, None, commit, branch)
}

/// [`on_remote`] with an explicit fetch source; with `Some(url)` the branch is looked up as
/// `refs/heads/<branch>` of the bare mirror instead of `refs/remotes/origin/<branch>`.
pub(crate) fn on_remote_via(
    ctx: &Ctx,
    repo_dir: &Path,
    source: Option<&str>,
    commit: &str,
    branch: &str,
) -> Option<bool> {
    if !is_commit_id(commit) {
        return None;
    }
    let bin = resolve_bin(&ctx.home)?;
    // Offline or a failed fetch still leaves whatever the last fetch recorded to answer from.
    let _ = ensure_fetched(ctx, &bin, repo_dir, source);
    let com = resolve(ctx, &bin, repo_dir, commit)?;
    let r = match source {
        None => format!("refs/remotes/origin/{branch}"),
        Some(_) => format!("refs/heads/{branch}"),
    };
    resolve(ctx, &bin, repo_dir, &r)?;
    is_ancestor(ctx, &bin, repo_dir, &com, &r)
}

/// The default branch of the remote `url` (`git ls-remote --symref <url> HEAD`), for a mirror,
/// which has no `HEAD` of its own. `None` offline or when the remote does not say.
pub(crate) fn remote_default_branch(ctx: &Ctx, url: &str) -> Option<String> {
    if ctx.offline {
        return None;
    }
    let bin = resolve_bin(&ctx.home)?;
    let cmd = Cmd::new(&bin)
        .args(["ls-remote", "--symref", url, "HEAD"])
        .envs(&command_env(ctx, bin.parent()))
        .env("GIT_TERMINAL_PROMPT", "0")
        .timeout(Some(ctx.query_timeout));
    let out = ctx.runner.run(&cmd).ok()?;
    if !out.success() {
        return None;
    }
    out.stdout.lines().find_map(|l| {
        let r = l.strip_prefix("ref: refs/heads/")?;
        let (branch, _) = r.split_once(char::is_whitespace)?;
        Some(branch.to_string())
    })
}

/// The commit the remote `url` has at `git_ref` (a branch or tag; the remote's default branch
/// when `None`), from `git ls-remote`. `None` offline, without git, or when the remote does not
/// answer or has no such ref. Never prompts.
pub(crate) fn remote_tip(ctx: &Ctx, url: &str, git_ref: Option<&str>) -> Option<String> {
    if ctx.offline {
        return None;
    }
    let branch = match git_ref {
        Some(r) => r.to_string(),
        None => remote_default_branch(ctx, url)?,
    };
    let bin = resolve_bin(&ctx.home)?;
    let cmd = Cmd::new(&bin)
        .args([
            "ls-remote",
            url,
            &format!("refs/heads/{branch}"),
            &format!("refs/tags/{branch}"),
            &format!("refs/tags/{branch}^{{}}"),
        ])
        .envs(&command_env(ctx, bin.parent()))
        .env("GIT_TERMINAL_PROMPT", "0")
        .timeout(Some(ctx.query_timeout));
    let out = ctx.runner.run(&cmd).ok().filter(|o| o.success())?;
    let sha_of = |want: String| {
        out.stdout.lines().find_map(|l| {
            let (sha, name) = l.split_once(char::is_whitespace)?;
            (name.trim() == want).then(|| sha.to_string())
        })
    };
    // A branch, else a tag (the commit an annotated tag points at, when it is peeled).
    let sha = sha_of(format!("refs/heads/{branch}"))
        .or_else(|| sha_of(format!("refs/tags/{branch}^{{}}")))
        .or_else(|| sha_of(format!("refs/tags/{branch}")))?;
    (sha.len() >= 7 && sha.bytes().all(|b| b.is_ascii_hexdigit())).then_some(sha)
}

/// The branch `repo_dir`'s current branch tracks on its remote (`origin/main` gives `main`),
/// else the current branch name. `None` for a detached HEAD.
pub(crate) fn upstream_branch(ctx: &Ctx, repo_dir: &Path) -> Option<String> {
    let bin = resolve_bin(&ctx.home)?;
    let run = |args: &[&str]| {
        let out = ctx.runner.run(&git(ctx, &bin, repo_dir, args)).ok()?;
        let t = out.stdout.trim().to_string();
        (out.success() && !t.is_empty()).then_some(t)
    };
    if let Some(up) = run(&[
        "rev-parse",
        "--abbrev-ref",
        "--symbolic-full-name",
        "@{upstream}",
    ]) && let Some((_, b)) = up.split_once('/')
    {
        return Some(b.to_string());
    }
    run(&["symbolic-ref", "--short", "HEAD"])
}

fn is_commit_id(s: &str) -> bool {
    (7..=40).contains(&s.len()) && s.chars().all(|c| c.is_ascii_hexdigit())
}

fn git(ctx: &Ctx, bin: &Path, dir: &Path, args: &[&str]) -> Cmd {
    Cmd::new(bin)
        .arg("-C")
        .arg(dir.to_string_lossy())
        .args(args.iter().copied())
        .envs(&command_env(ctx, bin.parent()))
        .env("GIT_TERMINAL_PROMPT", "0")
        .timeout(Some(ctx.query_timeout))
}

/// Full id of `rev` as a commit in `dir`, when the repository has it.
fn resolve(ctx: &Ctx, bin: &Path, dir: &Path, rev: &str) -> Option<String> {
    let spec = format!("{rev}^{{commit}}");
    let out = ctx
        .runner
        .run(&git(
            ctx,
            bin,
            dir,
            &["rev-parse", "--verify", "--quiet", &spec],
        ))
        .ok()?;
    let id = out.stdout.trim().to_string();
    (out.success() && !id.is_empty()).then_some(id)
}

/// `git merge-base --is-ancestor a b`: exit 0 yes, 1 no, anything else is an error.
fn is_ancestor(ctx: &Ctx, bin: &Path, dir: &Path, a: &str, b: &str) -> Option<bool> {
    let out = ctx
        .runner
        .run(&git(ctx, bin, dir, &["merge-base", "--is-ancestor", a, b]))
        .ok()?;
    match out.status {
        0 => Some(true),
        1 => Some(false),
        _ => None,
    }
}

/// Fetch once per directory and run. `Err(reason)` when it was skipped (offline) or failed.
fn ensure_fetched(
    ctx: &Ctx,
    bin: &Path,
    dir: &Path,
    source: Option<&str>,
) -> std::result::Result<(), String> {
    if let Some(done) = fetch_state(dir) {
        return done;
    }
    if ctx.offline {
        // Not remembered: the answer is "skipped", not an attempt.
        return Err("offline".into());
    }
    let result = match source {
        None => run_fetch(
            ctx,
            git(ctx, bin, dir, &["fetch", "--quiet", "origin"]),
            dir,
        ),
        Some(url) => run_fetch(ctx, mirror_fetch_cmd(ctx, bin, dir, url), dir),
    };
    set_fetch_state(dir, result.clone());
    result
}

fn mirror_fetch_cmd(ctx: &Ctx, bin: &Path, dir: &Path, url: &str) -> Cmd {
    git(
        ctx,
        bin,
        dir,
        &[
            "fetch",
            "--quiet",
            "--force",
            url,
            "+refs/heads/*:refs/heads/*",
            "+refs/tags/*:refs/tags/*",
        ],
    )
}

fn run_fetch(ctx: &Ctx, cmd: Cmd, dir: &Path) -> std::result::Result<(), String> {
    match ctx.runner.run(&cmd) {
        Ok(Output {
            timed_out: true, ..
        }) => {
            crate::record_query_timeout(QueryTimeout {
                package: dir.display().to_string(),
                what: "git fetch",
                timeout: format!("{}s", ctx.query_timeout.as_secs()),
            });
            Err("fetch timed out".into())
        }
        Ok(o) if o.success() => Ok(()),
        Ok(o) => Err(format!("fetch failed: {}", first_line(&o.stderr))),
        Err(e) => Err(format!("fetch failed: {e}")),
    }
}

fn first_line(s: &str) -> &str {
    s.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
}

/// The bare repository kept for `url` under `<cache>/git-revs/<hash>.git` (`Ctx::cache_dir` is
/// dots' own cache directory, `<xdg cache>/dots`, so this is `<cache>/dots/git-revs/...`),
/// created on first use and fetched at most once per run; later runs fetch into the same
/// repository instead of cloning again. Offline, an existing mirror is returned as is.
///
/// The git CLI is always used here, whatever the package's `git_fetch_with_cli` says: that
/// setting only changes how cargo itself fetches, and the mirror is dots' own.
pub(crate) fn mirror(ctx: &Ctx, url: &str) -> Result<PathBuf> {
    if ctx.cache_dir.as_os_str().is_empty() {
        return Err(ProviderError::Other(
            "no cache directory for the git mirror".into(),
        ));
    }
    let dir = ctx
        .cache_dir
        .join("git-revs")
        .join(format!("{}.git", &hex_sha256(url.as_bytes())[..16]));
    let Some(bin) = resolve_bin(&ctx.home) else {
        return Err(ProviderError::Other("git is not installed".into()));
    };
    if !dir.join("HEAD").exists() {
        if ctx.offline {
            return Err(ProviderError::Other(format!(
                "no local mirror of {url} and offline"
            )));
        }
        std::fs::create_dir_all(&dir)
            .map_err(|e| ProviderError::Other(format!("create {}: {e}", dir.display())))?;
        let init = Cmd::new(&bin)
            .args(["init", "--quiet", "--bare"])
            .arg(dir.to_string_lossy())
            .envs(&command_env(ctx, bin.parent()))
            .env("GIT_TERMINAL_PROMPT", "0");
        let ok = ctx.runner.run(&init).is_ok_and(|o| o.success());
        if !ok {
            return Err(ProviderError::Other(format!(
                "git init --bare {} failed",
                dir.display()
            )));
        }
    }
    // `ensure_fetched` is the once-per-run fetch (and the offline skip) shared with `contains`.
    match ensure_fetched(ctx, &bin, &dir, Some(url)) {
        Ok(()) => Ok(dir),
        Err(_) if ctx.offline => Ok(dir),
        Err(why) => Err(ProviderError::Other(format!("mirror of {url}: {why}"))),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use dots_testkit::GitRepo;

    use super::*;
    use crate::Runner;

    fn ctx(root: &Path) -> Ctx {
        let mut env = std::collections::BTreeMap::new();
        env.insert(
            "GIT_CONFIG_GLOBAL".to_string(),
            if cfg!(windows) { "NUL" } else { "/dev/null" }.to_string(),
        );
        env.insert("GIT_CONFIG_NOSYSTEM".to_string(), "1".to_string());
        Ctx {
            env,
            cache_dir: root.join("cache"),
            ..Ctx::default()
        }
    }

    /// An upstream repo with `a <- b <- c` on main, and a clone of it.
    struct Fixture {
        _tmp: tempfile::TempDir,
        up: GitRepo,
        clone: PathBuf,
        ids: Vec<String>,
    }

    fn fixture() -> Fixture {
        let tmp = tempfile::tempdir().unwrap();
        let up = GitRepo::init(&tmp.path().join("up"));
        let ids: Vec<String> = ["a", "b", "c"]
            .iter()
            .map(|n| {
                up.write(&format!("{n}.txt"), n);
                up.commit(n)
            })
            .collect();
        let clone = tmp.path().join("clone");
        let g = GitRepo { dir: clone.clone() };
        let st = std::process::Command::new("git")
            .args(["clone", "--quiet"])
            .arg(&up.dir)
            .arg(&clone)
            .env(
                "GIT_CONFIG_GLOBAL",
                if cfg!(windows) { "NUL" } else { "/dev/null" },
            )
            .status()
            .unwrap();
        assert!(st.success());
        let _ = g;
        Fixture {
            _tmp: tmp,
            up,
            clone,
            ids,
        }
    }

    #[test]
    fn ancestor_descendant_equal() {
        let f = fixture();
        let c = ctx(f._tmp.path());
        let (a, b) = (&f.ids[0], &f.ids[1]);
        assert_eq!(contains(&c, &f.clone, a, b), Containment::Yes);
        assert_eq!(contains(&c, &f.clone, b, b), Containment::Yes);
        // short ids work
        assert_eq!(
            contains(&c, &f.clone, &a[..7], &f.ids[2][..9]),
            Containment::Yes
        );
    }

    #[test]
    fn behind_is_no() {
        let f = fixture();
        let c = ctx(f._tmp.path());
        assert_eq!(
            contains(&c, &f.clone, &f.ids[2], &f.ids[0]),
            Containment::No
        );
    }

    #[test]
    fn diverged() {
        let f = fixture();
        let c = ctx(f._tmp.path());
        let g = GitRepo {
            dir: f.clone.clone(),
        };
        g.git(&["checkout", "--quiet", "-b", "side", &f.ids[0]]);
        g.write("side.txt", "s");
        let side = g.commit("side");
        assert_eq!(
            contains(&c, &f.clone, &f.ids[2], &side),
            Containment::Diverged
        );
        assert_eq!(
            contains(&c, &f.clone, &side, &f.ids[2]),
            Containment::Diverged
        );
    }

    #[test]
    fn unknown_after_failed_fetch() {
        let f = fixture();
        let c = ctx(f._tmp.path());
        let g = GitRepo {
            dir: f.clone.clone(),
        };
        g.git(&[
            "remote",
            "set-url",
            "origin",
            f._tmp.path().join("nope").to_str().unwrap(),
        ]);
        let missing = "1234567890abcdef1234567890abcdef12345678";
        match contains(&c, &f.clone, missing, &f.ids[0]) {
            Containment::Unknown(why) => assert!(why.contains("fetch failed"), "{why}"),
            other => panic!("{other:?}"),
        }
        assert_eq!(fetch_state(&f.clone).map(|r| r.is_err()), Some(true));
    }

    #[test]
    fn offline_skips_fetch() {
        let f = fixture();
        let mut c = ctx(f._tmp.path());
        c.offline = true;
        f.up.write("d.txt", "d");
        let d = f.up.commit("d");
        assert_eq!(
            contains(&c, &f.clone, &d, &f.ids[0]),
            Containment::Unknown("offline".into())
        );
        assert!(fetch_state(&f.clone).is_none());
    }

    #[test]
    fn fetch_recovers_min_rev_only_on_origin() {
        let f = fixture();
        let c = ctx(f._tmp.path());
        f.up.write("d.txt", "d");
        let d = f.up.commit("d");
        // The clone does not have `d` yet; the fetch brings it, and the clone head (c) is behind.
        assert_eq!(contains(&c, &f.clone, &d, &f.ids[2]), Containment::No);
        assert_eq!(contains(&c, &f.clone, &f.ids[2], &d), Containment::Yes);
        assert_eq!(on_remote(&c, &f.clone, &d, "main"), Some(true));
        assert_eq!(on_remote(&c, &f.clone, &f.ids[0], "main"), Some(true));
        assert_eq!(on_remote(&c, &f.clone, &d, "nosuchbranch"), None);
    }

    #[test]
    fn rejects_non_commit_ids() {
        let f = fixture();
        let c = ctx(f._tmp.path());
        assert!(matches!(
            contains(&c, &f.clone, "main", &f.ids[0]),
            Containment::Unknown(_)
        ));
    }

    #[derive(Debug)]
    struct Counting(std::sync::Mutex<Vec<Vec<String>>>);
    impl Runner for Counting {
        fn run(&self, cmd: &Cmd) -> Result<Output> {
            self.0.lock().unwrap().push(cmd.argv());
            crate::RealRunner.run(cmd)
        }
    }

    #[test]
    fn mirror_is_created_then_reused() {
        let f = fixture();
        let counting = Arc::new(Counting(Default::default()));
        let mut c = ctx(f._tmp.path());
        c.runner = counting.clone();
        let url = f.up.dir.to_string_lossy().into_owned();

        let m = mirror(&c, &url).unwrap();
        assert!(m.starts_with(c.cache_dir.join("git-revs")));
        assert_eq!(
            contains_via(&c, &m, Some(&url), &f.ids[0], &f.ids[2]),
            Containment::Yes
        );
        let inits = |c: &Counting| {
            c.0.lock()
                .unwrap()
                .iter()
                .filter(|a| a.iter().any(|x| x == "init"))
                .count()
        };
        assert_eq!(inits(&counting), 1);

        // Same url again: same directory, no init, and no second fetch in this run.
        let fetches = |c: &Counting| {
            c.0.lock()
                .unwrap()
                .iter()
                .filter(|a| a.iter().any(|x| x == "fetch"))
                .count()
        };
        let before = fetches(&counting);
        assert_eq!(mirror(&c, &url).unwrap(), m);
        assert_eq!(inits(&counting), 1);
        assert_eq!(fetches(&counting), before);

        // A new run (the per-run fetch record forgotten) fetches into the existing mirror.
        if let Ok(mut g) = FETCHED.lock() {
            g.as_mut().unwrap().remove(&m);
        }
        f.up.write("d.txt", "d");
        let d = f.up.commit("d");
        assert_eq!(mirror(&c, &url).unwrap(), m);
        assert_eq!(inits(&counting), 1);
        assert_eq!(fetches(&counting), before + 1);
        assert_eq!(
            contains_via(&c, &m, Some(&url), &f.ids[2], &d),
            Containment::Yes
        );
        assert_eq!(on_remote_via(&c, &m, Some(&url), &d, "main"), Some(true));
    }

    #[test]
    fn mirror_offline_without_clone_errors() {
        let f = fixture();
        let mut c = ctx(f._tmp.path());
        c.offline = true;
        assert!(mirror(&c, &f.up.dir.to_string_lossy()).is_err());
    }
}
