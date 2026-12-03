//! Task 6.11 through the real binary: the journal, `dots log`, and "dots never commits".
//! Every git call pins the identity and ignores the real global and system config.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

struct Box_ {
    tmp: tempfile::TempDir,
    root: PathBuf,
    home: PathBuf,
    machine: PathBuf,
}

impl Box_ {
    fn state(&self) -> PathBuf {
        self.home.join(".local/state/dots")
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
    std::fs::write(p, dots_testkit::bash_on_windows(text)).unwrap();
}

fn git(root: &Path, date: &str, args: &[&str]) -> String {
    let o = Command::new("git")
        .envs(GIT_ENV.iter().copied())
        .env("GIT_AUTHOR_DATE", date)
        .env("GIT_COMMITTER_DATE", date)
        .arg("-C")
        .arg(root)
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

/// A repo with packages `bottom` and `fd` (script provider), a git history and a machine config.
/// `pre`: files created in `$HOME` before any apply (already-installed packages).
fn sandbox(pre: &[&str]) -> Box_ {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("repo");
    write(&root.join("dots.toml"), "schema = 1\nname = \"t\"\n");
    for name in ["bottom", "fd"] {
        write(
            &root.join(format!("packages/{name}/package.toml")),
            &format!(
                "schema = 1\nname = \"{name}\"\n[providers.script]\ncheck = \"test -f $HOME/{name}.installed\"\nversion = \"echo 1.0.0\"\ninstall = \"touch $HOME/{name}.installed\"\n"
            ),
        );
    }
    write(
        &root.join("bundles/all.toml"),
        "schema = 1\npackages = [\"bottom\", \"fd\"]\n",
    );
    let home = tmp.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    for f in pre {
        write(&home.join(f), "");
    }
    let machine = tmp.path().join("machine.toml");
    write(
        &machine,
        &format!(
            "schema = 1\nroot = {:?}\nbundles = [\"all\"]\n",
            root.display().to_string()
        ),
    );
    Box_ {
        tmp,
        root,
        home,
        machine,
    }
}

fn init_repo(b: &Box_) {
    git(&b.root, "2026-10-01T09:00:00Z", &["init", "-q"]);
    git(&b.root, "2026-10-01T09:00:00Z", &["add", "-A"]);
    git(
        &b.root,
        "2026-10-01T09:00:00Z",
        &["commit", "-q", "-m", "cli: add bottom and fd"],
    );
}

fn run(b: &Box_, args: &[&str]) -> (i32, String) {
    let mut c = Command::new(env!("CARGO_BIN_EXE_dots"));
    c.env_clear()
        .env("PATH", dots_testkit::system_path())
        .envs(dots_testkit::system_env())
        .env("DOTS_PROVIDERS", "script")
        .env("HOME", b.tmp.path().join("sentinel"))
        .envs(GIT_ENV.iter().copied())
        .current_dir(b.tmp.path())
        .arg("--home")
        .arg(&b.home)
        .arg("--machine-config")
        .arg(&b.machine)
        .args(args)
        .stdin(Stdio::null());
    let o = c.output().unwrap();
    (
        o.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&o.stdout).into_owned(),
    )
}

fn json(out: &str) -> Value {
    serde_json::from_str(out).unwrap_or_else(|e| panic!("{e}: {out}"))
}

fn validate(doc: &Value) {
    let schema: Value = serde_json::from_str(
        &std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas/dots-log.schema.json"),
        )
        .unwrap(),
    )
    .unwrap();
    jsonschema::validator_for(&schema)
        .unwrap()
        .validate(doc)
        .unwrap_or_else(|e| panic!("{e}\n{doc}"));
}

