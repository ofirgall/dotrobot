//! `--events` through the real binary (cli-events tasks 1-2): flag rules, framing, usage
//! errors and lock contention, against script packages in a `--home` sandbox.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

mod common;
use common::validate_lines;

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

/// Every stdout line parsed and validated against the events schema.
fn events(o: &Out) -> Vec<Value> {
    assert!(
        o.stdout.ends_with('\n') || o.stdout.is_empty(),
        "{}",
        o.stdout
    );
    validate_lines(&o.stdout);
    o.stdout
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

/// The example stream in `docs/events.md` validates too.
#[test]
fn the_documented_example_stream_validates() {
    let doc = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/events.md"),
    )
    .unwrap();
    let block = doc
        .split("```jsonl\n")
        .nth(1)
        .and_then(|r| r.split("```").next())
        .expect("a ```jsonl block in docs/events.md");
    assert!(block.lines().count() >= 3);
    validate_lines(block);
    let first = block.lines().next().unwrap();
    let last = block.lines().last().unwrap();
    assert!(first.contains("\"event\":\"started\""));
    assert!(last.contains("\"event\":\"result\""));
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

// ---- task group 3: the observer mapping -------------------------------------------------

fn of<'a>(l: &'a [Value], event: &str) -> Vec<&'a Value> {
    l.iter().filter(|e| e["event"] == event).collect()
}

fn pos(l: &[Value], f: impl Fn(&Value) -> bool) -> usize {
    l.iter().position(f).expect("event present")
}

