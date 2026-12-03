//! Task 6.12: `dots try`, `use`, `roots` and `diff` through the real binary, one test per
//! `worktrees` scenario, and trialling a package from a source (add-sharing 2.4). Every test works in a tempdir `--home`
//! with a fake brew where a provider is needed; git ignores the real global and system config.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

struct Sb {
    tmp: tempfile::TempDir,
    root: PathBuf,
    home: PathBuf,
    machine: PathBuf,
}

impl Sb {
    fn state(&self) -> PathBuf {
        self.home.join(".local/state/dots")
    }
    fn wt(&self, name: &str) -> PathBuf {
        PathBuf::from(format!("{}.worktrees", self.root.display())).join(name)
    }
    fn active(&self) -> PathBuf {
        std::fs::canonicalize(self.state().join("active")).unwrap()
    }
    fn state_json(&self) -> Value {
        serde_json::from_str(&std::fs::read_to_string(self.state().join("state.json")).unwrap())
            .unwrap()
    }
}

const GIT_ENV: &[(&str, &str)] = &[
    ("GIT_CONFIG_GLOBAL", "/dev/null"),
    ("GIT_CONFIG_NOSYSTEM", "1"),
    ("GIT_AUTHOR_NAME", "Tester"),
    ("GIT_AUTHOR_EMAIL", "t@example.com"),
    ("GIT_COMMITTER_NAME", "Tester"),
    ("GIT_COMMITTER_EMAIL", "t@example.com"),
];