fn journal(b: &Box_) -> Vec<Value> {
    std::fs::read_to_string(b.state().join("journal.jsonl"))
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn line(ts: &str, host: &str, op: &str, pkg: &str, from: Option<&str>, to: &str) -> String {
    serde_json::json!({
        "ts": ts, "run": "r-old", "host": host, "op": op, "pkg": pkg, "provider": "cargo",
        "from": from, "to": to, "root": "main", "repo_rev": "f4522416", "repo_dirty": false,
        "upstream_rev": null, "dots": "0.1.0", "exit": 0, "dur_ms": 5, "log": null
    })
    .to_string()
}

#[test]
fn one_line_per_action_all_with_the_same_run_and_every_field() {
    let b = sandbox(&[]);
    init_repo(&b);
    let (code, _) = run(&b, &["apply", "--yes", "--json"]);
    assert_eq!(code, 0);
    let j = journal(&b);
    assert_eq!(j.len(), 2);
    assert_eq!(j[0]["run"], j[1]["run"]);
    for l in &j {
        for k in [
            "ts",
            "run",
            "host",
            "op",
            "pkg",
            "provider",
            "from",
            "to",
            "root",
            "repo_rev",
            "repo_dirty",
            "upstream_rev",
            "dots",
            "exit",
            "dur_ms",
            "log",
        ] {
            assert!(l.get(k).is_some(), "missing {k}: {l}");
        }
        assert_eq!(l["op"], "install");
        assert_eq!(l["repo_dirty"], false);
        assert_eq!(l["repo_rev"].as_str().unwrap().len(), 8);
    }
}

#[test]
fn adopting_an_installed_version_is_journaled_as_adopt_once() {
    let b = sandbox(&["bottom.installed"]);
    init_repo(&b);
    let (code, _) = run(&b, &["apply", "--yes", "--json"]);
    assert_eq!(code, 0);
    let j = journal(&b);
    let ops: Vec<(&str, &str)> = j
        .iter()
        .map(|l| (l["op"].as_str().unwrap(), l["pkg"].as_str().unwrap()))
        .collect();
    assert_eq!(ops, [("adopt", "bottom"), ("install", "fd")]);
    assert_eq!(j[0]["to"], "1.0.0");
    // Already owned now: a second apply records nothing new.
    let (code, _) = run(&b, &["apply", "--yes", "--json"]);
    assert_eq!(code, 0);
    assert_eq!(journal(&b).len(), 2);
}

#[test]
fn apply_never_commits_and_a_dirty_repo_is_journaled() {
    let b = sandbox(&[]);
    init_repo(&b);
    let before = git(&b.root, "2026-10-01T09:00:00Z", &["rev-parse", "HEAD"]);
    // dots.toml and dots.lock edited by hand (what `add` leaves behind without --commit).
    write(&b.root.join("dots.toml"), "schema = 1\nname = \"t2\"\n");
    write(&b.root.join("dots.lock"), "schema = 1\n");
    let (code, _) = run(&b, &["apply", "--yes", "--json"]);
    assert_eq!(code, 0);
    assert_eq!(
        git(&b.root, "2026-10-01T09:00:00Z", &["rev-parse", "HEAD"]),
        before
    );
    let status = git(&b.root, "2026-10-01T09:00:00Z", &["status", "--porcelain"]);
    assert!(
        status.contains("M dots.toml") && status.contains("?? dots.lock"),
        "{status}"
    );
    assert_eq!(journal(&b)[0]["repo_dirty"], true);
}

#[test]
fn package_history_merges_commits_and_journal_in_time_order() {
    let b = sandbox(&[]);
    init_repo(&b);
    git(
        &b.root,
        "2026-10-02T09:30:00Z",
        &["commit", "-q", "--allow-empty", "-m", "unrelated"],
    );
    write(&b.root.join("dots.lock"), "bottom = 0.10.2\n");
    git(&b.root, "2026-11-01T10:00:00Z", &["add", "-A"]);
    git(
        &b.root,
        "2026-11-01T10:00:00Z",
        &[
            "commit",
            "-q",
            "-m",
            "dots: upgrade bottom 0.9.6->0.10.2\n\nDots-Op: upgrade\nDots-Package: bottom\n",
        ],
    );
    write(
        &b.state().join("journal.jsonl"),
        &format!(
            "{}\n{}\n{}\n",
            line(
                "2026-11-25T20:11:03Z",
                "work-mbp",
                "upgrade",
                "bottom",
                Some("0.9.6"),
                "0.10.2"
            ),
            line(
                "2026-11-20T14:02:00Z",
                "work-mbp",
                "install",
                "zellij",
                None,
                "0.41.1"
            ),
            line(
                "2026-10-02T09:45:00Z",
                "laptop",
                "install",
                "bottom",
                None,
                "0.9.6"
            ),
        ),
    );
    let (code, out) = run(&b, &["log", "bottom", "--json"]);
    assert_eq!(code, 0, "{out}");
    let d = json(&out);
    validate(&d);
    assert_eq!(d["schema"], "dots/log@1");
    let rows: Vec<(String, String)> = d["data"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (
                e["kind"].as_str().unwrap().into(),
                e["op"].as_str().unwrap().into(),
            )
        })
        .collect();
    // newest first: journal upgrade, the trailer commit, journal install, the add commit
    assert_eq!(
        rows,
        [
            ("journal".to_string(), "upgrade".to_string()),
            ("commit".to_string(), "commit".to_string()),
            ("journal".to_string(), "install".to_string()),
            ("commit".to_string(), "commit".to_string()),
        ]
    );
    let e = &d["data"]["entries"];
    assert_eq!(e[0]["from"], "0.9.6");
    assert_eq!(e[0]["to"], "0.10.2");
    assert_eq!(e[0]["machine"], "work-mbp");
    assert_eq!(e[1]["trailers"]["op"], "upgrade");
    assert_eq!(e[1]["trailers"]["packages"][0], "bottom");
    assert_eq!(e[3]["subject"], "cli: add bottom and fd");
    // the unrelated commit and zellij's journal line are not in bottom's history
    assert!(
        e.as_array()
            .unwrap()
            .iter()
            .all(|x| x["subject"] != "unrelated" && x["pkg"] != "zellij")
    );

    // Human output names the package, versions and provider.
    let (code, out) = run(&b, &["log", "bottom", "--color", "never"]);
    assert_eq!(code, 0);
    assert!(out.contains("bottom"), "{out}");
    assert!(out.contains("0.9.6") && out.contains("0.10.2"), "{out}");
}

