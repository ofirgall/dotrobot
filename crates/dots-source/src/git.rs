//! A narrow wrapper over the `git` binary.
//!
//! Every call runs with the settings that keep a source from running code on this machine
//! (design D10): no hooks, no `ext::` transports, no prompts, and arguments that cannot be
//! mistaken for options. Only plumbing and `clone`/`fetch` are used.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use dots_core::Diagnostic;

#[derive(Debug, Clone)]
pub struct Git {
    bin: PathBuf,
}

/// Where a Windows or Unix `git` usually lives when `PATH` does not say.
fn fallbacks() -> Vec<PathBuf> {
    [
        "/opt/homebrew/bin/git",
        "/usr/local/bin/git",
        "/usr/bin/git",
        r"C:\Program Files\Git\cmd\git.exe",
    ]
    .iter()
    .map(PathBuf::from)
    .collect()
}

impl Git {
    /// Find `git` on `PATH`, then in the usual install locations.
    pub fn find() -> Result<Git, Diagnostic> {
        let exe = if cfg!(windows) { "git.exe" } else { "git" };
        let on_path = std::env::var_os("PATH")
            .into_iter()
            .flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
            .map(|d| d.join(exe));
        on_path
            .chain(fallbacks())
            .find(|p| p.is_file())
            .map(|bin| Git { bin })
            .ok_or_else(|| Diagnostic::from_code("git-missing", &[]))
    }

    /// Use a specific `git` binary (tests, `DOTS_GIT`-style overrides).
    pub fn at(bin: impl Into<PathBuf>) -> Git {
        Git { bin: bin.into() }
    }

    pub(crate) fn command(&self, git_dir: Option<&Path>) -> Command {
        let null = if cfg!(windows) { "NUL" } else { "/dev/null" };
        let mut c = Command::new(&self.bin);
        c.arg("-c")
            .arg(format!("core.hooksPath={null}"))
            .args(["-c", "protocol.ext.allow=never"])
            .args(["-c", "core.fsmonitor=false"])
            .args(["-c", "gc.auto=0"])
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GCM_INTERACTIVE", "never")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .stdin(Stdio::null());
        if let Some(d) = git_dir {
            c.arg("--git-dir").arg(dots_core::paths::simplify(d));
        }
        c
    }

    /// Run git; stdout (trimmed of one trailing newline) on success, else the first lines of
    /// stderr.
    pub fn run(&self, git_dir: Option<&Path>, args: &[&str]) -> Result<String, String> {
        let out = self
            .command(git_dir)
            .args(
                args.iter()
                    .map(|a| dots_core::paths::simplify_str(a).into_owned()),
            )
            .output()
            .map_err(|e| format!("could not run git: {e}"))?;
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout);
            Ok(s.strip_suffix('\n').unwrap_or(&s).to_string())
        } else {
            Err(failure_text(&out.stderr, out.status.code()))
        }
    }

    /// Like [`Git::run`] but returns raw stdout bytes.
    pub fn run_bytes(&self, git_dir: Option<&Path>, args: &[&str]) -> Result<Vec<u8>, String> {
        let out = self
            .command(git_dir)
            .args(
                args.iter()
                    .map(|a| dots_core::paths::simplify_str(a).into_owned()),
            )
            .output()
            .map_err(|e| format!("could not run git: {e}"))?;
        if out.status.success() {
            Ok(out.stdout)
        } else {
            Err(failure_text(&out.stderr, out.status.code()))
        }
    }

    /// Three-way merge of text (`git merge-file -p`): the merged bytes (with standard conflict
    /// markers where the sides disagree) and the number of conflicts. Nothing is read from or
    /// written to a repository.
    pub fn merge_file(
        &self,
        ours: &[u8],
        base: &[u8],
        theirs: &[u8],
    ) -> Result<(Vec<u8>, usize), String> {
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        let mut paths = Vec::new();
        for (name, bytes) in [("ours", ours), ("base", base), ("theirs", theirs)] {
            let p = dir.path().join(name);
            std::fs::write(&p, bytes).map_err(|e| e.to_string())?;
            paths.push(p);
        }
        let out = self
            .command(None)
            .args([
                "merge-file",
                "-p",
                "-L",
                "yours",
                "-L",
                "base",
                "-L",
                "theirs",
            ])
            .args(paths.iter().map(|p| dots_core::paths::simplify(p)))
            .output()
            .map_err(|e| format!("could not run git: {e}"))?;
        match out.status.code() {
            Some(n) if (0..=127).contains(&n) => Ok((out.stdout, n as usize)),
            code => Err(failure_text(&out.stderr, code)),
        }
    }

    /// Does the command exit 0? (`cat-file -e`, `rev-parse --verify --quiet`.)
    pub fn succeeds(&self, git_dir: Option<&Path>, args: &[&str]) -> bool {
        self.command(git_dir)
            .args(
                args.iter()
                    .map(|a| dots_core::paths::simplify_str(a).into_owned()),
            )
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }
}

fn failure_text(stderr: &[u8], code: Option<i32>) -> String {
    let text = String::from_utf8_lossy(stderr);
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .take(3)
        .collect();
    if lines.is_empty() {
        format!("git exited with status {}", code.unwrap_or(-1))
    } else {
        lines.join("; ")
    }
}
