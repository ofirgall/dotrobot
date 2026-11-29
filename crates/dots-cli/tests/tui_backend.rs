// Scenario map for `openspec/changes/add-tui/specs/` (backend, tasks 1.1 to 1.4):
//
// - manual-actions / Reopen a manual action
//     Undo a tick ........................ reopen_undoes_a_tick
//     Already pending .................... reopen_on_a_pending_action_changes_nothing
//     unknown id fails like the others ... reopen_of_an_unknown_id_fails_like_done
// - manual-actions / Action bodies in the list JSON
//     Body in the list ................... the_list_carries_every_body_the_show_command_returns
// - status-inventory / Needed by
//     Required and listed ................ needed_by_lists_requirers_with_constraint_and_bundles
// - status-inventory / Depends on
//     Requirement state .................. depends_on_has_constraint_and_state
// - status-inventory / Condition verdicts in plain language
//     Tag condition ...................... a_tag_condition_reads_in_plain_language
// - status-inventory / Bundle inventory
//     Conditional member ................. the_bundle_inventory_marks_a_conditional_member
// - status-inventory / Skipped on this machine
//     Linux-only package on macOS ........ skipped_lists_a_package_of_another_os
//                                          (and skipped_lists_a_bundle_the_machine_does_not_use)
//
// The phrasing of every condition form is unit-tested in `src/cond_words.rs`.
#![cfg_attr(not(unix), allow(dead_code, unused_imports))] // helpers of unix-only tests

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

struct Sb {
    tmp: tempfile::TempDir,
    home: PathBuf,
    root: PathBuf,
    machine: PathBuf,
}

fn write(p: &Path, text: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, dots_testkit::bash_on_windows(text)).unwrap();
}

/// A script package, installed while `$HOME/<name>.installed` exists, at `version`.
fn package(b: &Sb, name: &str, version: &str, extra: &str) {
    write(
        &b.root.join(format!("packages/{name}/package.toml")),
        &format!(
            "schema = 1\nname = \"{name}\"\n{extra}\n[providers.script]\ncheck = \"test -f $HOME/{name}.installed\"\nversion = \"echo {version}\"\ninstall = \"touch $HOME/{name}.installed\"\n"
        ),
    );
    write(&b.home.join(format!("{name}.installed")), "");
}

fn bundle(b: &Sb, name: &str, body: &str) {
    write(
        &b.root.join(format!("bundles/{name}.toml")),
        &format!("schema = 1\n{body}\n"),
    );
}

/// A repo with `dots.toml` tags `remote`, `work` and `gui`; the machine uses `bundles` and has
/// `tags`.
fn sandbox(bundles: &[&str], tags: &[&str]) -> Sb {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("repo");
    write(
        &root.join("dots.toml"),
        "schema = 1\nname = \"t\"\n[tags]\nremote = \"r\"\nwork = \"w\"\ngui = \"g\"\n",
    );
    let home = tmp.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let machine = tmp.path().join("machine.toml");
    let list = |v: &[&str]| {
        v.iter()
            .map(|s| format!("{s:?}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    write(
        &machine,
        &format!(
            "schema = 1\nroot = {:?}\nbundles = [{}]\ntags = [{}]\n",
            root.display().to_string(),
            list(bundles),
            list(tags)
        ),
    );
    Sb {
        tmp,
        home,
        root,
        machine,
    }
}

struct Out {
    code: i32,
    stdout: String,
    stderr: String,
}

fn run(b: &Sb, args: &[&str]) -> Out {
    let o = Command::new(env!("CARGO_BIN_EXE_dots"))
        .env_clear()
        .envs(dots_testkit::system_env())
        .env("PATH", dots_testkit::system_path())
        .env("DOTS_PROVIDERS", "script")
        .env("HOME", b.tmp.path().join("sentinel"))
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
        code: o.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
    }
}

/// The `--json` document of a command, checked against the command's schema.
fn json(b: &Sb, args: &[&str]) -> Value {
    let mut a = args.to_vec();
    a.push("--json");
    let o = run(b, &a);
    let doc: Value = serde_json::from_str(&o.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}\n{}", o.stdout, o.stderr));
    let command = args[0];
    let schema: Value = serde_json::from_str(
        &std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../../schemas/dots-{command}.schema.json")),
        )
        .unwrap(),
    )
    .unwrap();
    if let Err(e) = jsonschema::validator_for(&schema).unwrap().validate(&doc) {
        panic!("{args:?} violates its schema: {e}\n{doc}");
    }
    doc
}