#[test]
fn two_concurrent_batches_keep_their_output_under_their_own_step() {
    let b = sandbox(&[
        (
            "alpha",
            "",
            "echo out-alpha-1; sleep 1; printf '\\\\033[31mout-alpha-2\\\\033[0m\\\\n'; touch $HOME/alpha.installed",
        ),
        (
            "beta",
            "",
            "echo out-beta-1; sleep 1; echo out-beta-2; touch $HOME/beta.installed",
        ),
    ]);
    let o = run(&b, &["apply", "--events", "--yes"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    let l = events(&o);
    assert_eq!(l[0]["event"], "started");
    assert_eq!(l[1]["event"], "planned");
    assert_eq!(l[1]["batches"], 2);
    assert_eq!(l[1]["sudo"], 0);
    assert_eq!(l[1]["packages"], serde_json::json!(["alpha", "beta"]));
    let started = of(&l, "batch-started");
    assert_eq!(started.len(), 2);
    let mut steps = std::collections::BTreeMap::new();
    for s in &started {
        let step = s["step"].as_str().unwrap();
        assert!(step.starts_with("batch:"), "{step}");
        assert_eq!(s["provider"], "script");
        assert_eq!(s["interactive"], false);
        assert_eq!(s["sudo"], false);
        steps.insert(
            s["packages"][0].as_str().unwrap().to_string(),
            step.to_string(),
        );
    }
    assert_ne!(steps["alpha"], steps["beta"]);
    // Both ran at the same time: each started before either finished.
    let first_finish = pos(&l, |e| e["event"] == "batch-finished");
    assert!(
        started.iter().all(|s| pos(&l, |e| e == *s) < first_finish),
        "batches overlap: {}",
        o.stdout
    );
    for (pkg, step) in &steps {
        let at = |f: &dyn Fn(&Value) -> bool| pos(&l, |e| f(e));
        let s = at(&|e| e["event"] == "batch-started" && e["step"] == step.as_str());
        let f = at(&|e| e["event"] == "batch-finished" && e["step"] == step.as_str());
        let out: Vec<usize> = (0..l.len())
            .filter(|&i| l[i]["event"] == "output" && l[i]["step"] == step.as_str())
            .collect();
        // The script provider adds its own probe lines; the tool's are the `out-` ones.
        let all = out.len();
        let out: Vec<usize> = out
            .into_iter()
            .filter(|&i| l[i]["line"].as_str().unwrap().starts_with("out-"))
            .collect();
        assert!(all >= out.len());
        assert_eq!(out.len(), 2, "{pkg}: {}", o.stdout);
        assert!(out.iter().all(|&i| s < i && i < f), "{pkg} ordering");
        for &i in &out {
            let line = l[i]["line"].as_str().unwrap();
            assert!(line.contains(pkg) && !line.contains('\u{1b}'), "{line}");
        }
        let fin = &l[f]["results"][0];
        assert_eq!(fin["package"], pkg.as_str());
        assert_eq!(fin["state"], "ok");
        assert!(fin["dur_ms"].is_u64());
    }
    // The post-install presence check is a question, not step output.
    assert!(
        of(&l, "output")
            .iter()
            .all(|e| !e["line"].as_str().unwrap().contains("__dots_installed__")),
        "{}",
        o.stdout
    );
    assert_eq!(l.last().unwrap()["event"], "result");
}

#[test]
fn files_and_hooks_have_events_with_step_ids() {
    let b = sandbox(&[(
        "cfg",
        "[hooks]\npost_install = \"echo hooked\"\n\n[[files]]\nsrc = \"files/aliases\"\ndst = \"{home}/.aliases\"\n",
        &touch("cfg"),
    )]);
    write(
        &b.tmp.path().join("repo/packages/cfg/files/aliases"),
        "alias x=y\n",
    );
    let o = run(&b, &["apply", "--events", "--yes"]);
    assert_eq!(o.code, 0, "{} {}", o.stdout, o.stderr);
    let l = events(&o);
    let phase = of(&l, "phase-started");
    assert!(
        phase
            .iter()
            .any(|p| p["phase"] == "files" && p["total"] == 1),
        "{}",
        o.stdout
    );
    let f = of(&l, "file-done");
    assert_eq!(f.len(), 1);
    assert_eq!(f[0]["package"], "cfg");
    assert_eq!(f[0]["kind"], "link");
    assert_eq!(f[0]["ok"], true);
    assert!(f[0]["step"].as_str().unwrap().starts_with("file:cfg:"));
    assert!(f[0]["step"].as_str().unwrap().ends_with(".aliases"));
    assert_eq!(
        f[0]["dst"].as_str().unwrap(),
        &f[0]["step"].as_str().unwrap()["file:cfg:".len()..]
    );
    assert!(f[0]["dur_ms"].is_u64());
    let h = of(&l, "hook-done");
    assert_eq!(h.len(), 1, "{}", o.stdout);
    assert_eq!(h[0]["step"], "hook:cfg/post_install");
    assert_eq!(h[0]["hook"], "post_install");
    assert_eq!(h[0]["ok"], true);
    // The hook's own output belongs to its step, between its start and its end.
    let hs = pos(&l, |e| e["event"] == "hook-started");
    let hd = pos(&l, |e| e["event"] == "hook-done");
    assert_eq!(l[hs]["step"], "hook:cfg/post_install");
    assert!(
        (hs..hd).any(|i| l[i]["event"] == "output"
            && l[i]["step"] == "hook:cfg/post_install"
            && l[i]["line"] == "hooked"),
        "{}",
        o.stdout
    );
}

#[test]
fn skipped_sudo_steps_are_reported_before_the_result() {
    let b = sandbox(&[
        ("fd", "requires_sudo = true", &touch("fd")),
        ("bat", "", &touch("bat")),
    ]);
    let o = run(&b, &["apply", "--events", "--yes"]);
    let l = events(&o);
    assert!(b.home.join("bat.installed").exists());
    assert!(!b.home.join("fd.installed").exists());
    assert_eq!(l[1]["event"], "planned");
    assert_eq!(l[1]["sudo"], 1);
    let sudo = of(&l, "sudo");
    assert_eq!(sudo.len(), 1, "{}", o.stdout);
    let s = sudo[0];
    assert_eq!(s["state"], "skipped");
    assert_eq!(s["method"], Value::Null);
    assert_eq!(s["reason"], "not-requested");
    assert_eq!(s["hint"], "dots apply --sudo-only");
    assert_eq!(
        s["steps"],
        serde_json::json!([{ "name": "fd", "what": "package", "provider": "script" }])
    );
    assert_eq!(
        pos(&l, |e| e["event"] == "sudo") + 1,
        l.len() - 1,
        "just before result"
    );
    // Nothing prompted.
    assert!(of(&l, "sudo").iter().all(|e| e["state"] != "prompting"));
}

/// A sandbox with a sudo-needing package (`fd`) and an ordinary one (`bat`), run with the given
/// fake sudo environment through `apply --with-sudo --events --yes`.
#[cfg(unix)]
fn sudo_run(env: &[(&str, &str)], extra: &[&str]) -> (Box_, Out, Vec<Value>) {
    let b = sandbox(&[
        ("fd", "requires_sudo = true", &touch("fd")),
        ("bat", "", &touch("bat")),
    ]);
    let mut args = vec!["apply", "--with-sudo", "--events", "--yes"];
    args.extend_from_slice(extra);
    let mut c = cmd(&b, &args);
    for (k, v) in env {
        c.env(k, v);
    }
    let o = c.stdin(Stdio::null()).output().unwrap();
    let o = Out {
        stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
        code: o.status.code().unwrap_or(-1),
    };
    let l = events(&o);
    (b, o, l)
}

#[cfg(unix)]
fn askpass_program(b: &Box_, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let p = b.tmp.path().join("my-askpass");
    std::fs::write(&p, body).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

#[cfg(unix)]
#[test]
fn a_cached_sudo_credential_emits_one_authorized_and_no_prompting() {
    let (b, o, l) = sudo_run(&[("DOTS_TEST_SUDO", dots_testkit::FAKE_SUDO_CACHED)], &[]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    assert!(b.home.join("fd.installed").exists());
    let sudo = of(&l, "sudo");
    assert_eq!(sudo.len(), 1, "{}", o.stdout);
    assert_eq!(sudo[0]["state"], "authorized");
    assert_eq!(sudo[0]["method"], "cached");
    assert!(
        pos(&l, |e| e["event"] == "sudo") < pos(&l, |e| e["event"] == "batch-started"),
        "{}",
        o.stdout
    );
}

#[cfg(unix)]
#[test]
fn an_askpass_dialog_emits_prompting_then_authorized_before_the_first_batch() {
    const PASSWORD: &str = "t3st-pa55-events-canary";
    // Build the sandbox first: the askpass program lives in it.
    let b = sandbox(&[
        ("fd", "requires_sudo = true", &touch("fd")),
        ("bat", "", &touch("bat")),
    ]);
    let askpass = askpass_program(
        &b,
        "#!/bin/sh\nprintf '%s\\n' \"$DOTS_FAKE_SUDO_PASSWORD\"\n",
    );
    let stamp = b.tmp.path().join("sudo.stamp");
    let o = {
        let mut c = cmd(&b, &["apply", "--with-sudo", "--events", "--yes"]);
        c.env("DOTS_TEST_SUDO", dots_testkit::FAKE_SUDO_ASKPASS)
            .env("DOTS_FAKE_SUDO_PASSWORD", PASSWORD)
            .env("DOTS_FAKE_SUDO_STAMP", &stamp)
            .env("SUDO_ASKPASS", &askpass);
        let o = c.stdin(Stdio::null()).output().unwrap();
        Out {
            stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
            code: o.status.code().unwrap_or(-1),
        }
    };
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let l = events(&o);
    assert!(b.home.join("fd.installed").exists());
    let sudo = of(&l, "sudo");
    let states: Vec<_> = sudo.iter().map(|e| e["state"].as_str().unwrap()).collect();
    assert_eq!(states, ["prompting", "authorized"], "{}", o.stdout);
    assert_eq!(sudo[0]["method"], "askpass");
    assert_eq!(sudo[1]["method"], "askpass");
    let authorized = pos(&l, |e| e["event"] == "sudo" && e["state"] == "authorized");
    assert!(authorized < pos(&l, |e| e["event"] == "batch-started"));
    assert!(!o.stdout.contains(PASSWORD) && !o.stderr.contains(PASSWORD));
}

#[cfg(unix)]
#[test]
fn a_declined_askpass_dialog_emits_denied_then_one_skipped() {
    let b = sandbox(&[
        ("fd", "requires_sudo = true", &touch("fd")),
        ("bat", "", &touch("bat")),
    ]);
    let askpass = askpass_program(&b, "#!/bin/sh\nexit 1\n");
    let stamp = b.tmp.path().join("sudo.stamp");
    let mut c = cmd(&b, &["apply", "--with-sudo", "--events", "--yes"]);
    c.env("DOTS_TEST_SUDO", dots_testkit::FAKE_SUDO_ASKPASS)
        .env("DOTS_FAKE_SUDO_PASSWORD", "unused")
        .env("DOTS_FAKE_SUDO_STAMP", &stamp)
        .env("SUDO_ASKPASS", &askpass);
    let r = c.stdin(Stdio::null()).output().unwrap();
    let o = Out {
        stdout: String::from_utf8_lossy(&r.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&r.stderr).into_owned(),
        code: r.status.code().unwrap_or(-1),
    };
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let l = events(&o);
    assert!(b.home.join("bat.installed").exists());
    assert!(!b.home.join("fd.installed").exists());
    let sudo = of(&l, "sudo");
    let states: Vec<_> = sudo.iter().map(|e| e["state"].as_str().unwrap()).collect();
    assert_eq!(states, ["prompting", "denied", "skipped"], "{}", o.stdout);
    assert_eq!(sudo[1]["method"], "askpass");
    assert_eq!(sudo[1]["reason"], "declined");
    assert_eq!(sudo[2]["reason"], "declined");
    assert_eq!(sudo[2]["steps"][0]["name"], "fd");
    assert_eq!(sudo[2]["hint"], "dots apply --sudo-only");
    // `denied` is sent as soon as the dialog returns, before anything runs; `skipped` waits
    // for the full list, just before `result`.
    let denied = pos(&l, |e| e["event"] == "sudo" && e["state"] == "denied");
    let first_work = l
        .iter()
        .position(|e| e["event"] == "batch-started" || e["event"] == "phase-started")
        .expect("work events");
    assert!(denied < first_work, "{}", o.stdout);
    let skipped = pos(&l, |e| e["event"] == "sudo" && e["state"] == "skipped");
    assert!(skipped > first_work, "{}", o.stdout);
    assert_eq!(l[l.len() - 1]["event"], "result");
}

#[cfg(unix)]
#[test]
fn no_way_to_ask_emits_exactly_one_skipped_with_no_prompt_available() {
    // The default fake sudo has no credential and there is no askpass program.
    let (b, o, l) = sudo_run(&[], &[]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    assert!(b.home.join("bat.installed").exists());
    let sudo = of(&l, "sudo");
    assert_eq!(sudo.len(), 1, "{}", o.stdout);
    assert_eq!(sudo[0]["state"], "skipped");
    assert_eq!(sudo[0]["method"], Value::Null);
    assert_eq!(sudo[0]["reason"], "no-prompt-available");
}

/// Lines of a run log without the parts that differ between runs.
fn normalized_log(home: &Path) -> Vec<String> {
    let mut logs = Vec::new();
    fn walk(d: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.file_name().is_some_and(|n| n == "run.log") {
                out.push(p);
            }
        }
    }
    walk(home, &mut logs);
    assert_eq!(logs.len(), 1, "one run.log under {home:?}: {logs:?}");
    std::fs::read_to_string(&logs[0])
        .unwrap()
        .lines()
        .filter(|l| !l.contains("run log:"))
        .map(|l| regex_lite_strip(l, home))
        .collect()
}

/// Drop digits (clock times, durations, run ids) and the sandbox path.
fn regex_lite_strip(line: &str, home: &Path) -> String {
    let root = home.parent().unwrap().display().to_string();
    line.replace(&root, "<box>")
        .chars()
        .filter(|c| !c.is_ascii_digit())
        .collect()
}

#[test]
fn stderr_is_quiet_and_the_run_log_matches_a_run_without_events() {
    let pkgs = [
        ("alpha", "", "echo hi-alpha; touch $HOME/alpha.installed"),
        ("beta", "", "echo hi-beta; touch $HOME/beta.installed"),
    ];
    let plain = sandbox(&pkgs);
    let p = run(&plain, &["apply", "--yes"]);
    assert_eq!(p.code, 0, "{}", p.stderr);
    assert!(!p.stderr.trim().is_empty(), "a plain run draws progress");
    let ev = sandbox(&pkgs);
    let e = run(&ev, &["apply", "--events", "--yes"]);
    assert_eq!(e.code, 0, "{}", e.stderr);
    assert_eq!(e.stderr, "", "no progress on stderr");
    let (mut a, mut b) = (normalized_log(&plain.home), normalized_log(&ev.home));
    assert!(!a.is_empty());
    // Concurrent batches interleave differently from run to run.
    a.sort();
    b.sort();
    assert_eq!(a, b);
}

fn strip_volatile(v: &mut Value) {
    match v {
        Value::Object(m) => {
            for (k, x) in m.iter_mut() {
                if matches!(
                    k.as_str(),
                    "run"
                        | "run_id"
                        | "dur_ms"
                        | "duration_ms"
                        | "log"
                        | "started_at"
                        | "finished_at"
                        | "elapsed_ms"
                ) || k.ends_with("_ms")
                    || k.ends_with("_at")
                {
                    *x = Value::Null;
                } else if let Value::String(s) = x {
                    // Run ids inside paths and messages.
                    *s = s
                        .split('/')
                        .map(|seg| {
                            if seg.len() >= 8
                                && seg.chars().next().is_some_and(|c| c.is_ascii_digit())
                                && seg.contains('-')
                            {
                                "<run>"
                            } else {
                                seg
                            }
                        })
                        .collect::<Vec<_>>()
                        .join("/");
                } else {
                    strip_volatile(x);
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(strip_volatile),
        _ => {}
    }
}

#[test]
fn the_result_report_equals_the_json_document() {
    let pkgs = [
        ("alpha", "", "touch $HOME/alpha.installed"),
        ("beta", "", "touch $HOME/beta.installed"),
    ];
    let j = sandbox(&pkgs);
    let jo = run(&j, &["apply", "--yes", "--json"]);
    assert_eq!(jo.code, 0, "{}", jo.stderr);
    let mut doc: Value = serde_json::from_str(&jo.stdout).unwrap();
    let e = sandbox(&pkgs);
    let eo = run(&e, &["apply", "--events", "--yes"]);
    assert_eq!(eo.code, 0, "{}", eo.stderr);
    let l = events(&eo);
    let mut report = l.last().unwrap()["report"].clone();
    strip_volatile(&mut doc);
    strip_volatile(&mut report);
    // Concurrent batches may finish in either order.
    for v in [&mut doc, &mut report] {
        if let Some(a) = v["data"]["steps"].as_array_mut() {
            a.sort_by_key(|s| s["package"].as_str().unwrap_or("").to_string());
        }
    }
    assert_eq!(doc, report);
}

// ---- task group 5: interrupt and consumer loss -----------------------------------------------

#[cfg(unix)]
mod unix {
    use super::*;
    use std::io::{BufRead, BufReader};

    fn slow_box() -> Box_ {
        sandbox(&[(
            "slow",
            "",
            "touch $HOME/marker; sleep 5; touch $HOME/slow.installed",
        )])
    }

    fn sigint(pid: u32) {
        let st = Command::new("kill")
            .args(["-INT", &pid.to_string()])
            .status()
            .unwrap();
        assert!(st.success());
    }

    fn spawn_apply(b: &Box_) -> std::process::Child {
        cmd(b, &["apply", "--events", "--yes"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    }

    fn finish(child: std::process::Child) -> (Vec<Value>, i32) {
        let o = child.wait_with_output().unwrap();
        let out = Out {
            stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
            stderr: String::new(),
            code: o.status.code().unwrap_or(-1),
        };
        (events(&out), out.code)
    }

    #[test]
    fn one_sigint_ends_with_a_result_of_exit_130() {
        let b = slow_box();
        let child = spawn_apply(&b);
        wait_for(&b.home.join("marker"));
        sigint(child.id());
        let (l, code) = finish(child);
        assert_eq!(l[0]["event"], "started");
        let last = l.last().unwrap();
        assert_eq!(last["event"], "result", "{l:?}");
        assert_eq!(last["exit"], 130);
        assert_eq!(code, 130);
    }

    #[test]
    fn two_sigints_end_with_a_valid_result_of_exit_130() {
        let b = slow_box();
        let child = spawn_apply(&b);
        wait_for(&b.home.join("marker"));
        sigint(child.id());
        std::thread::sleep(Duration::from_millis(150));
        sigint(child.id());
        let (l, code) = finish(child);
        assert_eq!(l[0]["event"], "started");
        let last = l.last().unwrap();
        assert_eq!(last["event"], "result", "{l:?}");
        assert_eq!(last["exit"], 130);
        assert_eq!(code, 130);
        assert_eq!(last["report"]["ok"], false);
        assert_eq!(last["report"]["errors"][0]["code"], "interrupted");
        assert_eq!(last["report"]["schema"], "dots/apply@1");
        assert_eq!(l.iter().filter(|v| v["event"] == "result").count(), 1);
    }

    #[test]
    fn a_closed_stdout_pipe_lets_the_run_complete() {
        let b = sandbox(&[(
            "late",
            "",
            "touch $HOME/go; sleep 1; touch $HOME/late.installed",
        )]);
        let mut child = spawn_apply(&b);
        let mut out = BufReader::new(child.stdout.take().unwrap());
        let mut first = String::new();
        out.read_line(&mut first).unwrap();
        assert!(first.contains("\"started\""), "{first}");
        drop(out);
        let st = child.wait().unwrap();
        assert!(st.code().is_some(), "killed by a signal: {st:?}");
        assert!(b.home.join("late.installed").exists());
        // The run log is still written.
        let log = normalized_log(&b.home);
        assert!(!log.is_empty());
    }
}
