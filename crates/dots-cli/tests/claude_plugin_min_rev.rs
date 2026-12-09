//! `dots pin --from-build` for a `claude-plugin` package with a `github` source (change
//! `add-claude-plugin-provider`, scenario "Newer plugin build"), through the real binary with the
//! fake `claude` script and a local repository standing in for `https://github.com/o/r`
//! (`DOTS_GITHUB_URL`).

#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use dots_testkit::GitRepo;

const FAKE_CLAUDE: &str = include_str!("fixtures/fake-claude.sh");

struct Sb {
    tmp: tempfile::TempDir,
    home: PathBuf,
    repo: GitRepo,
    machine: PathBuf,
    /// Commits of the origin's default branch, oldest first.
    commits: Vec<String>,
}

/// A Claude config dir with the plugin installed at `commit`.
fn seed_dir(dir: &std::path::Path, commit: &str) {
    std::fs::create_dir_all(dir.join("fake")).unwrap();
    std::fs::create_dir_all(dir.join("plugins")).unwrap();
    std::fs::write(dir.join("fake/market"), "github o/r\n").unwrap();
    std::fs::write(dir.join("fake/plugins"), "pm@mk 1.0.0\n").unwrap();
    std::fs::write(
        dir.join("plugins/installed_plugins.json"),
        format!(
            r#"{{"version":2,"plugins":{{"pm@mk":[{{"scope":"user","gitCommitSha":"{commit}"}}]}}}}"#
        ),
    )
    .unwrap();
    std::fs::write(
        dir.join("settings.json"),
        "{\n  \"enabledPlugins\": {\n    \"pm@mk\": true\n  }\n}\n",
    )
    .unwrap();
}

fn sandbox(installed: usize) -> Sb {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let bin = home.join(".local/bin/claude");
    std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
    std::fs::write(&bin, FAKE_CLAUDE).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let origin = GitRepo::init(&tmp.path().join("gh/o/r"));
    let commits: Vec<String> = ["one", "two", "three"]
        .iter()
        .map(|n| {
            origin.write(n, n);
            origin.commit(n)
        })
        .collect();
    // `~/.claude` has the plugin installed at `commits[installed]`.
    seed_dir(&home.join(".claude"), &commits[installed]);
    let repo = GitRepo::init(&tmp.path().join("repo"));
    repo.write("dots.toml", "schema = 1\nname = \"t\"\n");
    repo.write(
        "packages/pm/package.toml",
        &format!(
            "schema = 1\nname = \"pm\"\n\n[providers.claude-plugin]\nmarketplace = \"mk\"\nsource = {{ github = \"o/r\" }}\nmin_rev = \"{}\"  # the floor\npin_on_commit = true\n",
            &commits[0][..7]
        ),
    );
    repo.write("bundles/all.toml", "schema = 1\npackages = [\"pm\"]\n");
    repo.commit("initial");
    let machine = tmp.path().join("machine.toml");
    std::fs::write(
        &machine,
        format!(
            "schema = 1\nroot = {:?}\nbundles = [\"all\"]\n\n[provider.claude-plugin]\ndiscover = false\nconfig_dirs = [\"~/.claude\"]\n",
            repo.dir.display().to_string()
        ),
    )
    .unwrap();
    Sb {
        tmp,
        home,
        repo,
        machine,
        commits,
    }
}

fn run(b: &Sb, args: &[&str]) -> (i32, String) {
    run_env(b, args, &[])
}

fn run_env(b: &Sb, args: &[&str], env: &[(&str, &str)]) -> (i32, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_dots"))
        .env_clear()
        .envs(env.iter().copied())
        .envs(dots_testkit::system_env())
        .env("PATH", dots_testkit::system_path())
        .env("HOME", &b.home)
        .env("FAKE_MARKET", "mk")
        .env("DOTS_GITHUB_URL", b.tmp.path().join("gh"))
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .current_dir(b.tmp.path())
        .arg("--home")
        .arg(&b.home)
        .arg("--machine-config")
        .arg(&b.machine)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    (
        o.status.code().unwrap_or(-1),
        format!(
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        ),
    )
}

