//! `dots skill install` and `dots skill list` (task 7.4) in a `--home` sandbox.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

struct Sb {
    tmp: tempfile::TempDir,
    home: PathBuf,
    machine: PathBuf,
}

fn sandbox() -> Sb {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let machine = tmp.path().join("machine.toml");
    Sb { tmp, home, machine }
}

struct Out {
    stdout: String,
    stderr: String,
    code: i32,
}

fn run(b: &Sb, args: &[&str]) -> Out {
    let o = Command::new(env!("CARGO_BIN_EXE_dots"))
        .env_clear()
        .envs(dots_testkit::system_env())
        .env("PATH", dots_testkit::system_path())
        .env("SHELL", "/bin/zsh")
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
        stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
        code: o.status.code().unwrap_or(-1),
    }
}

fn json(o: &Out) -> Value {
    serde_json::from_str(&o.stdout).unwrap_or_else(|e| panic!("{e}: {} {}", o.stdout, o.stderr))
}

fn bundled() -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skill/dots/SKILL.md");
    std::fs::read_to_string(p).unwrap()
}

fn skill(b: &Sb, agent_dir: &str) -> PathBuf {
    b.home.join(agent_dir).join("skills/dots/SKILL.md")
}

#[test]
fn claude_only() {
    let b = sandbox();
    std::fs::create_dir_all(b.home.join(".codex")).unwrap();
    let o = run(&b, &["skill", "install", "--agent", "claude"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    assert_eq!(
        std::fs::read_to_string(skill(&b, ".claude")).unwrap(),
        bundled()
    );
    // codex exists on this machine but was not asked for
    assert!(!skill(&b, ".codex").exists());
}

#[test]
fn the_default_is_every_agent_found() {
    let b = sandbox();
    std::fs::create_dir_all(b.home.join(".claude")).unwrap();
    std::fs::create_dir_all(b.home.join(".codex")).unwrap();
    let o = run(&b, &["skill", "install", "--json"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let d = json(&o);
    // two agents times two bundled skills
    assert_eq!(d["data"]["installed"].as_array().unwrap().len(), 4, "{d}");
    assert!(skill(&b, ".claude").is_file() && skill(&b, ".codex").is_file());
    assert!(!b.home.join(".pi").exists());
}

#[test]
fn installing_twice_changes_nothing_and_an_edited_copy_is_updated() {
    let b = sandbox();
    std::fs::create_dir_all(b.home.join(".claude")).unwrap();
    let status = |o: &Out| json(o)["data"]["installed"][0]["status"].clone();
    assert_eq!(
        status(&run(&b, &["skill", "install", "--json"])),
        "installed"
    );
    assert_eq!(
        status(&run(&b, &["skill", "install", "--json"])),
        "unchanged"
    );
    std::fs::write(skill(&b, ".claude"), "old\n").unwrap();
    assert_eq!(status(&run(&b, &["skill", "install", "--json"])), "updated");
    assert_eq!(
        std::fs::read_to_string(skill(&b, ".claude")).unwrap(),
        bundled()
    );
}

#[test]
fn a_name_picks_the_skill_and_an_unknown_one_is_a_usage_error() {
    let b = sandbox();
    let ok = run(&b, &["skill", "install", "dots", "--agent", "claude"]);
    assert_eq!(ok.code, 0, "{}{}", ok.stdout, ok.stderr);
    let bad = run(&b, &["skill", "install", "nope", "--agent", "claude"]);
    assert_ne!(bad.code, 0);
    let all = format!("{}{}", bad.stdout, bad.stderr);
    assert!(
        all.contains("no bundled skill `nope`") && all.contains("dots"),
        "{all}"
    );
}

#[test]
fn an_unknown_agent_and_a_machine_without_agents_are_usage_errors() {
    let b = sandbox();
    let o = run(&b, &["skill", "install", "--agent", "emacs"]);
    assert_ne!(o.code, 0);
    assert!(format!("{}{}", o.stdout, o.stderr).contains("unknown agent `emacs`"));
    let o = run(&b, &["skill", "install"]);
    assert_ne!(o.code, 0);
    assert!(format!("{}{}", o.stdout, o.stderr).contains("no coding agent found"));
    assert!(!b.home.join(".claude").exists());
}

#[test]
fn list_shows_the_bundled_skill_and_where_it_is() {
    let b = sandbox();
    std::fs::create_dir_all(b.home.join(".claude")).unwrap();
    let state = |b: &Sb| {
        let d = json(&run(b, &["skill", "list", "--json"]));
        let claude = d["data"]["skills"][0]["agents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["agent"] == "claude")
            .unwrap()
            .clone();
        (d["data"]["skills"][0]["name"].clone(), claude)
    };
    let (name, claude) = state(&b);
    assert_eq!(name, "dots");
    assert_eq!(claude["state"], "not-installed");
    assert_eq!(claude["detected"], true);
    run(&b, &["skill", "install"]);
    assert_eq!(state(&b).1["state"], "installed");
    let human = run(&b, &["skill", "list"]);
    assert!(human.stdout.contains("dots / claude"), "{}", human.stdout);
}

#[test]
fn a_skill_a_repo_package_places_is_left_to_that_package() {
    let b = sandbox();
    let root = b.tmp.path().join("repo");
    let w = |p: &str, t: &str| {
        let p = root.join(p);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, t).unwrap();
    };
    w("dots.toml", "schema = 1\nname = \"t\"\n");
    w(
        "packages/dots/package.toml",
        "schema = 1\nname = \"dots\"\n[providers.agent-skill]\nagents = [\"claude\"]\n",
    );
    w(
        "packages/dots/skill/SKILL.md",
        "---\nname: dots\ndescription: mine\n---\nmy own dots skill\n",
    );
    w("bundles/all.toml", "schema = 1\npackages = [\"dots\"]\n");
    std::fs::write(
        &b.machine,
        format!(
            "schema = 1\nroot = {:?}\nbundles = [\"all\"]\n",
            root.display().to_string()
        ),
    )
    .unwrap();
    let a = run(&b, &["apply", "--yes"]);
    assert_eq!(a.code, 0, "{}{}", a.stdout, a.stderr);
    let o = run(&b, &["skill", "install", "--agent", "claude", "--json"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    assert_eq!(json(&o)["data"]["installed"][0]["status"], "managed");
    assert!(
        std::fs::read_to_string(skill(&b, ".claude"))
            .unwrap()
            .contains("my own dots skill")
    );
}

#[test]
fn list_shows_the_migration_skill() {
    let b = sandbox();
    let d = json(&run(&b, &["skill", "list", "--json"]));
    let names: Vec<_> = d["data"]["skills"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(names, ["dots", "dots-migrate"], "{d}");
    let files = d["data"]["skills"][1]["files"].as_array().unwrap();
    assert!(files.iter().any(|f| f == "SKILL.md"));
    assert!(files.iter().any(|f| f == "references/pitfalls.md"));
    let human = run(&b, &["skill", "list"]);
    assert!(human.stdout.contains("dots-migrate"), "{}", human.stdout);
}

#[test]
fn installing_the_migration_skill_writes_its_files_into_a_temp_agent_dir() {
    let b = sandbox();
    std::fs::create_dir_all(b.home.join(".claude")).unwrap();
    let o = run(
        &b,
        &["skill", "install", "dots-migrate", "--agent", "claude"],
    );
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let dir = b.home.join(".claude/skills/dots-migrate");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skill/dots-migrate");
    for rel in [
        "SKILL.md",
        "references/mapping.md",
        "references/templates.md",
        "references/pitfalls.md",
        "references/migration-md.md",
    ] {
        assert_eq!(
            std::fs::read_to_string(dir.join(rel)).unwrap(),
            std::fs::read_to_string(root.join(rel)).unwrap(),
            "{rel}"
        );
    }
    // only the named skill was installed, and nothing touched the sentinel HOME
    assert!(!b.home.join(".claude/skills/dots").exists());
    assert!(!b.tmp.path().join("sentinel").exists());
    let skill = std::fs::read_to_string(dir.join("SKILL.md")).unwrap();
    assert!(skill.starts_with("---\nname: dots-migrate\n"));
}

#[test]
fn the_migration_skill_keeps_its_promises() {
    // The skill is prose, so pin the rules the task requires: a worktree branch, backups,
    // MIGRATION.md, no apply before the user agrees, a cutover checklist with rollback.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skill/dots-migrate");
    let skill = std::fs::read_to_string(root.join("SKILL.md")).unwrap();
    for needle in [
        "migrate-to-dots",
        "git -C \"$OLD\" worktree add",
        "MIGRATION.md",
        "Never run `dots apply`",
        "Back up before every delete or overwrite",
        "Never read or commit secrets",
        "dots restore",
        "cutover",
    ] {
        assert!(skill.contains(needle), "SKILL.md lacks {needle:?}");
    }
    // every reference it names exists
    for rel in ["mapping", "templates", "pitfalls", "migration-md"] {
        assert!(skill.contains(&format!("references/{rel}.md")), "{rel}");
        assert!(root.join(format!("references/{rel}.md")).is_file(), "{rel}");
    }
}
