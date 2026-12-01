//! The mirror cache: one bare git repository per remote under `<cache>/remotes/`.
//!
//! - A mirror is created with `git clone --mirror` into a temporary directory and renamed into
//!   place, so a crashed clone never leaves a half mirror behind.
//! - Every clone and fetch holds an exclusive lock file (`<key>.lock` beside the mirror), so
//!   two dots processes never write one mirror at once. A second process waits for the first
//!   (up to a timeout, then `source-busy`) and then finds the mirror fresh.
//! - Reads (`rev-parse`, `ls-tree`, `cat-file`) take no lock: git's own ref updates are atomic.
//! - A commit that is already in the mirror (a lock-pinned rev) is read without any network.
//! - `--offline` never clones or fetches: it reads the mirror as it is, or fails with
//!   `source-not-cached`. A fetch that fails with a mirror present keeps the cached copy and
//!   warns (`source-cache-stale`); without a mirror it is `source-unreachable`.

use std::fs::{self, File, TryLockError};
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};

use dots_core::Diagnostic;

use crate::git::Git;
use crate::spec::Source;

/// How the mirror was brought up to date for one [`Store::resolve`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncState {
    /// The mirror did not exist and was cloned.
    Cloned,
    /// The mirror was fetched.
    Fetched,
    /// `--offline`: the mirror was used as it was.
    Offline,
    /// The fetch failed; the mirror from an earlier run was used (a `source-cache-stale`
    /// warning says so).
    Stale,
    /// The asked-for commit was already in the mirror, so nothing was fetched.
    Present,
}

/// A source at one commit, ready to be read.
#[derive(Debug, Clone)]
pub struct Resolved {
    pub source: Source,
    /// The ref that was asked for (`None`: the remote's default branch).
    pub requested: Option<String>,
    /// The 40-hex commit id.
    pub commit: String,
    /// The bare mirror holding it.
    pub mirror: PathBuf,
    pub sync: SyncState,
    pub warnings: Vec<Diagnostic>,
}

pub struct Store {
    git: Git,
    remotes: PathBuf,
    offline: bool,
    lock_timeout: Duration,
}

fn is_full_sha(s: &str) -> bool {
    s.len() == 40 && s.chars().all(|c| c.is_ascii_hexdigit())
}

impl Store {
    /// `remotes` is `Dirs::remotes()` (`<cache>/remotes`); `offline` is the `--offline` flag.
    pub fn new(git: Git, remotes: PathBuf, offline: bool) -> Store {
        Store {
            git,
            remotes,
            offline,
            lock_timeout: Duration::from_secs(120),
        }
    }

    /// How long a second process waits for the lock before `source-busy` (tests shorten it).
    pub fn with_lock_timeout(mut self, d: Duration) -> Store {
        self.lock_timeout = d;
        self
    }

    pub fn git(&self) -> &Git {
        &self.git
    }

    pub fn offline(&self) -> bool {
        self.offline
    }

    /// Where this source's mirror lives (it may not exist yet).
    pub fn mirror_path(&self, source: &Source) -> PathBuf {
        self.remotes.join(format!("{}.git", source.mirror_key()))
    }

    fn lock_path(&self, source: &Source) -> PathBuf {
        self.remotes.join(format!("{}.lock", source.mirror_key()))
    }

    /// When the mirror was last brought up to date (cloned or fetched), if it exists.
    pub fn checked_at(&self, source: &Source) -> Option<std::time::SystemTime> {
        let m = self.mirror_path(source);
        ["FETCH_HEAD", "config"]
            .iter()
            .filter_map(|f| fs::metadata(m.join(f)).ok()?.modified().ok())
            .max()
    }

    /// Does the mirror already hold `commit`? (No network, no lock.)
    pub fn has_commit(&self, source: &Source, commit: &str) -> bool {
        let m = self.mirror_path(source);
        m.is_dir()
            && self.git.succeeds(
                Some(&m),
                &["cat-file", "-e", &format!("{commit}^{{commit}}")],
            )
    }

    /// Bring the mirror up to date (unless the ref is a commit it already has, or `--offline`)
    /// and resolve `git_ref` (default: the one in the address, else the remote's default branch)
    /// to a commit.
    pub fn resolve(&self, source: &Source, git_ref: Option<&str>) -> Result<Resolved, Diagnostic> {
        let name = source.to_string();
        let requested = git_ref
            .map(str::to_string)
            .or_else(|| source.git_ref.clone());
        let mirror = self.mirror_path(source);
        let mut warnings = Vec::new();

        let pinned = requested
            .as_deref()
            .filter(|r| is_full_sha(r) && self.has_commit(source, r));
        let sync = if pinned.is_some() {
            SyncState::Present
        } else {
            self.sync(source, &mirror, &mut warnings)?
        };

        let commit =
            self.rev_of(&mirror, requested.as_deref())
                .ok_or_else(|| match &requested {
                    Some(r) => {
                        Diagnostic::from_code("ref-not-found", &[("source", &name), ("ref", r)])
                    }
                    None => Diagnostic::from_code(
                        "source-git-failed",
                        &[
                            ("source", &name),
                            ("detail", "the repository has no commits"),
                            ("mirror", &mirror.to_string_lossy()),
                        ],
                    ),
                })?;
        Ok(Resolved {
            source: source.clone(),
            requested,
            commit,
            mirror,
            sync,
            warnings,
        })
    }