#[test]
fn since_and_host_filter_the_timeline() {
    let b = sandbox(&[]);
    init_repo(&b);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let day = |n: u64| {
        // seconds since epoch back to rfc3339 via the same civil algorithm as dots
        let secs = (now - n * 86_400) as i64;
        let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = yoe + era * 400 + i64::from(m <= 2);
        format!(
            "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
            rem / 3600,
            rem % 3600 / 60,
            rem % 60
        )
    };
    write(
        &b.state().join("journal.jsonl"),
        &format!(
            "{}\n{}\n{}\n",
            line(&day(2), "work-mbp", "upgrade", "fd", Some("1"), "2"),
            line(&day(90), "work-mbp", "install", "fd", None, "1"),
            line(&day(3), "laptop", "upgrade", "fd", Some("1"), "2"),
        ),
    );
    let count = |args: &[&str]| -> usize {
        let mut a = vec!["log"];
        a.extend(args);
        a.push("--json");
        let (code, out) = run(&b, &a);
        assert_eq!(code, 0, "{out}");
        let d = json(&out);
        validate(&d);
        d["data"]["entries"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["kind"] == "journal")
            .count()
    };
    assert_eq!(count(&["fd"]), 3);
    assert_eq!(count(&["fd", "--since", "30d"]), 2);
    assert_eq!(count(&["fd", "--since", "30d", "--host", "laptop"]), 1);
    assert_eq!(count(&["--host", "nobody"]), 0);

    let (code, out) = run(&b, &["log", "--since", "soon", "--json"]);
    assert_eq!(code, 64);
    assert_eq!(json(&out)["errors"][0]["code"], "bad-duration");
}

#[test]
fn empty_history_is_a_calm_message() {
    let b = sandbox(&[]);
    let (code, out) = run(&b, &["log", "--color", "never"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("nothing recorded yet"), "{out}");
}

fn jline(run: &str, ts: &str, exit: i32, cmd: Option<&str>) -> String {
    let mut v: Value =
        serde_json::from_str(&line(ts, "work-mbp", "install", "fd", None, "1")).unwrap();
    v["run"] = run.into();
    v["exit"] = exit.into();
    if let Some(c) = cmd {
        v["cmd"] = c.into();
    }
    v.to_string()
}

#[test]
fn runs_summarize_changes_and_failures_with_the_command() {
    let b = sandbox(&[]);
    init_repo(&b);
    let mut lines = Vec::new();
    for i in 0..5 {
        let exit = i32::from(i < 2);
        lines.push(jline(
            "r-new",
            &format!("2026-11-02T10:00:0{i}Z"),
            exit,
            Some("apply"),
        ));
    }
    lines.push(jline("r-old", "2026-10-01T09:00:00Z", 0, None));
    write(&b.state().join("journal.jsonl"), &(lines.join("\n") + "\n"));
    let (code, out) = run(&b, &["log", "--json"]);
    assert_eq!(code, 0, "{out}");
    let d = json(&out);
    validate(&d);
    let runs = d["data"]["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0]["run"], "r-new");
    assert_eq!(runs[0]["command"], "apply");
    assert_eq!(runs[0]["changes"], 5);
    assert_eq!(runs[0]["failures"], 2);
    assert_eq!(runs[0]["ts"], "2026-11-02T10:00:00Z");
    assert_eq!(runs[0]["machine"], "work-mbp");
    assert_eq!(runs[0]["rev"], "f4522416");
    // Old runs: no recorded command.
    assert_eq!(runs[1]["run"], "r-old");
    assert!(runs[1]["command"].is_null());
    assert_eq!(runs[1]["changes"], 1);
}

#[test]
fn a_real_run_records_its_command_without_global_flags() {
    let b = sandbox(&[]);
    init_repo(&b);
    let (code, _) = run(&b, &["apply", "--yes", "--json"]);
    assert_eq!(code, 0);
    let (_, out) = run(&b, &["log", "--json"]);
    let d = json(&out);
    validate(&d);
    let runs = d["data"]["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0]["command"], "apply --yes");
    assert_eq!(runs[0]["changes"], 2);
    assert_eq!(runs[0]["failures"], 0);
}
