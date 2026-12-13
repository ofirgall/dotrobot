//! `dots pin` for packages that declare `min_rev` (change `pin-config-dependencies`): the hand
//! pin, `--from-build` and `--staged`, through the real binary with a git working-copy package
//! built in a `--home` sandbox. Spec scenarios: "Lowering a minimum needs the flag", "Raising a
//! minimum by hand", "Newer pushed build", "Older build", "Not pushed", "Opt out", "Unrelated
//! unstaged edits", "Hand edit wins", "Pin from the build".
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use dots_testkit::GitRepo;
use serde_json::Value;

struct Sb {
    tmp: tempfile::TempDir,
    home: PathBuf,
    /// The dots repo (a git repository of its own).
    repo: GitRepo,
    machine: PathBuf,
    remote: GitRepo,
    /// Commits of the remote's `main`, oldest first.
    commits: Vec<String>,
}

fn package_text(remote: &GitRepo, min_rev: &str, description: &str) -> String {
    format!(
        "schema = 1\nname = \"app\"\ndescription = \"{description}\"\n\n[providers.git]\nurl = {:?}\ndst = \"~/workspace/app\"\nbranch = \"main\"\nbuild = \"echo built >> $HOME/marker\"\ncheck = \"test -f $HOME/marker\"\nshell = \"sh\"\nmin_rev = \"{min_rev}\"  # the floor\npin_on_commit = true\n",
        remote.dir.display().to_string()
    )
}

/// A remote with three commits on `main`; package `app` with `min_rev` at the first, applied (so
/// the clone sits at the tip and the build is recorded).
fn sandbox() -> Sb {
    let tmp = tempfile::tempdir().unwrap();
    let remote = GitRepo::init(&tmp.path().join("remote"));
    let mut commits = Vec::new();
    for (i, m) in ["one", "two", "three"].iter().enumerate() {
        remote.write("f", &i.to_string());
        commits.push(remote.commit(m));
    }
    let repo = GitRepo::init(&tmp.path().join("repo"));
    repo.write("dots.toml", "schema = 1\nname = \"t\"\n");
    repo.write(
        "packages/app/package.toml",
        &package_text(&remote, &commits[0][..7], "old"),
    );
    repo.write("bundles/all.toml", "schema = 1\npackages = [\"app\"]\n");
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
    let b = Sb {
        tmp,
        home,
        repo,
        machine,
        remote,
        commits,
    };
    let o = run(&b, &["apply", "--yes"]);
    assert_eq!(o.0, 0, "{}{}", o.1, o.2);
    b
}

