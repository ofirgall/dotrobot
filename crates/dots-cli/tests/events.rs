//! `--events` through the real binary (cli-events tasks 1-2): flag rules, framing, usage
//! errors and lock contention, against script packages in a `--home` sandbox.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

struct Box_ {
    tmp: tempfile::TempDir,
    home: PathBuf,
    machine: PathBuf,
}

fn write(p: &Path, text: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, dots_testkit::bash_on_windows(text)).unwrap();
}

/// `pkgs`: (name, extra package.toml keys, install command, requires).
fn sandbox(pkgs: &[(&str, &str, &str)]) -> Box_ {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("repo");
    write(&root.join("dots.toml"), "schema = 1\nname = \"t\"\n");
    let mut names = Vec::new();
    for (name, requires, install) in pkgs {
        names.push(format!("\"{name}\""));
        write(
            &root.join(format!("packages/{name}/package.toml")),
            &format!(
                "schema = 1\nname = \"{name}\"\n{requires}\n[providers.script]\ncheck = \"test -f $HOME/{name}.installed\"\nversion = \"echo 1.0.0\"\ninstall = \"{install}\"\n"
            ),
        );
    }
    write(
        &root.join("bundles/all.toml"),
        &format!("schema = 1\npackages = [{}]\n", names.join(", ")),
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
    Box_ { tmp, home, machine }
}

fn touch(name: &str) -> String {
    format!("touch $HOME/{name}.installed")
}

fn cmd(b: &Box_, args: &[&str]) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_dots"));
    c.env_clear()
        .envs(dots_testkit::system_env())
        .env("PATH", dots_testkit::system_path())
        .env("DOTS_PROVIDERS", "script")
        .env("HOME", b.tmp.path().join("sentinel"))
        .current_dir(b.tmp.path())
        .arg("--home")
        .arg(&b.home)
        .arg("--machine-config")
        .arg(&b.machine)
        .args(args);
    c
}

struct Out {
    stdout: String,
    stderr: String,
    code: i32,
}

fn run(b: &Box_, args: &[&str]) -> Out {
    let o = cmd(b, args).stdin(Stdio::null()).output().unwrap();
    Out {
        stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
        code: o.status.code().unwrap_or(-1),
    }
}

