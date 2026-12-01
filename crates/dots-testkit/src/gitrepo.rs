//! A throwaway git repository to act as a "remote" source in tests: no network, no user git
//! config (identity and signing are set per command).

use std::path::{Path, PathBuf};
use std::process::Command;

pub struct GitRepo {
    pub dir: PathBuf,
}

impl GitRepo {
    /// `git init -b main` in `dir` (created if needed).
    pub fn init(dir: &Path) -> GitRepo {
        std::fs::create_dir_all(dir).unwrap();
        let r = GitRepo {
            dir: dir.to_path_buf(),
        };
        r.git(&["init", "--quiet", "-b", "main"]);
        r
    }

    /// Run git in the repo; panics on failure. Returns trimmed stdout.
    pub fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(&self.dir)
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.com",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "tag.gpgsign=false",
                "-c",
                "core.hooksPath=/dev/null",
            ])
            .args(args)
            .env(
                "GIT_CONFIG_GLOBAL",
                if cfg!(windows) { "NUL" } else { "/dev/null" },
            )
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .expect("git runs");
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    /// Write a file (parents created) in the working tree.
    pub fn write(&self, rel: &str, text: &str) -> &GitRepo {
        let p = self.dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
        self
    }

    /// `git rm` a file.
    pub fn remove(&self, rel: &str) -> &GitRepo {
        self.git(&["rm", "--quiet", "-f", rel]);
        self
    }

    /// Stage everything and commit; returns the new commit id.
    pub fn commit(&self, message: &str) -> String {
        self.git(&["add", "-A"]);
        self.git(&["commit", "--quiet", "-m", message]);
        self.git(&["rev-parse", "HEAD"])
    }

    pub fn tag(&self, name: &str) {
        self.git(&["tag", name]);
    }

    pub fn branch(&self, name: &str) {
        self.git(&["branch", name]);
    }

    pub fn checkout(&self, name: &str) {
        self.git(&["checkout", "--quiet", name]);
    }

    pub fn head(&self) -> String {
        self.git(&["rev-parse", "HEAD"])
    }

    /// A small valid dots repo: `dots.toml`, bundle `cli` (fd, ripgrep) and packages `fd` and
    /// `ripgrep`, each with a description. Not committed.
    pub fn write_dots_repo(&self) -> &GitRepo {
        self.write("dots.toml", "schema = 1\nname = \"fixture\"\n")
            .write(
                "bundles/cli.toml",
                "schema = 1\ndescription = \"Everyday command-line tools\"\npackages = [\"fd\", \"ripgrep\"]\n",
            )
            .write(
                "packages/fd/package.toml",
                "schema = 1\nname = \"fd\"\ndescription = \"A fast find alternative\"\n",
            )
            .write(
                "packages/ripgrep/package.toml",
                "schema = 1\nname = \"ripgrep\"\ndescription = \"Line-oriented search tool\"\nbin = \"rg\"\n",
            )
    }
}