fn state_file(b: &Sb) -> PathBuf {
    b.home.join(".local/state/dots/state.json")
}

/// Package `k` with one manual action `perm`, installed.
fn with_action() -> Sb {
    let b = sandbox(&["all"], &[]);
    package(&b, "k", "1.0.0", "");
    bundle(&b, "all", "packages = [\"k\"]");
    write(
        &b.root.join("packages/k/manual/perm.md"),
        "---\ntitle: Grant access\n---\n\nStep one: do the thing.\n",
    );
    b
}

fn status_of(b: &Sb) -> String {
    json(b, &["todo"])["data"]["actions"][0]["status"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn reopen_undoes_a_tick() {
    let b = with_action();
    assert_eq!(run(&b, &["todo", "done", "k/perm"]).code, 0);
    assert_eq!(status_of(&b), "done");
    let o = run(&b, &["todo", "reopen", "k/perm"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    assert!(o.stdout.contains("k/perm is pending again"), "{}", o.stdout);
    assert_eq!(status_of(&b), "pending");
    let list = run(&b, &["todo"]).stdout;
    assert!(list.contains("k/perm"), "{list}");
    // The time of the change is recorded.
    let doc = json(&b, &["todo", "show", "k/perm"]);
    assert!(doc["data"]["at"].as_str().is_some_and(|t| t.contains('T')));
}

#[test]
fn reopen_also_undoes_a_skip() {
    let b = with_action();
    assert_eq!(run(&b, &["todo", "skip", "k/perm"]).code, 0);
    assert_eq!(status_of(&b), "skipped");
    assert_eq!(run(&b, &["todo", "reopen", "k/perm"]).code, 0);
    assert_eq!(status_of(&b), "pending");
}

#[test]
fn reopen_on_a_pending_action_changes_nothing() {
    let b = with_action();
    // Never touched: the state file does not appear.
    let o = run(&b, &["todo", "reopen", "k/perm"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    assert!(o.stdout.contains("already pending"), "{}", o.stdout);
    assert!(!state_file(&b).exists());
    // Reopened once, then again: the second call leaves the file as it was.
    run(&b, &["todo", "done", "k/perm"]);
    run(&b, &["todo", "reopen", "k/perm"]);
    let before = std::fs::read(state_file(&b)).unwrap();
    assert_eq!(run(&b, &["todo", "reopen", "k/perm"]).code, 0);
    assert_eq!(std::fs::read(state_file(&b)).unwrap(), before);
}

#[test]
fn reopen_of_an_unknown_id_fails_like_done() {
    let b = with_action();
    let done = json(&b, &["todo", "done", "k/nope"]);
    let reopen = json(&b, &["todo", "reopen", "k/nope"]);
    assert_eq!(reopen["ok"], false);
    assert_eq!(reopen["errors"][0]["code"], done["errors"][0]["code"]);
    assert_eq!(
        run(&b, &["todo", "reopen", "k/nope"]).code,
        run(&b, &["todo", "done", "k/nope"]).code
    );
    // A malformed id is a usage error for both.
    assert_eq!(
        run(&b, &["todo", "reopen", "nope"]).code,
        run(&b, &["todo", "done", "nope"]).code
    );
}

#[test]
fn the_list_carries_every_body_the_show_command_returns() {
    let b = with_action();
    write(
        &b.root.join("packages/k/manual/second.md"),
        "---\ntitle: Second\n---\n\n1. First\n2. Second\n",
    );
    let list = json(&b, &["todo"]);
    let actions = list["data"]["actions"].as_array().unwrap();
    assert_eq!(actions.len(), 2);
    for a in actions {
        let id = a["id"].as_str().unwrap();
        let shown = json(&b, &["todo", "show", id]);
        assert_eq!(a["body"], shown["data"]["body"], "{id}");
        assert!(a["body"].as_str().is_some_and(|t| !t.starts_with("---")));
    }
    assert!(
        actions
            .iter()
            .any(|a| a["body"].as_str().unwrap().contains("Step one"))
    );
}

/// `kv` requires `rust >=1.80` (installed at 1.83) and bundle `dev` lists both.
fn rust_and_kv() -> Sb {
    let b = sandbox(&["dev"], &["work", "gui"]);
    package(&b, "rust", "1.83.0", "");
    package(
        &b,
        "kv",
        "1.0.0",
        "requires = [{ name = \"rust\", version = \">=1.80\" }]",
    );
    bundle(
        &b,
        "dev",
        "description = \"Dev tools\"\npackages = [\"kv\", \"rust\"]",
    );
    b
}

#[test]
fn needed_by_lists_requirers_with_constraint_and_bundles() {
    let b = rust_and_kv();
    let doc = json(&b, &["status", "rust"]);
    let needed = &doc["data"]["needed_by"];
    assert_eq!(
        needed["packages"],
        serde_json::json!([{ "name": "kv", "constraint": ">=1.80" }])
    );
    assert_eq!(needed["bundles"], serde_json::json!([{ "name": "dev" }]));
    let human = run(&b, &["status", "rust", "--color", "never"]).stdout;
    assert!(human.contains("Needed by"), "{human}");
    assert!(human.contains("kv") && human.contains(">=1.80"), "{human}");
    assert!(human.contains("dev"), "{human}");
}

#[test]
fn depends_on_has_constraint_and_state() {
    let b = rust_and_kv();
    let doc = json(&b, &["status", "kv"]);
    assert_eq!(
        doc["data"]["depends_on"],
        serde_json::json!([{ "name": "rust", "constraint": ">=1.80", "state": "ok" }])
    );
    let human = run(&b, &["status", "kv", "--color", "never"]).stdout;
    assert!(human.contains("Depends on"), "{human}");
    assert!(
        human.contains("rust") && human.contains(">=1.80"),
        "{human}"
    );
    // Nothing to list: the sections are left out.
    let rust = run(&b, &["status", "rust", "--color", "never"]).stdout;
    assert!(!rust.contains("Depends on"), "{rust}");
}

#[test]
fn a_tag_condition_reads_in_plain_language() {
    let b = sandbox(&["cli"], &["work", "gui"]);
    package(&b, "wiremix", "1.0.0", "");
    bundle(
        &b,
        "cli",
        "packages = [{ name = \"wiremix\", when = 'tag = \"remote\"' }]",
    );
    let doc = json(&b, &["status", "wiremix"]);
    let c = &doc["data"]["conditions"];
    assert_eq!(c.as_array().unwrap().len(), 1);
    assert_eq!(c[0]["expr"], "tag = \"remote\"");
    assert_eq!(c[0]["applies"], false);
    assert_eq!(
        c[0]["text"],
        "only on machines tagged remote (this machine: work, gui)"
    );
    assert_eq!(c[0]["from"], "bundle cli");
    let human = run(&b, &["status", "wiremix", "--color", "never"]).stdout;
    assert!(human.contains("Conditions"), "{human}");
    assert!(
        human.contains("only on machines tagged remote (this machine: work, gui)"),
        "{human}"
    );
}

#[test]
fn the_bundle_inventory_marks_a_conditional_member() {
    let b = sandbox(&["base"], &["work", "gui"]);
    package(&b, "wiremix", "1.0.0", "");
    package(&b, "jq", "1.0.0", "");
    bundle(&b, "base", "include = [\"cli\"]\npackages = []");
    bundle(
        &b,
        "cli",
        "description = \"Command line\"\npackages = [\"jq\", { name = \"wiremix\", when = 'tag = \"remote\"' }]",
    );
    // Not part of the summary or the plain `--all` items: only `--all` carries bundles.
    assert!(json(&b, &["status"])["data"].get("bundles").is_none());
    let doc = json(&b, &["status", "--all"]);
    let bundles = doc["data"]["bundles"].as_array().unwrap();
    let by = |n: &str| bundles.iter().find(|x| x["name"] == n).unwrap();
    let cli = by("cli");
    assert_eq!(cli["description"], "Command line");
    assert_eq!(cli["applies"], true);
    assert_eq!(cli["reason"], Value::Null);
    assert_eq!(cli["included_by"], serde_json::json!(["base"]));
    assert_eq!(cli["includes"], serde_json::json!([]));
    assert_eq!(by("base")["included_by"], serde_json::json!(["machine"]));
    assert_eq!(by("base")["includes"], serde_json::json!(["cli"]));
    let wiremix = &cli["packages"][1];
    assert_eq!(wiremix["name"], "wiremix");
    assert_eq!(wiremix["applies"], false);
    assert_eq!(
        wiremix["reason"],
        "only on machines tagged remote (this machine: work, gui)"
    );
    assert_eq!(wiremix["state"], "n/a");
    let jq = &cli["packages"][0];
    assert_eq!(jq["applies"], true);
    assert_eq!(jq["reason"], Value::Null);
    assert_eq!(jq["state"], "ok");
}

/// The OS this test machine is not, as (`os` value, the sentence).
fn other_os() -> (&'static str, &'static str) {
    if cfg!(target_os = "linux") {
        ("macos", "only on macOS")
    } else {
        ("linux", "only on Linux")
    }
}

#[test]
fn skipped_lists_a_package_of_another_os() {
    let (os, sentence) = other_os();
    let b = sandbox(&["all"], &[]);
    package(&b, "apt", "1.0.0", &format!("when = 'os = \"{os}\"'"));
    package(&b, "jq", "1.0.0", "");
    bundle(&b, "all", "packages = [\"apt\", \"jq\"]");
    let doc = json(&b, &["facts"]);
    let skipped = doc["data"]["skipped"].as_array().unwrap();
    assert_eq!(
        skipped,
        &[serde_json::json!({ "kind": "package", "name": "apt", "reason": sentence })]
    );
}

#[test]
fn skipped_lists_a_bundle_the_machine_does_not_use() {
    let b = sandbox(&["all"], &["work"]);
    package(&b, "jq", "1.0.0", "");
    package(&b, "wiremix", "1.0.0", "");
    bundle(
        &b,
        "all",
        "packages = [\"jq\", { name = \"wiremix\", when = 'tag = \"remote\"' }]",
    );
    bundle(&b, "gaming", "packages = [\"jq\"]");
    let doc = json(&b, &["facts"]);
    let skipped = doc["data"]["skipped"].as_array().unwrap();
    let find = |kind: &str, name: &str| {
        skipped
            .iter()
            .find(|s| s["kind"] == kind && s["name"] == name)
            .unwrap_or_else(|| panic!("{kind} {name} missing in {skipped:?}"))
    };
    assert!(
        find("bundle", "gaming")["reason"]
            .as_str()
            .is_some_and(|r| !r.is_empty())
    );
    assert_eq!(
        find("package", "wiremix")["reason"],
        "only on machines tagged remote (this machine: work)"
    );
    assert!(skipped.iter().all(|s| s["name"] != "jq"));
    assert!(skipped.iter().all(|s| s["name"] != "all"));
}
