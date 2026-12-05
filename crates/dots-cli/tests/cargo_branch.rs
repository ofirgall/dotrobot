//! A cargo crate installed from a git `branch`, with a fake `cargo` and a real local git remote
//! (spec `provider-contract`: "Cargo and uv path and git sources", scenario "Fork branch
//! moves"): `outdated` and `status` compare the remote tip with the commit cargo recorded, and
//! `upgrade` re-runs `cargo install --locked --force --git .. --branch ..`.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use dots_testkit::GitRepo;

struct Sb {
    tmp: tempfile::TempDir,
    home: PathBuf,
    machine: PathBuf,
    remote: GitRepo,
}

fn write(p: &Path, text: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

/// The fake cargo logs its argv and, on `install`, records the remote branch tip the way cargo
/// does (`.crates2.json`, key `name version (git+url?branch=b#sha)`).
fn sandbox() -> (Sb, String) {
    let tmp = tempfile::tempdir().unwrap();
    let remote = GitRepo::init(&tmp.path().join("remote"));
    remote.write("f", "1");
    let first = remote.commit("one");
    let url = remote.dir.display().to_string();
    let root = tmp.path().join("repo");
    write(&root.join("dots.toml"), "schema = 1\nname = \"t\"\n");
    write(
        &root.join("packages/herdr/package.toml"),
        &format!(
            "schema = 1\nname = \"herdr\"\n[providers.cargo]\ngit = {url:?}\nbranch = \"fork\"\n"
        ),
    );
    write(
        &root.join("bundles/all.toml"),
        "schema = 1\npackages = [\"herdr\"]\n",
    );
    let home = tmp.path().join("home");
    let cargo = home.join(".cargo/bin/cargo");
    write(
        &cargo,
        &format!(
            "#!/bin/sh\necho \"$@\" >> \"{home}/argv.log\"\nif [ \"$1\" = install ]; then\n  sha=$(git -C \"{url}\" rev-parse refs/heads/fork)\n  printf '{{\"installs\":{{\"herdr 0.9.0 (git+{url}?branch=fork#%s)\":{{\"bins\":[\"herdr\"]}}}}}}' \"$sha\" > \"{home}/.cargo/.crates2.json\"\nfi\nexit 0\n",
            home = home.display(),
            url = url
        ),
    );
    std::fs::set_permissions(&cargo, std::fs::Permissions::from_mode(0o755)).unwrap();
    let machine = tmp.path().join("machine.toml");
    write(
        &machine,
        &format!(
            "schema = 1\nroot = {:?}\nbundles = [\"all\"]\n",
            root.display().to_string()
        ),
    );
    (
        Sb {
            tmp,
            home,
            machine,
            remote,
        },
        first,
    )
}

fn run(b: &Sb, args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_dots"))
        .env_clear()
        .envs(dots_testkit::system_env())
        .env("PATH", dots_testkit::system_path())
        .env("DOTS_PROVIDERS", "cargo")
        .env("CARGO_HOME", b.home.join(".cargo"))
        .env("HOME", b.tmp.path().join("sentinel"))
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
        String::from_utf8_lossy(&o.stdout).into_owned(),
        String::from_utf8_lossy(&o.stderr).into_owned(),
    )
}

fn installs(b: &Sb) -> Vec<String> {
    std::fs::read_to_string(b.home.join("argv.log"))
        .unwrap_or_default()
        .lines()
        .filter(|l| l.starts_with("install --locked"))
        .map(str::to_string)
        .collect()
}

fn on_fork(b: &Sb) {
    let git = |args: &[&str]| {
        let s = Command::new("git")
            .arg("-C")
            .arg(&b.remote.dir)
            .args(args)
            .status()
            .unwrap();
        assert!(s.success());
    };
    git(&["branch", "-f", "fork", "HEAD"]);
}

#[test]
fn a_moved_fork_branch_is_outdated_and_upgrade_forces_the_branch() {
    let (b, _) = sandbox();
    on_fork(&b);
    let (code, out, err) = run(&b, &["apply", "--yes"]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(installs(&b).len(), 1, "{:?}", installs(&b));
    // Unmoved: not listed, and apply does not rebuild.
    let (code, out, err) = run(&b, &["outdated"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("up to date"), "{out}");
    run(&b, &["apply", "--yes"]);
    assert_eq!(installs(&b).len(), 1);
    // Moved.
    b.remote.write("f", "2");
    let second = b.remote.commit("two");
    on_fork(&b);
    let (code, out, err) = run(&b, &["outdated", "--refresh"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("herdr") && out.contains(&second[..7]), "{out}");
    let (_, out, _) = run(&b, &["status"]);
    assert!(out.to_lowercase().contains("outdated"), "{out}");
    let (code, out, err) = run(&b, &["upgrade", "herdr"]);
    assert_eq!(code, 0, "{out}{err}");
    let all = installs(&b);
    assert_eq!(all.len(), 2, "{all:?}");
    assert!(
        all[1].starts_with("install --locked --force --git ")
            && all[1].ends_with("--branch fork herdr"),
        "{all:?}"
    );
    let (_, out, _) = run(&b, &["outdated", "--refresh"]);
    assert!(out.contains("up to date"), "{out}");
}

#[test]
fn apply_rebuilds_a_moved_branch_and_leaves_an_unmoved_one() {
    let (b, _) = sandbox();
    on_fork(&b);
    assert_eq!(run(&b, &["apply", "--yes"]).0, 0);
    b.remote.write("f", "2");
    b.remote.commit("two");
    on_fork(&b);
    let (code, out, err) = run(&b, &["apply", "--yes"]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(installs(&b).len(), 2, "{out}{err}");
    assert_eq!(run(&b, &["apply", "--yes"]).0, 0);
    assert_eq!(installs(&b).len(), 2);
}
