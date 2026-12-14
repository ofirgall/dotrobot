//! The askpass helper mode through the real binary (tasks 2.2 and 2.4). Debug builds only
//! honor `DOTS_TEST_ASKPASS_DIALOG`, so nothing here ever shows a real dialog.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

fn helper(dialog: &Path, message: Option<&str>, prompt: Option<&str>) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_dots"));
    cmd.env_clear()
        .env("PATH", dots_testkit::system_path())
        .env("DOTS_ASKPASS", "1")
        .env("DOTS_TEST_ASKPASS_DIALOG", dialog)
        .stdin(Stdio::null());
    if let Some(m) = message {
        cmd.env("DOTS_ASKPASS_MESSAGE", m);
    }
    if let Some(p) = prompt {
        cmd.arg(p);
    }
    cmd.output().unwrap()
}

#[test]
fn the_helper_prints_only_the_answer_and_logs_the_message_as_an_argument() {
    let t = tempfile::tempdir().unwrap();
    let log = t.path().join("argv");
    let d = script(
        t.path(),
        "dialog",
        &format!(
            "for a in \"$@\"; do printf '%s\\n' \"$a\" >> {}; done\necho s3cret",
            log.display()
        ),
    );
    let msg = r#"run "apt" \ 'x' $(id)"#;
    let o = helper(&d, Some(msg), Some("[sudo] password for u: "));
    assert_eq!(o.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&o.stdout), "s3cret\n");
    assert!(
        o.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    let argv = std::fs::read_to_string(log).unwrap();
    assert!(argv.lines().any(|l| l == msg), "{argv}");
    assert!(
        !argv.contains("[sudo]"),
        "the variable wins over sudo's prompt: {argv}"
    );
}

#[test]
fn the_prompt_is_the_message_when_the_variable_is_unset() {
    let t = tempfile::tempdir().unwrap();
    let log = t.path().join("argv");
    let d = script(
        t.path(),
        "dialog",
        &format!(
            "for a in \"$@\"; do printf '%s\\n' \"$a\" >> {}; done\necho x",
            log.display()
        ),
    );
    helper(&d, None, Some("[sudo] password for u: "));
    assert!(
        std::fs::read_to_string(log)
            .unwrap()
            .contains("[sudo] password for u: ")
    );
}

#[test]
fn a_cancelled_dialog_exits_non_zero_with_empty_stdout_and_stderr() {
    let t = tempfile::tempdir().unwrap();
    let d = script(t.path(), "dialog", "echo 'user canceled' >&2\nexit 1");
    let o = helper(&d, Some("m"), None);
    assert_eq!(o.status.code(), Some(1));
    assert!(o.stdout.is_empty());
    assert!(o.stderr.is_empty(), "the dialog's stderr is discarded");
}

#[test]
fn a_missing_dialog_exits_non_zero_quietly() {
    let o = helper(Path::new("/nonexistent/dialog"), Some("m"), None);
    assert_ne!(o.status.code(), Some(0));
    assert!(o.stdout.is_empty() && o.stderr.is_empty());
}

/// A normal run does not hand `DOTS_ASKPASS_MESSAGE` (or `DOTS_ASKPASS`) to anything it starts.
#[test]
fn a_normal_run_does_not_pass_the_helper_variables_to_children() {
    let t = tempfile::tempdir().unwrap();
    let out = t.path().join("env");
    let home = t.path().join("home");
    let root = t.path().join("repo");
    std::fs::create_dir_all(&home).unwrap();
    for (rel, body) in [
        ("dots.toml", "schema = 1\nname = \"t\"\n".to_string()),
        (
            "packages/p/package.toml",
            format!(
                "schema = 1\nname = \"p\"\n[providers.script]\ncheck = \"test -f $HOME/p.ver\"\nversion = \"cat $HOME/p.ver\"\ninstall = \"env > {} && echo 1 > $HOME/p.ver\"\n",
                out.display()
            ),
        ),
        (
            "bundles/all.toml",
            "schema = 1\npackages = [\"p\"]\n".to_string(),
        ),
    ] {
        let f = root.join(rel);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, body).unwrap();
    }
    let machine = t.path().join("machine.toml");
    std::fs::write(
        &machine,
        format!(
            "schema = 1\nroot = {:?}\nbundles = [\"all\"]\n",
            root.display().to_string()
        ),
    )
    .unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_dots"))
        .env_clear()
        .envs(dots_testkit::system_env())
        .env("PATH", dots_testkit::system_path())
        .env("DOTS_PROVIDERS", "script")
        .env("HOME", t.path().join("sentinel"))
        .env("DOTS_ASKPASS_MESSAGE", "leak-canary")
        .current_dir(t.path())
        .args(["--home"])
        .arg(&home)
        .arg("--machine-config")
        .arg(&machine)
        .args(["apply", "--yes", "--no-input"])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    let env = std::fs::read_to_string(&out).expect("the install script ran");
    assert!(
        !env.contains("DOTS_ASKPASS") && !env.contains("leak-canary"),
        "{env}"
    );
}

#[test]
fn help_and_the_command_list_do_not_mention_askpass() {
    for args in [
        &["--help"][..],
        &["completions", "bash"],
        &["completions", "zsh"],
        &["completions", "fish"],
        &["completions", "pwsh"],
    ] {
        let o = Command::new(env!("CARGO_BIN_EXE_dots"))
            .env_clear()
            .args(args)
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
        assert!(!text.to_lowercase().contains("askpass"), "{args:?}");
    }
    let usage = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/usage.txt"),
    )
    .unwrap();
    assert!(!usage.to_lowercase().contains("askpass"));
}
