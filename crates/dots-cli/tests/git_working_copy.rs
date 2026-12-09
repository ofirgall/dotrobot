//! A git package that is a working copy (`dst`, `branch`, `build`), through the real binary in a
//! `--home` sandbox: the plan, the clone in the user's folder, the lock row and the labels
//! (spec `provider-contract`: "Git clone destination", "Git working copies", "Git build step",
//! "Built commit").
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use dots_testkit::GitRepo;

struct Sb {
    tmp: tempfile::TempDir,
    home: PathBuf,
    root: PathBuf,
    machine: PathBuf,
    remote: GitRepo,
}

fn write(p: &Path, text: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

/// A remote with two commits on `main`; a package `app` declaring the working copy.
fn sandbox(extra: &str) -> (Sb, String, String) {
    let tmp = tempfile::tempdir().unwrap();
    let remote = GitRepo::init(&tmp.path().join("remote"));
    remote.write("f", "1");
    let first = remote.commit("one");
    remote.write("f", "2");
    let second = remote.commit("two");
    let root = tmp.path().join("repo");
    write(&root.join("dots.toml"), "schema = 1\nname = \"t\"\n");
    write(
        &root.join("packages/app/package.toml"),
        &format!(
            "schema = 1\nname = \"app\"\n[providers.git]\nurl = {:?}\ndst = \"~/workspace/app\"\nbranch = \"main\"\nbuild = \"echo built >> $HOME/marker\"\ncheck = \"test -f $HOME/marker\"\nshell = \"sh\"\n{extra}",
            remote.dir.display().to_string()
        ),
    );
    write(
        &root.join("bundles/all.toml"),
        "schema = 1\npackages = [\"app\"]\n",
    );
    let home = tmp.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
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
            root,
            machine,
            remote,
        },
        first,
        second,
    )
}

