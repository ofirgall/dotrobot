//! `dots edit`: the command surface (task 1.3 of `cli-edit`).

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

struct Sandbox {
    _tmp: tempfile::TempDir,
    base: PathBuf,
    home: PathBuf,
}

impl Sandbox {
    fn new() -> Sandbox {
        let tmp = tempfile::tempdir().unwrap();
        let base = dots_testkit::canonical(tmp.path());
        let repo = base.join("repo");
        let home = base.join("home");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(repo.join("packages/ghostty")).unwrap();
        fs::write(repo.join("dots.toml"), "schema = 1\n").unwrap();
        fs::write(
            repo.join("packages/ghostty/package.toml"),
            "schema = 1\nname = \"ghostty\"\n",
        )
        .unwrap();
        fs::write(
            base.join("machine.toml"),
            format!("schema = 1\nroot = {:?}\n", repo.display().to_string()),
        )
        .unwrap();
        Sandbox {
            _tmp: tmp,
            base,
            home,
        }
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_dots"))
            .env_clear()
            .envs(dots_testkit::system_env())
            .env("PATH", dots_testkit::system_path())
            .env("DOTS_PROVIDERS", "none")
            .env("HOME", self.base.join("sentinel"))
            .current_dir(&self.base)
            .arg("--home")
            .arg(&self.home)
            .arg("--machine-config")
            .arg(self.base.join("machine.toml"))
            .args(args)
            .output()
            .unwrap()
    }
}

#[test]
fn help_lists_edit() {
    let out = Sandbox::new().run(&["--help", "--color", "never"]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.lines().any(|l| l.trim_start().starts_with("edit ")),
        "{text}"
    );
}

#[test]
fn write_without_expect_is_a_usage_error() {
    let out = Sandbox::new().run(&["edit", "ghostty", "--write"]);
    assert_eq!(out.status.code(), Some(64), "{out:?}");
}

#[test]
fn expect_without_write_is_a_usage_error() {
    let out = Sandbox::new().run(&["edit", "ghostty", "--expect", "none"]);
    assert_eq!(out.status.code(), Some(64), "{out:?}");
}

#[test]
fn unknown_kind_is_a_usage_error() {
    let out = Sandbox::new().run(&["edit", "ghostty", "--kind", "thing"]);
    assert_eq!(out.status.code(), Some(64), "{out:?}");
}

#[test]
fn known_kinds_parse() {
    let s = Sandbox::new();
    for k in ["package", "file", "bundle", "override", "todo", "machine"] {
        let out = s.run(&["edit", "ghostty", "--kind", k, "--machine"]);
        assert_ne!(out.status.code(), Some(64), "{k}: {out:?}");
    }
}