    /// The commit a ref names: a tag, a branch, `HEAD` or any commit-ish. Tags win over
    /// branches of the same name, like git does.
    fn rev_of(&self, mirror: &Path, git_ref: Option<&str>) -> Option<String> {
        let candidates: Vec<String> = match git_ref {
            None => vec![
                "refs/dots/remote-head^{commit}".into(),
                "HEAD^{commit}".into(),
            ],
            Some(r) if r.starts_with('-') => return None,
            Some(r) => vec![
                format!("refs/tags/{r}^{{commit}}"),
                format!("refs/heads/{r}^{{commit}}"),
                format!("{r}^{{commit}}"),
            ],
        };
        candidates.iter().find_map(|c| {
            self.git
                .run(
                    Some(mirror),
                    &["rev-parse", "--verify", "--quiet", "--end-of-options", c],
                )
                .ok()
                .filter(|s| is_full_sha(s))
        })
    }

    fn sync(
        &self,
        source: &Source,
        mirror: &Path,
        warnings: &mut Vec<Diagnostic>,
    ) -> Result<SyncState, Diagnostic> {
        let name = source.to_string();
        if self.offline {
            return if mirror.is_dir() {
                Ok(SyncState::Offline)
            } else {
                Err(Diagnostic::from_code(
                    "source-not-cached",
                    &[("source", &name)],
                ))
            };
        }
        let io = |e: std::io::Error| {
            Diagnostic::from_code(
                "source-git-failed",
                &[
                    ("source", &name),
                    ("detail", &e.to_string()),
                    ("mirror", &mirror.to_string_lossy()),
                ],
            )
        };
        fs::create_dir_all(&self.remotes).map_err(io)?;
        let _lock = self.lock(source)?;
        let url = source.clone_url();
        if mirror.is_dir() {
            // Fetch every ref (pruning deleted ones) and the remote's HEAD, so a changed
            // default branch is followed.
            let fetched = self.git.run(
                Some(mirror),
                &[
                    "fetch",
                    "--quiet",
                    "--prune",
                    "--force",
                    "origin",
                    "+refs/*:refs/*",
                    "+HEAD:refs/dots/remote-head",
                ],
            );
            return match fetched {
                Ok(_) => Ok(SyncState::Fetched),
                Err(detail) => {
                    warnings.push(Diagnostic::from_code(
                        "source-cache-stale",
                        &[("source", &name), ("detail", &detail)],
                    ));
                    Ok(SyncState::Stale)
                }
            };
        }
        // A new mirror: clone beside it and rename, so a crash leaves no half mirror.
        let tmp = self.remotes.join(format!(
            "{}.clone-{}",
            source.mirror_key(),
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp);
        let tmp_s = tmp.to_string_lossy().into_owned();
        let cloned = self
            .git
            .run(None, &["clone", "--mirror", "--quiet", "--", &url, &tmp_s]);
        match cloned {
            Ok(_) => {
                fs::rename(&tmp, mirror).map_err(io)?;
                Ok(SyncState::Cloned)
            }
            Err(detail) => {
                let _ = fs::remove_dir_all(&tmp);
                Err(Diagnostic::from_code(
                    "source-unreachable",
                    &[("source", &name), ("detail", &detail)],
                ))
            }
        }
    }

    /// Take the exclusive lock of one mirror, waiting up to the timeout.
    fn lock(&self, source: &Source) -> Result<File, Diagnostic> {
        let path = self.lock_path(source);
        let fail = |e: &dyn std::fmt::Display| {
            Diagnostic::from_code(
                "source-git-failed",
                &[
                    ("source", &source.to_string()),
                    ("detail", &e.to_string()),
                    ("mirror", &self.mirror_path(source).to_string_lossy()),
                ],
            )
        };
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .map_err(|e| fail(&e))?;
        let start = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(file),
                Err(TryLockError::WouldBlock) => {
                    if start.elapsed() >= self.lock_timeout {
                        return Err(Diagnostic::from_code(
                            "source-busy",
                            &[("source", &source.to_string())],
                        ));
                    }
                    sleep(Duration::from_millis(50));
                }
                Err(TryLockError::Error(e)) => return Err(fail(&e)),
            }
        }
    }

    /// How many commits `to` has that `from` has not (`pull`: "14 behind"). `None` when either
    /// is not in the mirror.
    pub fn count_between(&self, r: &Resolved, from: &str, to: &str) -> Option<usize> {
        self.git
            .run(
                Some(&r.mirror),
                &["rev-list", "--count", &format!("{from}..{to}")],
            )
            .ok()?
            .parse()
            .ok()
    }

    /// The git tree id of `path` (`""`: the root) at `commit`: what `[origin] tree` and the
    /// lock's `[[content]]` record for a directory.
    pub fn tree_id(&self, r: &Resolved, commit: &str, path: &str) -> Option<String> {
        let spec = if path.is_empty() {
            format!("{commit}^{{tree}}")
        } else {
            format!("{commit}:{}", path.trim_end_matches('/'))
        };
        self.git
            .run(
                Some(&r.mirror),
                &["rev-parse", "--verify", "--quiet", &spec],
            )
            .ok()
            .filter(|s| !s.is_empty())
    }

    /// One file's bytes at `commit` (`None` when absent): for diffs of a changed script.
    pub fn read_file(&self, r: &Resolved, commit: &str, path: &str) -> Option<Vec<u8>> {
        self.git
            .run_bytes(
                Some(&r.mirror),
                &["cat-file", "blob", &format!("{commit}:{path}")],
            )
            .ok()
    }
}