/// A `git` in the sandbox home's `.nix-profile/bin` (the first place dots looks for git) that
/// logs every call to `<tmp>/git.log` and runs the real one.
fn install_git_shim(b: &Sb) {
    let real = std::env::split_paths(&dots_testkit::system_path())
        .map(|d| d.join("git"))
        .find(|g| g.is_file())
        .expect("git on PATH");
    let shim = b.home.join(".nix-profile/bin/git");
    std::fs::create_dir_all(shim.parent().unwrap()).unwrap();
    let script = format!(
        "#!/bin/sh\necho \"$*\" >> '{}'\nexec '{}' \"$@\"\n",
        b.tmp.path().join("git.log").display(),
        real.display()
    );
    std::fs::write(&shim, script).unwrap();
    std::fs::set_permissions(&shim, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// How many `git ls-remote` calls the commands so far made.
fn ls_remote_calls(b: &Sb) -> usize {
    std::fs::read_to_string(b.tmp.path().join("git.log"))
        .unwrap_or_default()
        .lines()
        .filter(|l| l.contains("ls-remote"))
        .count()
}

fn package(b: &Sb) -> String {
    std::fs::read_to_string(b.repo.dir.join("packages/pm/package.toml")).unwrap()
}

#[test]
fn newer_plugin_build_raises_min_rev() {
    let b = sandbox(2);
    let before = package(&b);
    let (code, out) = run(&b, &["pin", "--from-build"]);
    assert_eq!(code, 0, "{out}");
    let after = package(&b);
    assert_eq!(
        after,
        before.replace(
            &format!("min_rev = \"{}\"", &b.commits[0][..7]),
            &format!("min_rev = \"{}\"", &b.commits[2][..7])
        )
    );
    assert!(
        out.contains(&format!(
            "pm: min_rev {} -> {}",
            &b.commits[0][..7],
            &b.commits[2][..7]
        )),
        "{out}"
    );
}

#[test]
fn a_build_that_is_min_rev_or_older_is_kept() {
    let b = sandbox(0);
    let before = package(&b);
    let (code, out) = run(&b, &["pin", "--from-build"]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(package(&b), before);
    assert!(
        out.contains(&format!(
            "pm: built {} is min_rev, kept",
            &b.commits[0][..7]
        )),
        "{out}"
    );
}

#[test]
fn a_plugin_behind_its_minimum_is_planned_as_an_upgrade() {
    // min_rev is the second commit, the plugin sits at the first.
    let b = sandbox(0);
    let text = package(&b).replace(&b.commits[0][..7], &b.commits[1][..7]);
    std::fs::write(b.repo.dir.join("packages/pm/package.toml"), text).unwrap();
    let (code, out) = run(&b, &["plan", "--json"]);
    assert_eq!(code, 0, "{out}");
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    let note = v["data"]["steps"][0]["note"].as_str().unwrap_or_default();
    assert!(
        note.contains(&format!(
            "built {} is older than min_rev {} (~/.claude)",
            &b.commits[0][..7],
            &b.commits[1][..7]
        )),
        "{out}"
    );
}

#[test]
fn an_upgrade_that_stays_behind_fails_with_min_rev_not_reached() {
    // The fake CLI refreshes and updates without moving the registry's commit.
    let b = sandbox(0);
    let text = package(&b).replace(&b.commits[0][..7], &b.commits[1][..7]);
    std::fs::write(b.repo.dir.join("packages/pm/package.toml"), text).unwrap();
    let (code, out) = run(&b, &["apply", "--packages-only", "--yes"]);
    assert_ne!(code, 0, "{out}");
    assert!(out.contains("min-rev-not-reached"), "{out}");
    assert!(out.contains("~/.claude"), "{out}");
    assert!(out.contains(&b.commits[0][..7]), "{out}");
}

/// The commit `~/.claude` has the plugin installed at.
fn installed_commit(b: &Sb) -> String {
    let v: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(b.home.join(".claude/plugins/installed_plugins.json")).unwrap(),
    )
    .unwrap();
    v["plugins"]["pm@mk"][0]["gitCommitSha"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn upgrade_moves_a_github_plugin_to_the_marketplace_tip() {
    // Installed at the second commit; the origin's tip is the third. The fake CLI lands
    // `FAKE_TIP` when the plugin is reinstalled, as the real one lands the marketplace's tip.
    let b = sandbox(1);
    let tip = b.commits[2].clone();
    let env = [("FAKE_TIP", tip.as_str())];
    // `plan` does not chase the tip: min_rev is met and nothing else differs.
    let (code, out) = run_env(&b, &["plan", "--json"], &env);
    assert_eq!(code, 0, "{out}");
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert!(
        v["data"]["steps"].as_array().is_none_or(Vec::is_empty),
        "{out}"
    );
    assert_eq!(installed_commit(&b), b.commits[1]);

    let (code, out) = run_env(&b, &["upgrade", "pm"], &env);
    assert_eq!(code, 0, "{out}");
    assert_eq!(installed_commit(&b), tip, "{out}");
    // The lock row the upgrade wrote leaves the next plan empty.
    let (code, out) = run_env(&b, &["plan", "--json"], &env);
    assert_eq!(code, 0, "{out}");
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert!(
        v["data"]["steps"].as_array().is_none_or(Vec::is_empty),
        "{out}"
    );

    let (code, out) = run_env(&b, &["upgrade", "pm"], &env);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("already at the newest commit"), "{out}");
}

#[test]
fn outdated_and_plan_never_ask_the_remote_for_the_tip() {
    let b = sandbox(1);
    install_git_shim(&b);
    let env = [("FAKE_TIP", b.commits[2].as_str())];
    for args in [
        &["outdated", "--refresh"][..],
        &["outdated"],
        &["plan", "--json"],
        &["status"],
    ] {
        let (_, out) = run_env(&b, args, &env);
        assert_eq!(ls_remote_calls(&b), 0, "{args:?}: {out}");
    }
    // The shim does see `dots upgrade`'s lookup.
    let (code, out) = run_env(&b, &["upgrade", "pm"], &env);
    assert_eq!(code, 0, "{out}");
    assert!(ls_remote_calls(&b) > 0, "{out}");
}

#[test]
fn upgrade_moves_only_the_config_dir_that_is_behind() {
    let b = sandbox(2);
    let second = b.home.join(".cswap");
    seed_dir(&second, &b.commits[1]);
    std::fs::write(
        &b.machine,
        std::fs::read_to_string(&b.machine).unwrap().replace(
            "config_dirs = [\"~/.claude\"]",
            "config_dirs = [\"~/.claude\", \"~/.cswap\"]",
        ),
    )
    .unwrap();
    let tip = b.commits[2].clone();
    let env = [("FAKE_TIP", tip.as_str())];
    let commit_of = |dir: &std::path::Path| {
        let v: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(dir.join("plugins/installed_plugins.json")).unwrap(),
        )
        .unwrap();
        v["plugins"]["pm@mk"][0]["gitCommitSha"]
            .as_str()
            .unwrap()
            .to_string()
    };
    // `~/.claude` is at the tip, `~/.cswap` is behind: the upgrade moves the behind dir.
    let (code, out) = run_env(&b, &["upgrade", "pm"], &env);
    assert_eq!(code, 0, "{out}");
    assert!(!out.contains("already at the newest commit"), "{out}");
    assert_eq!(commit_of(&second), tip, "{out}");
    assert_eq!(installed_commit(&b), tip, "{out}");
    // Both are at the tip now.
    let (code, out) = run_env(&b, &["upgrade", "pm"], &env);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("already at the newest commit"), "{out}");
}
