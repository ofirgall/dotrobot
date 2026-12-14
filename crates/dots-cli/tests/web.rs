//! `dots web` argument rules: `--json` and a port out of range are usage errors.

mod common;

use std::process::Command;

use serde_json::Value;

fn dots(home: &std::path::Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_dots"))
        .arg("--home")
        .arg(home)
        .args(args)
        .env("HOME", home.join("sentinel"))
        .output()
        .unwrap()
}

#[test]
fn json_is_refused_with_one_usage_error_document() {
    let tmp = tempfile::tempdir().unwrap();
    let out = dots(tmp.path(), &["web", "--json"]);
    assert_eq!(out.status.code(), Some(64));
    let doc: Value = serde_json::from_slice(&out.stdout).expect("one JSON document");
    assert_eq!(doc["schema"], "dots/web@1");
    assert_eq!(doc["ok"], false);
    assert_eq!(doc["errors"][0]["code"], "usage-error");
}

#[test]
fn a_port_out_of_range_exits_64() {
    let tmp = tempfile::tempdir().unwrap();
    let out = dots(tmp.path(), &["web", "--port", "70000"]);
    assert_eq!(out.status.code(), Some(64));
    assert!(out.stdout.is_empty());
}

#[test]
fn help_lists_web_under_inspect_with_its_flags() {
    let tmp = tempfile::tempdir().unwrap();
    let out = dots(tmp.path(), &["--help"]);
    let text = String::from_utf8_lossy(&out.stdout);
    let inspect = text.split("Inspect:").nth(1).expect("an Inspect group");
    let inspect = inspect.split("\n\n").next().unwrap();
    assert!(inspect.contains("web"), "{text}");
    let out = dots(tmp.path(), &["web", "--help"]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("dots web [--port <n>] [--no-open]"), "{text}");
}
