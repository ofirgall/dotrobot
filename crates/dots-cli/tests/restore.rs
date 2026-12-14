use std::fs;
mod common;

use std::process::Command;

use dots_files::{FilesCtx, LayerSrc, Mode, ResolvedFile, apply, plan};

fn dots(home: &std::path::Path, args: &[&str]) -> (i32, serde_json::Value) {
    let out = Command::new(env!("CARGO_BIN_EXE_dots"))
        .env("DOTS_TEST_SUDO", dots_testkit::FAKE_SUDO_NONE)
        .arg("--home")
        .arg(home)
        .args(args)
        .arg("--json")
        .output()
        .unwrap();
    let v = serde_json::from_slice(&out.stdout).unwrap_or(serde_json::Value::Null);
    (out.status.code().unwrap(), v)
}

/// A home whose `.gitconfig` ("mine") was backed up by run `run-9` and then overwritten.
fn backed_up(tmp: &tempfile::TempDir) -> std::path::PathBuf {
    let home = tmp.path().join("h");
    let state = home.join(".local/state/dots");
    let root = tmp.path().join("repo");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&home).unwrap();
    fs::write(home.join(".gitconfig"), "mine").unwrap();
    fs::write(root.join("g"), "[user]\nname = x\n").unwrap();
    let ctx = FilesCtx::new(&home, &state, &root, "r", "run-9");
    let file = ResolvedFile {
        package: "git".into(),
        mode: Mode::Copy,
        dst: home.join(".gitconfig"),
        src: Some(root.join("g")),
        layers: Vec::<LayerSrc>::new(),
        format: "gitconfig".into(),
        kind: None,
        template: None,
        merge: Default::default(),
        comment: "#".into(),
        extras: Default::default(),
        poke: false,
        integrity: None,
        inline: None,
    };
    for s in plan(&[file], &ctx) {
        assert!(apply(&s, &ctx).error.is_none());
    }
    assert_ne!(fs::read_to_string(home.join(".gitconfig")).unwrap(), "mine");
    home
}

#[test]
fn restore_puts_back_a_backed_up_file() {
    let tmp = tempfile::tempdir().unwrap();
    let home = backed_up(&tmp);
    let (code, v) = dots(&home, &["restore", "run-9"]);
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["schema"], "dots/restore@1");
    assert_eq!(v["data"]["restored"].as_array().unwrap().len(), 1);
    assert_eq!(fs::read_to_string(home.join(".gitconfig")).unwrap(), "mine");

    let (code, v) = dots(&home, &["restore", "nope"]);
    assert_eq!(code, 1);
    assert_eq!(v["errors"][0]["code"], "backup-not-found");
}

#[test]
fn restore_events_stream_started_then_the_restore_document() {
    let tmp = tempfile::tempdir().unwrap();
    let home = backed_up(&tmp);
    // --events: `started`, then `result` carrying the restore document.
    let ev = Command::new(env!("CARGO_BIN_EXE_dots"))
        .arg("--home")
        .arg(&home)
        .args(["restore", "run-9", "--events"])
        .output()
        .unwrap();
    assert_eq!(ev.status.code(), Some(0));
    common::validate_lines(&String::from_utf8_lossy(&ev.stdout));
    let lines: Vec<serde_json::Value> = String::from_utf8_lossy(&ev.stdout)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert_eq!(lines[0]["event"], "started");
    assert_eq!(lines[0]["command"], "restore");
    assert_eq!(lines[1]["event"], "result");
    assert_eq!(lines[1]["exit"], 0);
    assert_eq!(lines[1]["report"]["schema"], "dots/restore@1");
    assert_eq!(
        lines[1]["report"]["data"]["restored"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(fs::read_to_string(home.join(".gitconfig")).unwrap(), "mine");
}
