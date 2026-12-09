//! `min_rev` on a `script` package, end to end through the real CLI: the registry wraps each
//! script provider, so these catch a wrapper that drops the script's own `stale_reason` and
//! `built_commit` (kv-env: "no build to read (this provider does not record commits)").

#![cfg(unix)]

use std::path::PathBuf;
use std::process::{Command, Stdio};

use dots_testkit::GitRepo;

struct Sb {
    tmp: tempfile::TempDir,
    home: PathBuf,
    repo: GitRepo,
    machine: PathBuf,
    /// The checkout `version` reads (a clone of the remote, tracking `origin/main`).
    work: PathBuf,
    /// Commits of the remote's `main`, oldest first.
    commits: Vec<String>,
}

fn git(dir: &std::path::Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=T", "-c", "user.email=t@example.com"])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// A remote with three commits; `work` cloned from it and checked out at `at`; package `env`
/// whose `version` prints `work`'s HEAD, with `min_rev` = `min`.
fn sandbox(at: usize, min: usize) -> Sb {
    let tmp = tempfile::tempdir().unwrap();
    let remote = GitRepo::init(&tmp.path().join("remote"));
    let mut commits = Vec::new();
    for (i, m) in ["one", "two", "three"].iter().enumerate() {
        remote.write("f", &i.to_string());
        commits.push(remote.commit(m));
    }
    let work = tmp.path().join("work");
    git(
        tmp.path(),
        &["clone", "-q", &remote.dir.to_string_lossy(), "work"],
    );
    git(&work, &["reset", "-q", "--hard", &commits[at]]);
    let w = work.display();
    let repo = GitRepo::init(&tmp.path().join("repo"));
    repo.write("dots.toml", "schema = 1\nname = \"t\"\n");
    repo.write(
        "packages/env/package.toml",
        &format!(
            "schema = 1\nname = \"env\"\n\n[providers.script]\ncheck = \"true\"\nversion = \"git -C {w} rev-parse HEAD\"\ninstall = \"true\"\nupgrade = \"git -C {w} merge -q --ff-only origin/main\"\nrepo = \"{w}\"\nmin_rev = \"{}\"\npin_on_commit = true\n",
            &commits[min][..7]
        ),
    );
    repo.write("bundles/all.toml", "schema = 1\npackages = [\"env\"]\n");
    repo.commit("initial");
    let home = tmp.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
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
        work,
        commits,
    }
}

fn run(b: &Sb, args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_dots"))
        .env_clear()
        .envs(dots_testkit::system_env())
        .env("PATH", dots_testkit::system_path())
        .env("DOTS_PROVIDERS", "script")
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

fn pkg_text(b: &Sb) -> String {
    std::fs::read_to_string(b.repo.dir.join("packages/env/package.toml")).unwrap()
}

#[test]
fn a_script_behind_min_rev_is_planned_and_apply_moves_it() {
    let b = sandbox(0, 1);
    let (code, out, err) = run(&b, &["plan", "--packages-only", "--json"]);
    let all = format!("{out}{err}");
    assert_eq!(code, 0, "{all}");
    let want = format!(
        "built {} is older than min_rev {}",
        &b.commits[0][..7],
        &b.commits[1][..7]
    );
    assert!(all.contains(&want), "{all}");

    let (code, out, err) = run(&b, &["apply", "--packages-only", "--yes"]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(git(&b.work, &["rev-parse", "HEAD"]), b.commits[2]);
}

#[test]
fn from_build_raises_a_script_min_rev() {
    let b = sandbox(2, 0);
    let (code, out, err) = run(&b, &["pin", "--from-build"]);
    let all = format!("{out}{err}");
    assert_eq!(code, 0, "{all}");
    assert!(!all.contains("no build to read"), "{all}");
    assert!(
        pkg_text(&b).contains(&format!("min_rev = \"{}\"", &b.commits[2][..7])),
        "{all}\n{}",
        pkg_text(&b)
    );
}
