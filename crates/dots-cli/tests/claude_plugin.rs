//! The `claude-plugin` provider through the real CLI, against a fake `claude` script that keeps
//! a registry in files under `CLAUDE_CONFIG_DIR` (change `add-claude-plugin-provider`).
//!
//! Three config dirs (`~/.claude` and two found through `config_dirs`) link their `settings.json`
//! to one file of the repo, which already enables the plugin.

#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use dots_testkit::GitRepo;

const FAKE_CLAUDE: &str = include_str!("fixtures/fake-claude.sh");
const SETTINGS: &str =
    "{\n  \"model\": \"opus\",\n  \"enabledPlugins\": {\n    \"pm@mk\": true\n  }\n}\n";
const SETTINGS_WITHOUT: &str =
    "{\n  \"model\": \"opus\",\n  \"enabledPlugins\": {\n    \"other@x\": true\n  }\n}\n";

struct Sb {
    tmp: tempfile::TempDir,
    home: PathBuf,
    repo: GitRepo,
    machine: PathBuf,
}

fn sandbox(settings: &str) -> Sb {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let bin = home.join(".local/bin/claude");
    std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
    std::fs::write(&bin, FAKE_CLAUDE).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let repo = GitRepo::init(&tmp.path().join("repo"));
    repo.write(
        "dots.toml",
        "schema = 1\nname = \"t\"\n\n[provider.claude-plugin]\nconfig_dirs = [\"~/prof/*\"]\n",
    );
    repo.write(
        "packages/pm/package.toml",
        "schema = 1\nname = \"pm\"\n\n[providers.claude-plugin]\nmarketplace = \"mk\"\nsource = { github = \"o/r\" }\n",
    );
    repo.write("bundles/all.toml", "schema = 1\npackages = [\"pm\"]\n");
    repo.write("settings.json", settings);
    repo.commit("initial");
    for d in [".claude", "prof/a", "prof/b"] {
        let dir = home.join(d);
        std::fs::create_dir_all(&dir).unwrap();
        std::os::unix::fs::symlink(repo.dir.join("settings.json"), dir.join("settings.json"))
            .unwrap();
    }
    let machine = tmp.path().join("machine.toml");
    std::fs::write(
        &machine,
        format!(
            "schema = 1\nroot = {:?}\nbundles = [\"all\"]\n",
            repo.dir.display().to_string()
        ),
    )
    .unwrap();
    Sb {
        tmp,
        home,
        repo,
        machine,
    }
}

fn run(b: &Sb, args: &[&str], rewrite: bool) -> (i32, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_dots"));
    cmd.env_clear()
        .envs(dots_testkit::system_env())
        .env("PATH", dots_testkit::system_path())
        .env("HOME", &b.home)
        .env("FAKE_MARKET", "mk")
        .env("FAKE_LOG", b.tmp.path().join("claude.log"))
        .current_dir(b.tmp.path())
        .arg("--home")
        .arg(&b.home)
        .arg("--machine-config")
        .arg(&b.machine)
        .args(args)
        .stdin(Stdio::null());
    if rewrite {
        cmd.env("FAKE_REWRITE", "1");
    }
    let o = cmd.output().unwrap();
    (
        o.status.code().unwrap_or(-1),
        format!(
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        ),
    )
}

fn plugins_of(b: &Sb, dir: &str) -> String {
    std::fs::read_to_string(b.home.join(dir).join("fake/plugins")).unwrap_or_default()
}

fn settings(b: &Sb) -> String {
    std::fs::read_to_string(b.repo.dir.join("settings.json")).unwrap()
}

fn is_link(p: &Path) -> bool {
    std::fs::symlink_metadata(p)
        .unwrap()
        .file_type()
        .is_symlink()
}

#[test]
fn linked_settings_stay_unchanged_when_dots_registers_and_installs() {
    let b = sandbox(SETTINGS);
    let (code, out) = run(&b, &["plan", "--packages-only"], false);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("pm"), "{out}");
    assert!(out.contains("claude-plugin"), "{out}");

    // The fake CLI rewrites settings.json on install: dots writes the file back and says so.
    let (code, out) = run(&b, &["apply", "--packages-only", "--yes"], true);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("claude-settings-restored"), "{out}");
    assert_eq!(settings(&b), SETTINGS);
    for d in [".claude", "prof/a", "prof/b"] {
        assert!(plugins_of(&b, d).contains("pm@mk"), "{d}");
        assert!(is_link(&b.home.join(d).join("settings.json")), "{d}");
    }
    // Nothing changed in the repo (the one file, linked three times).
    let status = Command::new("git")
        .arg("-C")
        .arg(&b.repo.dir)
        .args(["status", "--porcelain", "--", ".", ":!dots.lock"])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&status.stdout), "", "git status");
    // Every registration and install ran from the stable scratch dir where it must.
    let log = std::fs::read_to_string(b.tmp.path().join("claude.log")).unwrap();
    let adds: Vec<&str> = log
        .lines()
        .filter(|l| l.contains("marketplace add"))
        .collect();
    assert_eq!(adds.len(), 3, "{log}");
    for l in adds {
        assert!(l.contains("claude-plugin/scope|"), "{l}");
        assert!(
            l.ends_with("plugin marketplace add o/r --scope local"),
            "{l}"
        );
    }

    // A second apply is a no-op.
    let before = std::fs::read_to_string(b.tmp.path().join("claude.log")).unwrap();
    let (code, out) = run(&b, &["apply", "--packages-only", "--yes"], true);
    assert_eq!(code, 0, "{out}");
    let after = std::fs::read_to_string(b.tmp.path().join("claude.log")).unwrap();
    assert!(
        !after[before.len()..].contains("plugin install"),
        "{}",
        &after[before.len()..]
    );
}

#[test]
fn a_settings_file_without_the_entry_gains_one_line_once() {
    let b = sandbox(SETTINGS_WITHOUT);
    let (code, out) = run(&b, &["apply", "--packages-only", "--yes"], false);
    assert_eq!(code, 0, "{out}");
    let got = settings(&b);
    assert_eq!(
        got,
        "{\n  \"model\": \"opus\",\n  \"enabledPlugins\": {\n    \"other@x\": true,\n    \"pm@mk\": true\n  }\n}\n"
    );
    let diff = Command::new("git")
        .arg("-C")
        .arg(&b.repo.dir)
        .args(["diff", "--numstat"])
        .output()
        .unwrap();
    // One added line, one changed (the comma of the entry before it).
    assert_eq!(
        String::from_utf8_lossy(&diff.stdout).trim(),
        "2\t1\tsettings.json"
    );
}

#[test]
fn the_machine_config_overrides_the_repos_config_dir_settings() {
    let b = sandbox(SETTINGS);
    // The repo sets nothing; the machine turns discovery off and names two dirs.
    b.repo
        .write("dots.toml", "schema = 1\nname = \"t\"\n")
        .commit("no provider table");
    let mut machine = std::fs::read_to_string(&b.machine).unwrap();
    machine
        .push_str("\n[provider.claude-plugin]\ndiscover = false\nconfig_dirs = [\"~/prof/*\"]\n");
    std::fs::write(&b.machine, machine).unwrap();
    let (code, out) = run(&b, &["apply", "--packages-only", "--yes"], false);
    assert_eq!(code, 0, "{out}");
    assert!(plugins_of(&b, "prof/a").contains("pm@mk"));
    assert!(plugins_of(&b, "prof/b").contains("pm@mk"));
    // `~/.claude` is a default dir only when discovery is on.
    assert_eq!(plugins_of(&b, ".claude"), "");
}
