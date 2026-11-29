//! Task 7.2 through the real binary: an extension package applied in a `--home` sandbox with a
//! fixture Chrome profile and a sandboxed system root. `status` shows `pending-restart` until
//! the profile lists the extension, the "Enable" todo is attached by the provider and closes
//! itself once the profile shows the extension enabled.
//!
//! macOS only: there the `external` method writes under the home directory and needs no root, so
//! the run never reaches `sudo`. (Linux writes `/usr/share/...`, a root step; the provider's own
//! tests cover that with a sandboxed root.)
#![cfg(target_os = "macos")]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{Value, json};

const ID: &str = "dbepggeogbaibhgnhhndojpepiihcmeb";

struct Sb {
    tmp: tempfile::TempDir,
    home: PathBuf,
    machine: PathBuf,
}

fn write(p: &Path, text: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

/// The HOME the provider sees (a browser's data is not redirected by `--home`).
fn browser_home(tmp: &tempfile::TempDir) -> PathBuf {
    tmp.path().join("sentinel")
}

fn sandbox() -> Sb {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("repo");
    write(&root.join("dots.toml"), "schema = 1\nname = \"t\"\n");
    write(
        &root.join("packages/vimium/package.toml"),
        &format!("schema = 1\nname = \"vimium\"\n\n[providers.browser-ext]\nchrome = \"{ID}\"\n"),
    );
    write(
        &root.join("bundles/all.toml"),
        "schema = 1\npackages = [\"vimium\"]\n",
    );
    let home = tmp.path().join("home");
    write(
        &browser_home(&tmp).join("Library/Application Support/Google/Chrome/Default/Preferences"),
        "{}",
    );
    let machine = tmp.path().join("machine.toml");
    write(
        &machine,
        &format!(
            "schema = 1\nroot = {:?}\nbundles = [\"all\"]\n",
            root.display().to_string()
        ),
    );
    Sb { tmp, home, machine }
}

fn run(b: &Sb, args: &[&str]) -> (String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_dots"))
        .env_clear()
        .envs(dots_testkit::system_env())
        .env("PATH", dots_testkit::system_path())
        .env("DOTS_PROVIDERS", "browser-ext")
        .env("DOTS_SYSTEM_ROOT", b.tmp.path().join("sys"))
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
    (
        String::from_utf8_lossy(&o.stdout).into_owned(),
        String::from_utf8_lossy(&o.stderr).into_owned(),
    )
}

fn json_of(args: &[&str], b: &Sb) -> Value {
    let (out, err) = run(b, args);
    serde_json::from_str(&out).unwrap_or_else(|e| panic!("{e}: {out}\n{err}"))
}

fn chrome_prefs(b: &Sb, state: i64) {
    write(
        &browser_home(&b.tmp).join("Library/Application Support/Google/Chrome/Default/Preferences"),
        &json!({"extensions": {"settings": {ID: {"state": state, "manifest": {"version": "2.1.2"}}}}})
            .to_string(),
    );
}

fn state_of(b: &Sb, item: &str) -> String {
    let d = json_of(&["status", "--all", "--json"], b);
    d["data"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["name"] == item || i["package"] == item)
        .map_or("absent".into(), |i| {
            i["state"].as_str().unwrap().to_string()
        })
}

#[test]
fn apply_writes_the_file_then_status_is_pending_restart_and_the_enable_todo_closes_itself() {
    let b = sandbox();
    let (out, err) = run(&b, &["apply", "--yes", "--no-input"]);
    let ext = browser_home(&b.tmp).join(format!(
        "Library/Application Support/Google/Chrome/External Extensions/{ID}.json"
    ));
    assert!(ext.is_file(), "{out}\n{err}");
    assert!(
        out.contains("pending-restart"),
        "apply says the browser must restart: {out}"
    );

    // Before the browser restarts.
    assert_eq!(state_of(&b, "vimium"), "pending-restart");
    let todo = json_of(&["todo", "--json"], &b);
    let actions = todo["data"]["actions"].as_array().unwrap();
    assert_eq!(actions.len(), 1, "{todo}");
    assert_eq!(actions[0]["id"], "vimium/enable-chrome");
    assert_eq!(actions[0]["status"], "pending");
    assert_eq!(actions[0]["check"], true);

    // Chrome starts and lists the extension, disabled: installed, but the todo stays open.
    chrome_prefs(&b, 0);
    assert_eq!(state_of(&b, "vimium"), "ok");
    let o = json_of(&["todo", "check", "--json"], &b);
    assert_eq!(o["data"]["not_yet"][0], "vimium/enable-chrome");

    // The user enables it.
    chrome_prefs(&b, 1);
    let o = json_of(&["todo", "check", "--json"], &b);
    assert_eq!(o["data"]["closed"][0], "vimium/enable-chrome");
    let todo = json_of(&["todo", "--json"], &b);
    assert_eq!(todo["data"]["actions"][0]["status"], "auto");
}