fn run(b: &Sb, args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_dots"))
        .env_clear()
        .envs(dots_testkit::system_env())
        .env("PATH", dots_testkit::system_path())
        .env("DOTS_PROVIDERS", "git")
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

fn lock_text(b: &Sb) -> String {
    std::fs::read_to_string(b.root.join("dots.lock")).unwrap_or_default()
}

fn clone_head(b: &Sb) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(b.home.join("workspace/app"))
        .args(["rev-parse", "HEAD"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn builds(b: &Sb) -> usize {
    std::fs::read_to_string(b.home.join("marker")).map_or(0, |t| t.lines().count())
}

#[test]
fn clone_in_a_workspace_folder_is_planned_and_built() {
    let (b, _, second) = sandbox("");
    let (code, out, err) = run(&b, &["plan"]);
    assert_eq!(code, 0, "{out}{err}");
    let dst = b.home.join("workspace/app");
    assert!(
        out.contains(&format!(
            "clone --branch main {} {}",
            b.remote.dir.display(),
            dst.display()
        )),
        "{out}"
    );
    assert!(out.contains("echo built"), "{out}");
    let (code, out, err) = run(&b, &["apply", "--yes"]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(clone_head(&b), second);
    assert_eq!(builds(&b), 1);
    assert!(
        lock_text(&b).contains(&format!("rev = \"{second}\"")),
        "{}",
        lock_text(&b)
    );
    assert!(b.home.join(".local/state/dots/git-builds.json").is_file());
    // Nothing left to do.
    let (code, out, _) = run(&b, &["plan", "--check"]);
    assert_eq!(code, 0, "{out}");
}

#[test]
fn fresh_machine_with_an_older_lock_builds_the_tip_and_the_row_moves() {
    let (b, first, second) = sandbox("");
    let (code, out, err) = run(&b, &["apply", "--yes"]);
    assert_eq!(code, 0, "{out}{err}");
    // A fresh machine: nothing built, no clone, and a lock that names the older commit.
    std::fs::remove_dir_all(b.home.join("workspace")).unwrap();
    std::fs::remove_dir_all(b.home.join(".local")).unwrap();
    std::fs::remove_file(b.home.join("marker")).unwrap();
    let old = lock_text(&b).replace(&second, &first);
    assert!(old.contains(&first), "{old}");
    write(&b.root.join("dots.lock"), &old);

    let (code, plan, err) = run(&b, &["plan"]);
    assert_eq!(code, 0, "{plan}{err}");
    assert!(plan.contains("install"), "{plan}");
    // The row moves: the old commit is on its left, and nothing checks it out.
    assert!(plan.contains("Lock") && plan.contains(&first), "{plan}");
    assert!(!plan.contains("checkout"), "{plan}");

    let (code, out, err) = run(&b, &["apply", "--yes"]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(clone_head(&b), second, "the tip, not the locked commit");
    let new = lock_text(&b);
    assert!(new.contains(&format!("rev = \"{second}\"")), "{new}");
    assert!(!new.contains(&first), "{new}");
}

#[test]
fn edits_are_labelled_in_the_plan_and_built_as_they_are() {
    let (b, _, second) = sandbox("");
    assert_eq!(run(&b, &["apply", "--yes"]).0, 0);
    let dst = b.home.join("workspace/app");
    std::fs::write(dst.join("f"), "my edit").unwrap();
    b.remote.write("f", "3");
    b.remote.commit("three");
    let (code, plan, err) = run(&b, &["plan", "--json"]);
    assert_eq!(code, 0, "{plan}{err}");
    let doc: serde_json::Value = serde_json::from_str(&plan).unwrap();
    let step = &doc["data"]["steps"][0];
    assert_eq!(step["action"], "upgrade", "{plan}");
    assert_eq!(
        step["note"], "uncommitted changes since the build; local changes, not pulled",
        "{plan}"
    );
    let text = run(&b, &["plan"]).1;
    assert!(text.contains("building it as is"), "{text}");
    let (code, out, err) = run(&b, &["apply", "--yes"]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(clone_head(&b), second, "not pulled");
    assert_eq!(std::fs::read_to_string(dst.join("f")).unwrap(), "my edit");
    assert_eq!(builds(&b), 2);
    // Built as it is: the version says so.
    let (_, status, _) = run(&b, &["status", "app"]);
    assert!(
        status.contains(&format!("{}-dirty", &second[..7])),
        "{status}"
    );
}

#[test]
fn a_folder_holding_something_else_is_refused() {
    let (b, _, _) = sandbox("");
    let other = GitRepo::init(&b.home.join("workspace/app"));
    other.write("mine", "keep");
    other.commit("mine");
    other.git(&[
        "remote",
        "add",
        "origin",
        "https://example.com/other/repo.git",
    ]);
    let (code, out, err) = run(&b, &["apply", "--yes"]);
    assert_ne!(code, 0, "{out}{err}");
    let all = format!("{out}{err}");
    assert!(all.contains("https://example.com/other/repo.git"), "{all}");
    assert!(all.contains("workspace/app"), "{all}");
    assert_eq!(
        std::fs::read_to_string(b.home.join("workspace/app/mine")).unwrap(),
        "keep"
    );
    assert_eq!(builds(&b), 0);
}

#[test]
fn remote_moved_is_outdated_and_upgrade_pulls_builds_and_records() {
    let (b, _, second) = sandbox("");
    assert_eq!(run(&b, &["apply", "--yes"]).0, 0);
    b.remote.write("f", "3");
    let third = b.remote.commit("three");
    let (code, out, err) = run(&b, &["outdated"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(
        out.contains(&second[..7]) && out.contains(&third[..7]),
        "{out}"
    );
    let (code, out, err) = run(&b, &["upgrade", "app"]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(clone_head(&b), third);
    assert_eq!(builds(&b), 2);
    assert!(
        lock_text(&b).contains(&format!("rev = \"{third}\"")),
        "{}",
        lock_text(&b)
    );
    let (_, out, _) = run(&b, &["outdated"]);
    assert!(out.contains("up to date"), "{out}");
}

fn declare_min_rev(b: &Sb, rev: &str) {
    let p = b.root.join("packages/app/package.toml");
    let mut t = std::fs::read_to_string(&p).unwrap();
    t.push_str(&format!("min_rev = \"{rev}\"\n"));
    std::fs::write(p, t).unwrap();
}

#[test]
fn min_rev_behind_is_planned_with_its_reason_and_apply_moves_the_clone() {
    let (b, _, second) = sandbox("");
    assert_eq!(run(&b, &["apply", "--yes"]).0, 0);
    b.remote.write("f", "3");
    let third = b.remote.commit("three");
    declare_min_rev(&b, &third[..7]);
    // Wide enough for the whole reason (a narrow terminal cuts it, see the test below).
    let (code, out, err) = run_cols(&b, "120", &["plan"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(
        out.contains(&format!(
            "built {} is older than min_rev {}",
            &second[..7],
            &third[..7]
        )),
        "{out}"
    );
    let (code, out, err) = run(&b, &["apply", "--yes"]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(clone_head(&b), third);
    let (code, out, _) = run(&b, &["plan", "--check"]);
    assert_eq!(code, 0, "{out}");
}

fn run_cols(b: &Sb, cols: &str, args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_dots"))
        .env_clear()
        .envs(dots_testkit::system_env())
        .env("PATH", dots_testkit::system_path())
        .env("DOTS_PROVIDERS", "git")
        .env("HOME", b.tmp.path().join("sentinel"))
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("COLUMNS", cols)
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

#[test]
fn min_rev_plan_row_shows_the_floor_and_keeps_the_reason_when_narrow() {
    let (b, _, second) = sandbox("");
    assert_eq!(run(&b, &["apply", "--yes"]).0, 0);
    b.remote.write("f", "3");
    let third = b.remote.commit("three");
    declare_min_rev(&b, &third[..7]);
    // Too narrow for the whole reason: it is cut, not dropped, and the floor stays visible.
    let (code, out, err) = run_cols(&b, "64", &["plan"]);
    assert_eq!(code, 0, "{out}{err}");
    let row = out
        .lines()
        .find(|l| l.contains(" app "))
        .unwrap_or_else(|| panic!("{out}"));
    assert!(row.contains(&format!("\u{2265}{}", &third[..7])), "{row}");
    assert!(
        row.contains(&format!("built {} is older", &second[..7])),
        "{row}"
    );
    assert!(row.chars().count() <= 64, "{row}");
    let (_, json, _) = run(&b, &["plan", "--json"]);
    assert!(
        json.contains(&format!("\"min_rev\": \"{}\"", &third[..7])),
        "{json}"
    );
}

#[test]
fn min_rev_with_local_changes_fails_and_leaves_the_clone() {
    let (b, _, second) = sandbox("");
    assert_eq!(run(&b, &["apply", "--yes"]).0, 0);
    b.remote.write("f", "3");
    let third = b.remote.commit("three");
    declare_min_rev(&b, &third[..7]);
    let f = b.home.join("workspace/app/f");
    std::fs::write(&f, "mine").unwrap();
    let (code, out, err) = run(&b, &["apply", "--yes"]);
    assert_ne!(code, 0, "{out}{err}");
    let all = format!("{out}{err}");
    assert!(all.contains("min-rev-not-reached"), "{all}");
    assert!(all.contains("local changes, not pulled"), "{all}");
    assert_eq!(clone_head(&b), second);
    assert_eq!(std::fs::read_to_string(&f).unwrap(), "mine");
    assert_eq!(builds(&b), 1);
}

#[test]
fn min_rev_that_cannot_be_checked_warns_and_changes_nothing() {
    let (b, _, _) = sandbox("");
    assert_eq!(run(&b, &["apply", "--yes"]).0, 0);
    let clone = b.home.join("workspace/app");
    let st = Command::new("git")
        .arg("-C")
        .arg(&clone)
        .args(["remote", "set-url", "origin"])
        .arg(b.tmp.path().join("gone"))
        .status()
        .unwrap();
    assert!(st.success());
    declare_min_rev(&b, "1234567");
    let (code, out, err) = run(&b, &["plan", "--check"]);
    assert_eq!(code, 0, "{out}{err}");
    let all = format!("{out}{err}");
    assert!(
        all.contains("app: min_rev 1234567 could not be checked (fetch failed"),
        "{all}"
    );
}