fn write(p: &Path, text: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

fn git(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .envs(GIT_ENV.iter().copied())
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

fn file_pkg(root: &Path, name: &str, dst: &str, content: &str) {
    write(
        &root.join(format!("packages/{name}/package.toml")),
        &format!(
            "schema = 1\nname = \"{name}\"\n\n[[files]]\nsrc = \"files/conf\"\ndst = \"{{home}}/{dst}\"\n"
        ),
    );
    write(&root.join(format!("packages/{name}/files/conf")), content);
}

fn bundle(root: &Path, names: &[&str]) {
    let list: Vec<String> = names.iter().map(|n| format!("\"{n}\"")).collect();
    write(
        &root.join("bundles/all.toml"),
        &format!("schema = 1\npackages = [{}]\n", list.join(", ")),
    );
}

/// A git repo with package `ghostty` (one linked file), applied once from main.
fn sandbox() -> Sb {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("repo");
    write(&root.join("dots.toml"), "schema = 1\nname = \"t\"\n");
    file_pkg(&root, "ghostty", ".ghostty", "main config\n");
    bundle(&root, &["ghostty"]);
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
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "ghostty"]);
    let b = Sb {
        tmp,
        root,
        home,
        machine,
    };
    let o = run(&b, &["apply", "--files-only", "--yes"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    b
}

struct Out {
    stdout: String,
    stderr: String,
    code: i32,
}

fn run(b: &Sb, args: &[&str]) -> Out {
    run_env(b, &[], args)
}

fn run_env(b: &Sb, env: &[(&str, &str)], args: &[&str]) -> Out {
    let o = Command::new(env!("CARGO_BIN_EXE_dots"))
        .env_clear()
        .envs(dots_testkit::system_env())
        .env("PATH", dots_testkit::system_path())
        .env("SHELL", "/bin/zsh")
        // brew only with a fake prefix: never the real one on the machine running the tests.
        .env(
            "DOTS_PROVIDERS",
            if env.iter().any(|(k, _)| *k == "HOMEBREW_PREFIX") {
                "script,brew"
            } else {
                "script"
            },
        )
        .env("HOME", &b.home)
        .envs(GIT_ENV.iter().copied())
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
    Out {
        stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
        code: o.status.code().unwrap_or(-1),
    }
}

fn json(o: &Out) -> Value {
    serde_json::from_str(&o.stdout).unwrap_or_else(|e| panic!("{e}: {} {}", o.stdout, o.stderr))
}

fn validate(command: &str, doc: &Value) {
    let schema: Value = serde_json::from_str(
        &std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../../schemas/dots-{command}.schema.json")),
        )
        .unwrap(),
    )
    .unwrap();
    jsonschema::validator_for(&schema)
        .unwrap()
        .validate(doc)
        .unwrap_or_else(|e| panic!("{e}\n{doc}"));
}

fn link(p: &Path) -> PathBuf {
    std::fs::read_link(p).unwrap()
}

fn journal(b: &Sb) -> Vec<Value> {
    std::fs::read_to_string(b.state().join("journal.jsonl"))
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

// ---- Requirement: Try ---------------------------------------------------------------------

#[test]
fn start_a_trial() {
    let b = sandbox();
    let o = run(&b, &["try", "zellij"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    // The branch exists, the worktree is where the spec says, and it is the active root.
    let branches = git(&b.root, &["branch", "--list", "try/zellij"]);
    assert!(branches.contains("try/zellij"), "{branches}");
    assert!(b.wt("zellij").join("dots.toml").is_file());
    assert_eq!(b.active(), std::fs::canonicalize(b.wt("zellij")).unwrap());
    // The output says how to return.
    let text = format!("{}{}", o.stdout, o.stderr);
    assert!(text.contains("dots use main"), "{text}");
    // `roots` marks it active.
    let r = run(&b, &["roots", "--json"]);
    let doc = json(&r);
    validate("roots", &doc);
    assert_eq!(doc["data"]["active"], "try-zellij");
    // The journal records it, with the new root.
    let j = journal(&b);
    let t = j.iter().find(|l| l["op"] == "try").unwrap();
    assert_eq!(t["from"], "main");
    assert_eq!(t["to"], "try-zellij");
    assert_eq!(t["root"], "try-zellij");
}

#[test]
fn try_json_validates_and_names_the_trial() {
    let b = sandbox();
    let o = run(&b, &["try", "zellij", "--json"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let doc = json(&o);
    validate("try", &doc);
    assert_eq!(doc["data"]["trial"]["branch"], "try/zellij");
    assert_eq!(doc["data"]["trial"]["created"], true);
    assert_eq!(doc["data"]["to"]["name"], "try-zellij");
    assert_eq!(doc["data"]["from"]["name"], "main");
}

#[test]
fn try_from_a_ref_branches_there() {
    let b = sandbox();
    let first = git(&b.root, &["rev-parse", "HEAD"]);
    write(&b.root.join("note"), "later\n");
    git(&b.root, &["add", "-A"]);
    git(&b.root, &["commit", "-q", "-m", "later"]);
    let o = run(&b, &["try", "old", "--from", &first]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    assert!(!b.wt("old").join("note").exists());
    assert_eq!(git(&b.wt("old"), &["rev-parse", "HEAD"]), first);
}

#[test]
fn trying_an_existing_directory_or_a_bad_name_fails() {
    let b = sandbox();
    assert_eq!(run(&b, &["try", "bad/name"]).code, 64);
    std::fs::create_dir_all(b.wt("zellij")).unwrap();
    let o = run(&b, &["try", "zellij", "--json"]);
    assert_eq!(o.code, 1);
    assert_eq!(json(&o)["errors"][0]["code"], "worktree-exists");
}

// ---- Requirement: Active root indirection -------------------------------------------------

#[test]
fn atomic_switch_leaves_unchanged_links_alone() {
    let b = sandbox();
    let dst = b.home.join(".ghostty");
    let before = link(&dst);
    // Through `active`, not into a checkout.
    assert_eq!(before, b.state().join("active/packages/ghostty/files/conf"));
    assert_eq!(run(&b, &["try", "zellij"]).code, 0);
    assert_eq!(link(&dst), before, "the link itself is untouched");
    // It now resolves into the trial: edit the file there and read it through the link.
    write(
        &b.wt("zellij").join("packages/ghostty/files/conf"),
        "trial config\n",
    );
    assert_eq!(std::fs::read_to_string(&dst).unwrap(), "trial config\n");
    assert_eq!(run(&b, &["use", "main"]).code, 0);
    assert_eq!(link(&dst), before);
    assert_eq!(std::fs::read_to_string(&dst).unwrap(), "main config\n");
}

// ---- Requirement: Use reconciles the difference -------------------------------------------

#[test]
fn switch_back_removes_links_that_only_the_trial_had() {
    let b = sandbox();
    assert_eq!(run(&b, &["try", "zellij"]).code, 0);
    let wt = b.wt("zellij");
    file_pkg(&wt, "zellij", ".zellij.kdl", "layout\n");
    bundle(&wt, &["ghostty", "zellij"]);
    // The trial's own link appears when the trial is (re)entered ...
    assert_eq!(run(&b, &["use", "main"]).code, 0);
    let o = run(&b, &["use", "try-zellij", "--json"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let doc = json(&o);
    validate("use", &doc);
    let kdl = b.home.join(".zellij.kdl");
    assert!(kdl.exists(), "{}", o.stdout);
    let created: Vec<&str> = doc["data"]["files"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["action"] == "create")
        .map(|f| f["dst"].as_str().unwrap())
        .collect();
    assert_eq!(created.len(), 1, "{doc}");
    assert!(created[0].ends_with(".zellij.kdl"));
    // ... and `use -` goes back, removing it.
    let o = run(&b, &["use", "-", "--json"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let doc = json(&o);
    assert_eq!(doc["data"]["to"]["name"], "main");
    assert_eq!(b.active(), std::fs::canonicalize(&b.root).unwrap());
    assert!(
        std::fs::symlink_metadata(&kdl).is_err(),
        "the trial-only link is gone"
    );
    assert!(b.home.join(".ghostty").exists());
    // The journal has every switch.
    let uses = journal(&b).iter().filter(|l| l["op"] == "use").count();
    assert_eq!(uses, 3);
}

#[test]
fn renders_are_kept_per_root() {
    let b = sandbox();
    let render = |root: &Path, text: &str| {
        write(
            &root.join("packages/app/package.toml"),
            "schema = 1\nname = \"app\"\n\n[[files]]\nmode = \"render\"\ndst = \"{home}/.app.toml\"\nlayers = [\"layers/a.toml\"]\n",
        );
        write(&root.join("packages/app/layers/a.toml"), text);
        bundle(root, &["ghostty", "app"]);
    };
    assert_eq!(run(&b, &["try", "r"]).code, 0);
    render(&b.wt("r"), "x = \"trial\"\n");
    render(&b.root, "x = \"main\"\n");
    assert_eq!(run(&b, &["use", "main"]).code, 0);
    let dst = b.home.join(".app.toml");
    let main_gen = link(&dst);
    assert!(
        main_gen.to_string_lossy().contains("/gen/main/"),
        "{main_gen:?}"
    );
    assert!(std::fs::read_to_string(&dst).unwrap().contains("main"));
    assert_eq!(run(&b, &["use", "r"]).code, 0);
    let trial_gen = link(&dst);
    assert!(
        trial_gen.to_string_lossy().contains("/gen/wt-"),
        "{trial_gen:?}"
    );
    assert!(std::fs::read_to_string(&dst).unwrap().contains("trial"));
    // Both renders are on disk at once, so going back needs no re-render.
    assert!(main_gen.is_file() && trial_gen.is_file());
    assert_eq!(run(&b, &["use", "-"]).code, 0);
    assert_eq!(link(&dst), main_gen);
    assert!(std::fs::read_to_string(&dst).unwrap().contains("main"));
}

#[test]
fn use_without_a_previous_root_or_an_unknown_name_fails() {
    let b = sandbox();
    let o = run(&b, &["use", "-", "--json"]);
    assert_eq!(o.code, 1);
    assert_eq!(json(&o)["errors"][0]["code"], "no-previous-root");
    let o = run(&b, &["use", "nope", "--json"]);
    assert_eq!(o.code, 1);
    let doc = json(&o);
    assert_eq!(doc["errors"][0]["code"], "unknown-root");
    // The pointer did not move.
    assert_eq!(b.active(), std::fs::canonicalize(&b.root).unwrap());
}

#[test]
fn use_accepts_a_path_a_branch_and_the_try_alias() {
    let b = sandbox();
    git(
        &b.root,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "feature/x",
            b.tmp.path().join("other").to_str().unwrap(),
        ],
    );
    for spec in [
        b.tmp.path().join("other").display().to_string(),
        "feature/x".to_string(),
        "feature-x".to_string(),
    ] {
        let o = run(&b, &["use", &spec, "--json"]);
        assert_eq!(o.code, 0, "{spec}: {}{}", o.stdout, o.stderr);
        assert_eq!(
            b.active(),
            std::fs::canonicalize(b.tmp.path().join("other")).unwrap()
        );
        assert_eq!(run(&b, &["use", "main"]).code, 0);
    }
    // `try x` and `use x` find the trial `try/x`.
    assert_eq!(run(&b, &["try", "x"]).code, 0);
    assert_eq!(run(&b, &["use", "main"]).code, 0);
    assert_eq!(run(&b, &["use", "x"]).code, 0);
    assert_eq!(b.active(), std::fs::canonicalize(b.wt("x")).unwrap());
}

#[test]
fn a_root_that_is_already_active_is_a_no_op() {
    let b = sandbox();
    let o = run(&b, &["use", "main", "--json"]);
    assert_eq!(o.code, 0);
    assert_eq!(json(&o)["data"]["changed"], false);
}

#[test]
fn a_broken_target_root_is_refused_before_anything_moves() {
    let b = sandbox();
    assert_eq!(run(&b, &["try", "zellij"]).code, 0);
    assert_eq!(run(&b, &["use", "main"]).code, 0);
    // The trial's package is invalid now.
    write(
        &b.wt("zellij").join("packages/ghostty/package.toml"),
        "schema = 1\nname = \"wrong\"\n",
    );
    let o = run(&b, &["use", "try-zellij", "--json"]);
    assert_eq!(o.code, 1, "{}{}", o.stdout, o.stderr);
    assert_eq!(b.active(), std::fs::canonicalize(&b.root).unwrap());
}

// ---- Requirement: Roots and diff ----------------------------------------------------------

#[test]
fn roots_lists_path_branch_last_used_and_the_active_marker() {
    let b = sandbox();
    assert_eq!(run(&b, &["try", "zellij"]).code, 0);
    let o = run(&b, &["roots", "--json"]);
    let doc = json(&o);
    validate("roots", &doc);
    let rows = doc["data"]["roots"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    let main = rows.iter().find(|r| r["name"] == "main").unwrap();
    let trial = rows.iter().find(|r| r["name"] == "try-zellij").unwrap();
    assert_eq!(main["active"], false);
    assert_eq!(trial["active"], true);
    assert_eq!(trial["branch"], "try/zellij");
    assert!(trial["last_used"].is_string());
    assert!(trial["path"].as_str().unwrap().ends_with("zellij"));
    let human = run(&b, &["roots"]);
    let text = format!("{}{}", human.stdout, human.stderr);
    assert!(text.contains("try-zellij (active)"), "{text}");
    assert!(text.contains("try/zellij"), "{text}");
}

#[test]
fn roots_also_lists_worktrees_git_knows_but_dots_has_not_used() {
    let b = sandbox();
    git(
        &b.root,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "side",
            b.tmp.path().join("side").to_str().unwrap(),
        ],
    );
    let doc = json(&run(&b, &["roots", "--json"]));
    let names: Vec<&str> = doc["data"]["roots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["main", "side"]);
    assert_eq!(doc["data"]["active"], "main");
}

#[test]
fn compare_roots_lists_added_packages_and_changed_files_and_changes_nothing() {
    let b = sandbox();
    assert_eq!(run(&b, &["try", "zellij"]).code, 0);
    let wt = b.wt("zellij");
    file_pkg(&wt, "zellij", ".zellij.kdl", "layout\n");
    write(&wt.join("packages/ghostty/files/conf"), "trial config\n");
    write(
        &wt.join("packages/ghostty/package.toml"),
        "schema = 1\nname = \"ghostty\"\ndescription = \"terminal\"\n\n[settings.font_size]\ntype = \"int\"\ndefault = 12\n\n[[files]]\nsrc = \"files/conf\"\ndst = \"{home}/.ghostty\"\n",
    );
    bundle(&wt, &["ghostty", "zellij"]);
    assert_eq!(run(&b, &["use", "main"]).code, 0);
    let machine_before = std::fs::read_link(b.state().join("active")).unwrap();
    let state_before = std::fs::read_to_string(b.state().join("files.json")).unwrap();

    let o = run(&b, &["diff", "main..try-zellij", "--json"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let doc = json(&o);
    validate("diff", &doc);
    let pk = doc["data"]["packages"].as_array().unwrap();
    assert!(
        pk.iter()
            .any(|p| p["name"] == "zellij" && p["change"] == "added"),
        "{doc}"
    );
    assert!(
        pk.iter()
            .any(|p| p["name"] == "ghostty" && p["change"] == "changed"),
        "{doc}"
    );
    let files = doc["data"]["files"].as_array().unwrap();
    assert!(
        files.iter().any(|f| f["package"] == "ghostty"
            && f["path"] == "files/conf"
            && f["change"] == "changed"),
        "{doc}"
    );
    assert!(
        files
            .iter()
            .any(|f| f["package"] == "zellij" && f["change"] == "added"),
        "{doc}"
    );
    let settings = doc["data"]["settings"].as_array().unwrap();
    assert!(
        settings
            .iter()
            .any(|s| s["key"] == "ghostty.font_size" && s["change"] == "added"),
        "{doc}"
    );

    // The human view.
    let h = run(&b, &["diff", "main..try-zellij"]);
    let text = format!("{}{}", h.stdout, h.stderr);
    assert!(text.contains("zellij"), "{text}");

    // Nothing on the machine moved.
    assert_eq!(
        std::fs::read_link(b.state().join("active")).unwrap(),
        machine_before
    );
    assert_eq!(
        std::fs::read_to_string(b.state().join("files.json")).unwrap(),
        state_before
    );
    assert!(!b.home.join(".zellij.kdl").exists());
}

#[test]
fn identical_roots_have_an_empty_diff_and_bad_ranges_are_usage_errors() {
    let b = sandbox();
    assert_eq!(run(&b, &["try", "zellij"]).code, 0);
    let doc = json(&run(&b, &["diff", "main..try-zellij", "--json"]));
    assert_eq!(doc["data"]["changed"], false);
    let o = run(&b, &["diff", "main", "--json"]);
    assert_eq!(o.code, 64);
    assert_eq!(json(&o)["errors"][0]["code"], "bad-root-range");
}

// ---- Requirement: Deleted worktree --------------------------------------------------------

#[test]
fn a_removed_worktree_shows_dangling_links_and_the_way_back() {
    let b = sandbox();
    assert_eq!(run(&b, &["try", "zellij"]).code, 0);
    std::fs::remove_dir_all(b.wt("zellij")).unwrap();
    let o = run(&b, &["status", "--json"]);
    let doc = json(&o);
    let warn = doc["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["code"] == "active-root-missing")
        .unwrap_or_else(|| panic!("{}", o.stdout));
    assert_eq!(warn["hint"], "dots use main");
    let dangling = doc["data"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|i| i["state"] == "dangling");
    assert!(dangling, "{}", o.stdout);
    // The human view has the arrow hint.
    let h = run(&b, &["status"]);
    let text = format!("{}{}", h.stdout, h.stderr);
    assert!(text.contains("dots use main"), "{text}");
    // `apply` refuses rather than writing links that dangle.
    let a = run(&b, &["apply", "--files-only", "--yes", "--json"]);
    assert_eq!(a.code, 1);
    assert_eq!(json(&a)["errors"][0]["code"], "active-root-missing");
    // Following the hint repairs everything.
    let u = run(&b, &["use", "main"]);
    assert_eq!(u.code, 0, "{}{}", u.stdout, u.stderr);
    assert_eq!(
        std::fs::read_to_string(b.home.join(".ghostty")).unwrap(),
        "main config\n"
    );
    let s = json(&run(&b, &["status", "--json"]));
    assert!(
        s["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .all(|w| w["code"] != "active-root-missing")
    );
}

// ---- Requirement: Packages installed by a trial -------------------------------------------

/// brew with `jq` and `zellij` installed; it logs every command in `$HOME/brew.log`.
const FAKE_BREW: &str = r#"#!/bin/sh
echo "$@" >> "$HOME/brew.log"
case "$1" in
  info)
cat <<'EOF'
{"formulae":[
 {"name":"jq","tap":"homebrew/core","installed":[{"version":"1.7.1","installed_on_request":true}],"linked_keg":"1.7.1","pinned":false},
 {"name":"zellij","tap":"homebrew/core","installed":[{"version":"0.41.1","installed_on_request":true}],"linked_keg":"0.41.1","pinned":false}
],"casks":[]}
EOF
  ;;
esac
exit 0
"#;

/// A sandbox where the trial `try-zellij` installed zellij with brew (as a run in it would
/// have), and main does not declare it. Returns the sandbox and the `HOMEBREW_PREFIX`.
fn brew_trial() -> (Sb, String) {
    let b = sandbox();
    let brew = b.tmp.path().join("brew/bin/brew");
    write(&brew, FAKE_BREW);
    std::fs::set_permissions(&brew, std::fs::Permissions::from_mode(0o755)).unwrap();
    let prefix = b.tmp.path().join("brew").display().to_string();
    assert_eq!(
        run_env(&b, &[("HOMEBREW_PREFIX", &prefix)], &["try", "zellij"]).code,
        0
    );
    let wt = b.wt("zellij");
    write(
        &wt.join("packages/zellij/package.toml"),
        "schema = 1\nname = \"zellij\"\n\n[providers.brew]\n",
    );
    bundle(&wt, &["ghostty", "zellij"]);
    // The run that installed it, from the trial.
    let mut st = b.state_json();
    st["packages"] = serde_json::json!({
        "zellij": { "provider": "brew", "name": "zellij", "version": "0.41.1",
                    "run": "r-1", "ts": "2026-11-20T00:00:00Z", "root": "try-zellij" }
    });
    write(&b.state().join("state.json"), &st.to_string());
    (b, prefix)
}

#[test]
fn keep_a_trial_package_makes_it_an_orphan() {
    let (b, prefix) = brew_trial();
    let env = [("HOMEBREW_PREFIX", prefix.as_str())];
    let o = run_env(&b, &env, &["use", "main", "--packages", "keep", "--json"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let doc = json(&o);
    validate("use", &doc);
    assert_eq!(doc["data"]["packages"][0]["name"], "zellij");
    assert_eq!(doc["data"]["packages"][0]["result"], "kept");
    let s = json(&run_env(&b, &env, &["status", "--json"]));
    let item = s["data"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["name"] == "zellij")
        .unwrap_or_else(|| panic!("{s}"));
    assert_eq!(item["state"], "orphan");
    assert_eq!(item["detail"], "installed by worktree try-zellij");
    // Nothing was uninstalled.
    let log = std::fs::read_to_string(b.home.join("brew.log")).unwrap_or_default();
    assert!(!log.contains("uninstall"), "{log}");
    // The human status says it the way the spec words it.
    let h = run_env(&b, &env, &["status"]);
    let text = format!("{}{}", h.stdout, h.stderr);
    assert!(text.contains("installed by worktree try-zellij"), "{text}");
}

#[test]
fn without_a_choice_and_without_a_terminal_a_trial_package_is_kept() {
    let (b, prefix) = brew_trial();
    let env = [("HOMEBREW_PREFIX", prefix.as_str())];
    let o = run_env(&b, &env, &["use", "main", "--json"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    assert_eq!(json(&o)["data"]["packages"][0]["choice"], "keep");
}

/// As `brew_trial`, with zellij from the script provider (its install and uninstall are
/// shell commands in `$HOME`, so nothing outside the sandbox is touched).
fn script_trial() -> Sb {
    let b = sandbox();
    assert_eq!(run(&b, &["try", "zellij"]).code, 0);
    let wt = b.wt("zellij");
    write(
        &wt.join("packages/zellij/package.toml"),
        "schema = 1\nname = \"zellij\"\n\n[providers.script]\ncheck = \"test -f $HOME/zellij.installed\"\nversion = \"echo 0.41.1\"\ninstall = \"touch $HOME/zellij.installed\"\nuninstall = \"rm $HOME/zellij.installed\"\n",
    );
    bundle(&wt, &["ghostty", "zellij"]);
    write(&b.home.join("zellij.installed"), "");
    let mut st = b.state_json();
    st["packages"] = serde_json::json!({
        "zellij": { "provider": "script", "name": "zellij", "version": "0.41.1",
                    "run": "r-1", "ts": "2026-11-20T00:00:00Z", "root": "try-zellij" }
    });
    write(&b.state().join("state.json"), &st.to_string());
    b
}

#[test]
fn remove_uninstalls_the_trial_package_and_forgets_it() {
    let b = script_trial();
    let o = run(&b, &["use", "main", "--packages", "remove", "--json"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let doc = json(&o);
    assert_eq!(doc["data"]["packages"][0]["result"], "removed", "{doc}");
    assert!(!b.home.join("zellij.installed").exists(), "uninstalled");
    assert!(b.state_json()["packages"].get("zellij").is_none());
    // The journal has the removal, under the trial's name.
    let j = journal(&b);
    assert!(
        j.iter()
            .any(|l| l["op"] == "remove" && l["pkg"] == "zellij")
    );
}

#[test]
fn adopt_copies_the_definition_into_the_target_root() {
    let (b, prefix) = brew_trial();
    let env = [("HOMEBREW_PREFIX", prefix.as_str())];
    let o = run_env(&b, &env, &["use", "main", "--packages", "adopt", "--json"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    assert_eq!(json(&o)["data"]["packages"][0]["result"], "adopted");
    assert!(b.root.join("packages/zellij/package.toml").is_file());
    // It now belongs to main.
    assert_eq!(b.state_json()["packages"]["zellij"]["root"], "main");
}

#[test]
fn a_bad_packages_choice_is_a_usage_error() {
    let b = sandbox();
    let o = run(&b, &["use", "main", "--packages", "burn"]);
    assert_eq!(o.code, 64);
}

// ---- Trialling a package from a source (add-sharing 2.4) -----------------------------------

/// A fixture remote with package `lazygit` (one linked file) next to the usual `fd` and `ripgrep`.
fn remote(b: &Sb) -> dots_testkit::GitRepo {
    let r = dots_testkit::GitRepo::init(&b.tmp.path().join("friend"));
    r.write_dots_repo();
    r.write(
        "packages/lazygit/package.toml",
        "schema = 1\nname = \"lazygit\"\ndescription = \"Git UI\"\n\n[[files]]\nsrc = \"conf\"\ndst = \"{home}/.lazygit\"\n",
    );
    r.write("packages/lazygit/conf", "theme = dark\n");
    r.commit("lazygit");
    r
}

#[test]
fn try_a_package_from_a_source_follows_it_in_the_trial_only() {
    let b = sandbox();
    let r = remote(&b);
    let main_toml = std::fs::read_to_string(b.root.join("dots.toml")).unwrap();
    let src = r.dir.display().to_string();
    let o = run(&b, &["try", "lazygit", "--from", &src, "--yes", "--json"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let doc = json(&o);
    validate("try", &doc);
    let trial = &doc["data"]["trial"];
    assert_eq!(trial["branch"], "try/lazygit");
    assert_eq!(trial["created"], true);
    assert_eq!(trial["source"]["rev"], r.head().as_str(), "{trial:#}");

    // The trial follows it; the main repo does not.
    let wt = b.wt("lazygit");
    let toml = std::fs::read_to_string(wt.join("dots.toml")).unwrap();
    assert!(toml.contains("[[upstream]]"), "{toml}");
    assert!(toml.contains("pkg:lazygit"), "{toml}");
    assert!(
        std::fs::read_to_string(wt.join("dots.lock"))
            .unwrap()
            .contains(&r.head())
    );
    assert_eq!(
        std::fs::read_to_string(b.root.join("dots.toml")).unwrap(),
        main_toml
    );
    assert!(!b.root.join("dots.lock").exists());
    assert_eq!(git(&b.root, &["status", "--porcelain"]), "");

    // It is committed on the trial's branch, and the trial is the active root.
    let log = git(&wt, &["log", "--format=%s", "-3"]);
    assert!(log.contains("lazygit"), "{log}");
    assert_eq!(b.active(), std::fs::canonicalize(&wt).unwrap());

    // Its file is placed, and switching back takes it away again.
    assert!(
        b.home.join(".lazygit").exists(),
        "the followed file is linked"
    );
    let o = run(&b, &["use", "main", "--packages", "keep"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    assert!(!b.home.join(".lazygit").exists());
}

#[test]
fn try_from_a_source_says_what_it_did_and_the_way_back() {
    let b = sandbox();
    let r = remote(&b);
    let src = r.dir.display().to_string();
    let o = run(&b, &["try", "lazygit", "--from", &src, "--yes"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let text = format!("{}{}", o.stdout, o.stderr);
    assert!(text.contains("dots use main"), "{text}");
    assert!(text.contains("Followed in this trial only"), "{text}");
}

#[test]
fn a_trial_from_a_source_needs_the_review_confirmed_and_leaves_nothing_behind() {
    let b = sandbox();
    let r = remote(&b);
    // No terminal and no --yes: add's confirmation cannot be asked.
    let src = r.dir.display().to_string();
    let o = run(&b, &["try", "lazygit", "--from", &src, "--json"]);
    assert_ne!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let doc = json(&o);
    assert_eq!(doc["ok"], false);
    assert!(!b.wt("lazygit").exists(), "the worktree was removed again");
    let branches = git(&b.root, &["branch", "--list", "try/lazygit"]);
    assert!(branches.is_empty(), "{branches}");
    assert_eq!(b.active(), std::fs::canonicalize(&b.root).unwrap());
}

#[test]
fn a_package_the_source_does_not_have_fails_cleanly() {
    let b = sandbox();
    let r = remote(&b);
    let src = r.dir.display().to_string();
    let o = run(&b, &["try", "nope", "--from", &src, "--yes", "--json"]);
    assert_ne!(o.code, 0);
    let doc = json(&o);
    assert_eq!(doc["errors"][0]["code"], "add-item-not-found", "{doc:#}");
    assert!(!b.wt("nope").exists());
    assert!(git(&b.root, &["branch", "--list", "try/nope"]).is_empty());
}

#[test]
fn from_an_upstream_alias_of_the_main_repo_is_a_source() {
    let b = sandbox();
    let r = remote(&b);
    let src = r.dir.display().to_string();
    // The main repo already follows `fd` from it, under the alias `friend`.
    let o = run(
        &b,
        &["add", "pkg", &format!("{src}:fd"), "--yes", "--commit"],
    );
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let o = run(&b, &["try", "lazygit", "--from", "friend", "--yes"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let toml = std::fs::read_to_string(b.wt("lazygit").join("dots.toml")).unwrap();
    assert!(
        toml.contains("pkg:lazygit") && toml.contains("pkg:fd"),
        "{toml}"
    );
    // Main follows only fd.
    let main = std::fs::read_to_string(b.root.join("dots.toml")).unwrap();
    assert!(!main.contains("lazygit"), "{main}");
}

#[test]
fn a_ref_name_is_still_a_ref() {
    let b = sandbox();
    git(&b.root, &["branch", "friend/work"]);
    let o = run(&b, &["try", "x", "--from", "friend/work", "--json"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let doc = json(&o);
    assert!(doc["data"]["trial"]["source"].is_null(), "{doc:#}");
}
