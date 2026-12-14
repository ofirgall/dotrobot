//! `dots ui` outside a terminal: it refuses with a usage error and points at `dots status`.
//! (The view itself is tested against a fake backend in `dots-tui`.)

mod common;

use std::process::Command;

use serde_json::Value;

fn dots(home: &std::path::Path, args: &[&str], env: &[(&str, &str)]) -> std::process::Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_dots"));
    cmd.arg("--home").arg(home).args(args);
    cmd.env("HOME", home.join("sentinel"));
    cmd.env("DOTS_TEST_SUDO", dots_testkit::FAKE_SUDO_NONE);
    for (k, v) in env {
        cmd.env(k, v);
    }
    // `output()` pipes stdout and stderr and gives an empty stdin: never a terminal.
    cmd.output().unwrap()
}

#[test]
fn piped_it_exits_64_and_writes_nothing_to_stdout() {
    let tmp = tempfile::tempdir().unwrap();
    let out = dots(tmp.path(), &["ui"], &[]);
    assert_eq!(out.status.code(), Some(64));
    assert!(out.stdout.is_empty());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("needs a terminal"), "{err}");
    assert!(err.contains("dots status"), "{err}");
}

#[test]
fn under_json_it_prints_one_usage_error_document() {
    let tmp = tempfile::tempdir().unwrap();
    let out = dots(tmp.path(), &["ui", "--json"], &[]);
    assert_eq!(out.status.code(), Some(64));
    let doc: Value = serde_json::from_slice(&out.stdout).expect("one JSON document");
    assert_eq!(doc["schema"], "dots/ui@1");
    assert_eq!(doc["ok"], false);
    assert_eq!(doc["errors"][0]["code"], "usage-error");
    assert!(
        doc["errors"][0]["hint"]
            .as_str()
            .unwrap()
            .contains("dots status")
    );
}

#[test]
fn no_mouse_is_accepted_and_still_refused_when_piped() {
    let tmp = tempfile::tempdir().unwrap();
    let out = dots(tmp.path(), &["ui", "--no-mouse"], &[("TERM", "dumb")]);
    assert_eq!(out.status.code(), Some(64));
}

#[test]
fn help_lists_ui_under_inspect() {
    let tmp = tempfile::tempdir().unwrap();
    let out = dots(tmp.path(), &["--help"], &[]);
    let text = String::from_utf8_lossy(&out.stdout);
    let inspect = text.split("Inspect:").nth(1).expect("an Inspect group");
    let inspect = inspect.split("\n\n").next().unwrap();
    assert!(
        inspect.contains("ui") && inspect.contains("full-screen view"),
        "{text}"
    );
}

#[test]
fn home_ui_leaves_a_piped_bare_dots_alone() {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = tmp.path().join(".config/dots");
    std::fs::create_dir_all(&cfg).unwrap();
    std::fs::write(cfg.join("ui.toml"), "home = \"ui\"\n").unwrap();
    let out = dots(tmp.path(), &[], &[]);
    assert_ne!(
        out.status.code(),
        Some(64),
        "bare dots is the dashboard when piped"
    );
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!err.contains("dots ui"), "{err}");
}