fn wait_for(p: &Path) {
    let t = Instant::now();
    while !p.exists() {
        assert!(
            t.elapsed() < Duration::from_secs(20),
            "timed out waiting for {p:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Every stdout line parsed; each must be an object with `event` and `t_ms`.
fn events(o: &Out) -> Vec<Value> {
    assert!(
        o.stdout.ends_with('\n') || o.stdout.is_empty(),
        "{}",
        o.stdout
    );
    o.stdout
        .lines()
        .map(|l| {
            let v: Value = serde_json::from_str(l).unwrap_or_else(|e| panic!("{e}: {l}"));
            assert!(v["event"].is_string(), "{l}");
            assert!(v["t_ms"].is_u64(), "{l}");
            v
        })
        .collect()
}

#[test]
fn events_and_json_conflict_with_exit_64_naming_both() {
    let b = sandbox(&[("hello", "", &touch("hello"))]);
    let o = run(&b, &["apply", "--events", "--json"]);
    assert_eq!(o.code, 64, "{}", o.stderr);
    // --json keeps its one document, so the error is that document.
    let d: Value = serde_json::from_str(&o.stdout).unwrap();
    let msg = d["errors"][0]["message"].as_str().unwrap();
    assert!(msg.contains("--events") && msg.contains("--json"), "{msg}");
    for args in [
        &["upgrade", "--all", "--events", "--json"][..],
        &["restore", "r-1", "--events", "--json"],
        &["todo", "check", "--events", "--json"],
    ] {
        assert_eq!(run(&b, args).code, 64, "{args:?}");
    }
}

#[test]
fn other_commands_reject_events_with_exit_64() {
    let b = sandbox(&[("hello", "", &touch("hello"))]);
    for args in [
        &["status", "--events"][..],
        &["plan", "--events"],
        &["todo", "--events"],
    ] {
        let o = run(&b, args);
        assert_eq!(o.code, 64, "{args:?}");
        // A usage error under --events is still a stream: started, then result.
        let l = events(&o);
        assert_eq!(l.len(), 2, "{args:?}: {}", o.stdout);
        assert_eq!(l[0]["event"], "started");
        assert_eq!(l[1]["event"], "result");
        assert_eq!(l[1]["exit"], 64);
        assert_eq!(l[1]["report"]["errors"][0]["code"], "usage-error");
    }
}

#[test]
fn usage_error_stream_names_the_command_from_argv() {
    let b = sandbox(&[]);
    let o = run(&b, &["apply", "--events", "--no-such-flag"]);
    assert_eq!(o.code, 64);
    let l = events(&o);
    assert_eq!(l[0]["event"], "started");
    assert_eq!(l[0]["schema"], "dots/events@1");
    assert_eq!(l[0]["command"], "apply");
    assert_eq!(l[0]["run_id"], Value::Null);
    assert_eq!(l[0]["dots_version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(l[1]["exit"], 64);
    assert_eq!(l[1]["report"]["schema"], "dots/apply@1");
}

#[test]
fn without_yes_the_run_ends_confirmation_required_and_never_prompts() {
    let b = sandbox(&[("hello", "", &touch("hello"))]);
    // A terminal-less stdin would also refuse; the point is the flag alone does it, with the
    // result in the stream and nothing on stderr.
    let o = run(&b, &["apply", "--events"]);
    assert_eq!(o.code, 1, "{}", o.stderr);
    let l = events(&o);
    let last = l.last().unwrap();
    assert_eq!(last["event"], "result");
    assert_eq!(last["exit"], 1);
    assert_eq!(last["report"]["errors"][0]["code"], "confirmation-required");
    assert!(
        last["report"]["errors"][0]["hint"]
            .as_str()
            .unwrap()
            .contains("--yes")
    );
    assert!(!b.home.join("hello.installed").exists());
    assert!(
        !o.stderr.contains("hello"),
        "no progress on stderr: {}",
        o.stderr
    );
}

#[test]
fn a_normal_run_starts_with_started_and_ends_with_the_json_report() {
    let b = sandbox(&[("hello", "", &touch("hello"))]);
    let o = run(&b, &["apply", "--events", "--yes"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(b.home.join("hello.installed").exists());
    let l = events(&o);
    assert_eq!(l[0]["event"], "started");
    assert_eq!(l[0]["command"], "apply");
    let run_id = l[0]["run_id"].as_str().expect("a journaled run has an id");
    assert!(!run_id.is_empty());
    let last = l.last().unwrap();
    assert_eq!(last["event"], "result");
    assert_eq!(last["exit"], 0);
    assert_eq!(last["report"]["schema"], "dots/apply@1");
    assert_eq!(last["report"]["ok"], true);
    // Only the first and last are `started` / `result`.
    assert_eq!(l.iter().filter(|e| e["event"] == "started").count(), 1);
    assert_eq!(l.iter().filter(|e| e["event"] == "result").count(), 1);
}

#[test]
fn a_dry_run_has_no_run_id() {
    let b = sandbox(&[("hello", "", &touch("hello"))]);
    let o = run(&b, &["apply", "--events", "--dry-run"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert_eq!(events(&o)[0]["run_id"], Value::Null);
}

#[test]
fn upgrade_streams_with_its_own_command_name() {
    let b = sandbox(&[("hello", "", &touch("hello"))]);
    let o = run(&b, &["upgrade", "--all", "--events", "--yes"]);
    let l = events(&o);
    assert_eq!(l[0]["event"], "started");
    assert_eq!(l[0]["command"], "upgrade");
    assert_eq!(l.last().unwrap()["event"], "result");
    assert_eq!(l.last().unwrap()["exit"], o.code);
}

#[test]
fn lock_busy_is_started_then_result_with_exit_75() {
    let b = sandbox(&[(
        "slow",
        "",
        "touch $HOME/slow.started; sleep 3; touch $HOME/slow.installed",
    )]);
    let mut first = cmd(&b, &["apply", "--yes"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_for(&b.home.join("slow.started"));
    let o = run(&b, &["apply", "--events", "--yes"]);
    assert_eq!(o.code, 75, "{} {}", o.stdout, o.stderr);
    let l = events(&o);
    assert_eq!(l.len(), 2, "{}", o.stdout);
    assert_eq!(l[0]["event"], "started");
    assert_eq!(l[1]["event"], "result");
    assert_eq!(l[1]["exit"], 75);
    assert_eq!(l[1]["report"]["errors"][0]["code"], "lock-busy");
    first.wait().unwrap();
}

#[test]
fn restore_streams_started_and_result() {
    let b = sandbox(&[]);
    let o = run(&b, &["restore", "r-1", "--events"]);
    let l = events(&o);
    assert_eq!(l.len(), 2, "{}", o.stdout);
    assert_eq!(l[0]["event"], "started");
    assert_eq!(l[0]["command"], "restore");
    assert_eq!(l[1]["event"], "result");
    assert_eq!(l[1]["report"]["schema"], "dots/restore@1");
    assert_eq!(l[1]["exit"], o.code);
}

#[test]
fn events_are_not_offered_without_the_flag() {
    let b = sandbox(&[("hello", "", &touch("hello"))]);
    let o = run(&b, &["apply", "--yes", "--json"]);
    assert_eq!(o.code, 0);
    let d: Value = serde_json::from_str(&o.stdout).unwrap();
    assert_eq!(d["schema"], "dots/apply@1");
}