fn run_env(b: &Sb, env: &[(&str, &str)], args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_dots"))
        .env_clear()
        .envs(dots_testkit::system_env())
        .env("PATH", dots_testkit::system_path())
        .env("DOTS_PROVIDERS", "git")
        .env("HOME", b.tmp.path().join("sentinel"))
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .envs(env.iter().copied())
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

fn run(b: &Sb, args: &[&str]) -> (i32, String, String) {
    run_env(b, &[], args)
}

fn pkg_path(b: &Sb) -> PathBuf {
    b.repo.dir.join("packages/app/package.toml")
}

fn pkg_text(b: &Sb) -> String {
    std::fs::read_to_string(pkg_path(b)).unwrap()
}

fn set_min_rev(b: &Sb, rev: &str) {
    let text = pkg_text(b);
    let t = text.lines().map(|l| {
        if l.starts_with("min_rev") {
            format!("min_rev = \"{rev}\"  # the floor")
        } else {
            l.to_string()
        }
    });
    std::fs::write(pkg_path(b), t.collect::<Vec<_>>().join("\n") + "\n").unwrap();
}

fn clone_git(b: &Sb, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(b.home.join("workspace/app"))
        .args([
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@example.com",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn short(c: &str) -> &str {
    &c[..7]
}

fn validate(doc: &Value) {
    let schema: Value = serde_json::from_str(
        &std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas/dots-pin.schema.json"),
        )
        .unwrap(),
    )
    .unwrap();
    jsonschema::validator_for(&schema)
        .unwrap()
        .validate(doc)
        .unwrap_or_else(|e| panic!("{e}\n{doc}"));
}

#[test]
fn newer_pushed_build_raises_min_rev() {
    let b = sandbox();
    let before = pkg_text(&b);
    let (code, out, err) = run(&b, &["pin", "--from-build"]);
    assert_eq!(code, 0, "{out}{err}");
    let want = format!("min_rev = \"{}\"  # the floor", short(&b.commits[2]));
    let after = pkg_text(&b);
    assert!(after.contains(&want), "{after}");
    // Only that line changed.
    assert_eq!(
        before.replace(
            &format!("min_rev = \"{}\"", short(&b.commits[0])),
            "min_rev = \"X\""
        ),
        after.replace(
            &format!("min_rev = \"{}\"", short(&b.commits[2])),
            "min_rev = \"X\""
        )
    );
    assert!(
        out.contains(&format!(
            "app: min_rev {} -> {}",
            short(&b.commits[0]),
            short(&b.commits[2])
        )),
        "{out}"
    );
    // Same build again: it is min_rev now, kept.
    let (code, out, _) = run(&b, &["pin", "--from-build", "app"]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains(&format!(
            "app: built {} is min_rev, kept",
            short(&b.commits[2])
        )),
        "{out}"
    );
}

#[test]
fn from_build_json_lists_each_package() {
    let b = sandbox();
    let (code, out, err) = run(&b, &["pin", "--from-build", "--json"]);
    assert_eq!(code, 0, "{out}{err}");
    let v: Value = serde_json::from_str(&out).unwrap();
    validate(&v);
    let row = &v["data"]["packages"][0];
    assert_eq!(row["name"], "app");
    assert_eq!(row["from"], short(&b.commits[0]));
    assert_eq!(row["to"], short(&b.commits[2]));
    assert!(row["kept_reason"].is_null());
    let (_, out, _) = run(&b, &["pin", "--from-build", "--json"]);
    let v: Value = serde_json::from_str(&out).unwrap();
    validate(&v);
    assert!(v["data"]["packages"][0]["to"].is_null());
    assert!(
        v["data"]["packages"][0]["kept_reason"]
            .as_str()
            .unwrap()
            .contains("is min_rev"),
        "{v}"
    );
}

#[test]
fn older_build_is_kept_with_exit_zero() {
    let b = sandbox();
    // The remote moves on, and the minimum with it; this machine did not rebuild.
    b.remote.write("f", "4");
    let fourth = b.remote.commit("four");
    set_min_rev(&b, short(&fourth));
    let before = pkg_text(&b);
    let (code, out, err) = run(&b, &["pin", "--from-build"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(
        out.contains(&format!(
            "app: built {} is older than min_rev {}, kept",
            short(&b.commits[2]),
            short(&fourth)
        )),
        "{out}"
    );
    assert_eq!(pkg_text(&b), before);
}

#[test]
fn a_build_that_is_not_pushed_is_kept() {
    let b = sandbox();
    std::fs::write(b.home.join("workspace/app/f"), "mine").unwrap();
    clone_git(&b, &["commit", "-qam", "local"]);
    let local = clone_git(&b, &["rev-parse", "HEAD"]);
    assert_eq!(run(&b, &["apply", "--yes"]).0, 0);
    let before = pkg_text(&b);
    let (code, out, err) = run(&b, &["pin", "--from-build"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(
        out.contains(&format!(
            "app: {} is not on origin/main, kept",
            short(&local)
        )),
        "{out}"
    );
    assert_eq!(pkg_text(&b), before);
}

#[test]
fn a_dirty_build_is_kept() {
    let b = sandbox();
    std::fs::write(b.home.join("workspace/app/f"), "edited").unwrap();
    assert_eq!(run(&b, &["apply", "--yes"]).0, 0);
    let before = pkg_text(&b);
    let (code, out, err) = run(&b, &["pin", "--from-build"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(
        out.contains(&format!(
            "app: build of {} has local changes (-dirty), kept",
            short(&b.commits[2])
        )),
        "{out}"
    );
    assert_eq!(pkg_text(&b), before);
}

#[test]
fn dots_no_pin_changes_nothing() {
    let b = sandbox();
    let before = pkg_text(&b);
    let (code, out, err) = run_env(&b, &[("DOTS_NO_PIN", "1")], &["pin", "--from-build"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("skipped by DOTS_NO_PIN"), "{out}");
    assert_eq!(pkg_text(&b), before);
}

#[test]
fn lowering_a_minimum_needs_the_flag() {
    let b = sandbox();
    set_min_rev(&b, short(&b.commits[2]));
    let before = pkg_text(&b);
    let low = short(&b.commits[0]).to_string();
    let (code, out, err) = run(&b, &["pin", "app", &low]);
    assert_eq!(code, 1, "{out}{err}");
    let all = format!("{out}{err}");
    assert!(all.contains("min_rev would go down"), "{all}");
    assert!(all.contains("--allow-downgrade"), "{all}");
    assert_eq!(pkg_text(&b), before);
    let (code, out, err) = run(&b, &["pin", "app", &low, "--allow-downgrade"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(
        pkg_text(&b).contains(&format!("min_rev = \"{low}\"")),
        "{}",
        pkg_text(&b)
    );
    assert!(!pkg_text(&b).contains("version"), "{}", pkg_text(&b));
}

#[test]
fn raising_a_minimum_by_hand_needs_no_flag() {
    let b = sandbox();
    let new = short(&b.commits[1]).to_string();
    let (code, out, err) = run(&b, &["pin", "app", &new]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(
        pkg_text(&b).contains(&format!("min_rev = \"{new}\"  # the floor")),
        "{}",
        pkg_text(&b)
    );
}

#[test]
fn pin_without_a_commit_uses_the_build() {
    let b = sandbox();
    let (code, out, err) = run(&b, &["pin", "app"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(pkg_text(&b).contains(&format!("min_rev = \"{}\"", short(&b.commits[2]))));
}

#[test]
fn unpin_removes_min_rev_and_pin_on_commit() {
    let b = sandbox();
    let (code, out, err) = run(&b, &["unpin", "app"]);
    assert_eq!(code, 0, "{out}{err}");
    let t = pkg_text(&b);
    assert!(
        !t.contains("min_rev") && !t.contains("pin_on_commit"),
        "{t}"
    );
    assert!(t.contains("shell = \"sh\""), "{t}");
}

fn index_text(b: &Sb) -> String {
    b.repo.git(&["show", ":packages/app/package.toml"])
}

#[test]
fn staged_pin_leaves_unrelated_unstaged_edits_out_of_the_index() {
    let b = sandbox();
    let new = pkg_text(&b).replace("description = \"old\"", "description = \"new\"");
    std::fs::write(pkg_path(&b), new).unwrap();
    let (code, out, err) = run(&b, &["pin", "--from-build", "--staged"]);
    assert_eq!(code, 0, "{out}{err}");
    let tip = short(&b.commits[2]);
    let idx = index_text(&b);
    assert!(idx.contains(&format!("min_rev = \"{tip}\"")), "{idx}");
    assert!(idx.contains("description = \"old\""), "{idx}");
    let wt = pkg_text(&b);
    assert!(wt.contains(&format!("min_rev = \"{tip}\"")), "{wt}");
    assert!(wt.contains("description = \"new\""), "{wt}");
    // The index differs from HEAD in the min_rev line only.
    let diff = b.repo.git(&["diff", "--cached", "--numstat"]);
    assert!(diff.starts_with("1\t1\t"), "{diff}");
}

#[test]
fn a_staged_hand_edit_wins() {
    let b = sandbox();
    let hand = short(&b.commits[1]).to_string();
    set_min_rev(&b, &hand);
    b.repo.git(&["add", "packages/app/package.toml"]);
    let before = pkg_text(&b);
    let (code, out, err) = run(&b, &["pin", "--from-build", "--staged"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("a hand edit"), "{out}");
    assert_eq!(pkg_text(&b), before);
    assert!(index_text(&b).contains(&format!("min_rev = \"{hand}\"")));
}

#[test]
fn staged_does_not_run_during_a_merge() {
    let b = sandbox();
    std::fs::write(
        b.repo.dir.join(".git/MERGE_HEAD"),
        format!("{}\n", b.commits[0]),
    )
    .unwrap();
    let before = pkg_text(&b);
    let (code, out, err) = run(&b, &["pin", "--from-build", "--staged"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("middle of a merge"), "{out}");
    assert_eq!(pkg_text(&b), before);
    assert_eq!(index_text(&b), before.trim_end());
}

#[test]
fn staged_needs_from_build_and_from_build_takes_no_version() {
    let b = sandbox();
    let (code, out, err) = run(&b, &["pin", "app", "--staged"]);
    assert_eq!(code, 64, "{out}{err}");
    assert!(format!("{out}{err}").contains("--from-build"), "{out}{err}");
    let (code, out, err) = run(&b, &["pin", "--from-build", "app", "1.2.3"]);
    assert_eq!(code, 64, "{out}{err}");
    assert_eq!(run(&b, &["pin"]).0, 64);
    assert_eq!(run(&b, &["pin", "--from-build", "--commit"]).0, 64);
    assert_eq!(run(&b, &["pin", "--from-build", "--staged"]).0, 0);
}

#[test]
fn pin_edits_and_names_the_package_file_inside_a_category() {
    let b = sandbox();
    std::fs::create_dir_all(b.repo.dir.join("packages/cli")).unwrap();
    std::fs::rename(
        b.repo.dir.join("packages/app"),
        b.repo.dir.join("packages/cli/app"),
    )
    .unwrap();
    b.repo.commit("move app into a category");
    let new = short(&b.commits[1]).to_string();
    let (code, out, err) = run(&b, &["pin", "app", &new, "--json"]);
    assert_eq!(code, 0, "{out}{err}");
    let text = std::fs::read_to_string(b.repo.dir.join("packages/cli/app/package.toml")).unwrap();
    assert!(
        text.contains(&format!("min_rev = \"{new}\"  # the floor")),
        "{text}"
    );
    assert!(!b.repo.dir.join("packages/app").exists());
    assert!(out.contains("packages/cli/app/package.toml"), "{out}");
}

/// Moves `packages/app` into the category `tools` with `git mv` (staged, not committed).
fn move_to_category(b: &Sb) -> PathBuf {
    std::fs::create_dir_all(b.repo.dir.join("packages/tools")).unwrap();
    b.repo.git(&["mv", "packages/app", "packages/tools/app"]);
    b.repo.dir.join("packages/tools/app/package.toml")
}

#[test]
fn a_package_moved_to_a_category_is_not_a_hand_edit() {
    let b = sandbox();
    let moved = move_to_category(&b);
    let (code, out, err) = run(&b, &["pin", "--from-build", "--staged"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(!out.contains("a hand edit"), "{out}");
    let tip = short(&b.commits[2]);
    let idx = b.repo.git(&["show", ":packages/tools/app/package.toml"]);
    assert!(idx.contains(&format!("min_rev = \"{tip}\"")), "{idx}");
    let wt = std::fs::read_to_string(&moved).unwrap();
    assert!(wt.contains(&format!("min_rev = \"{tip}\"")), "{wt}");
}

#[test]
fn a_moved_package_with_an_edited_min_rev_is_still_a_hand_edit() {
    let b = sandbox();
    let moved = move_to_category(&b);
    let hand = short(&b.commits[1]).to_string();
    let text = std::fs::read_to_string(&moved).unwrap();
    let edited: Vec<String> = text
        .lines()
        .map(|l| {
            if l.starts_with("min_rev") {
                format!("min_rev = \"{hand}\"")
            } else {
                l.to_string()
            }
        })
        .collect();
    std::fs::write(&moved, edited.join("\n") + "\n").unwrap();
    b.repo.git(&["add", "packages/tools/app/package.toml"]);
    let (code, out, err) = run(&b, &["pin", "--from-build", "--staged"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("a hand edit"), "{out}");
    let idx = b.repo.git(&["show", ":packages/tools/app/package.toml"]);
    assert!(idx.contains(&format!("min_rev = \"{hand}\"")), "{idx}");
}
