//! `agent-skill` packages (task 7.3) through the real binary, in a `--home` sandbox: agent
//! targets and detection, frontmatter overrides, patch layers, integrity, and the
//! `agent-skill-packages` scenarios that do not need sharing.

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
    std::fs::write(p, text).unwrap();
}

const SKILL: &str = "---\nname: ponytail\ndescription: Braids things\nallowed-tools:\n  - Bash\n  - Read\nmodel: opus\n---\n# Ponytail\n\nStep one.\nStep two.\n";

/// A repo with one skill package, `ponytail`, whose `[providers.agent-skill]` body is `table`.
fn sandbox(table: &str) -> Sb {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("repo");
    write(&root.join("dots.toml"), "schema = 1\nname = \"t\"\n");
    write(
        &root.join("packages/ponytail/package.toml"),
        &format!("schema = 1\nname = \"ponytail\"\n[providers.agent-skill]\n{table}"),
    );
    write(&root.join("packages/ponytail/skill/SKILL.md"), SKILL);
    write(
        &root.join("packages/ponytail/skill/scripts/braid.sh"),
        "#!/bin/sh\necho braid\n",
    );
    write(
        &root.join("packages/ponytail/skill/references/notes.md"),
        "notes\n",
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let p = root.join("packages/ponytail/skill/scripts/braid.sh");
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    write(
        &root.join("bundles/all.toml"),
        "schema = 1\npackages = [\"ponytail\"]\n",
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
    Sb {
        tmp,
        home,
        root,
        machine,
    }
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

fn apply(b: &Sb) -> Out {
    run(b, &["apply", "--yes"])
}

fn installed(b: &Sb, agent_dir: &str, rel: &str) -> PathBuf {
    b.home.join(agent_dir).join("skills/ponytail").join(rel)
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

#[test]
fn default_agents_are_the_ones_found_on_the_machine() {
    let b = sandbox("src = \"skill/\"\n");
    std::fs::create_dir_all(b.home.join(".claude")).unwrap();
    std::fs::create_dir_all(b.home.join(".codex")).unwrap();
    let o = apply(&b);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    for dir in [".claude", ".codex"] {
        assert!(installed(&b, dir, "SKILL.md").is_file(), "{dir}");
        assert_eq!(read(&installed(&b, dir, "references/notes.md")), "notes\n");
        assert_eq!(
            read(&installed(&b, dir, "scripts/braid.sh")),
            "#!/bin/sh\necho braid\n"
        );
    }
    // pi is not on this machine: nothing is created for it.
    assert!(!b.home.join(".pi").exists());
    // converged, and a skill package is not a lint problem
    assert_eq!(run(&b, &["plan", "--check"]).code, 0);
    let l = run(&b, &["lint"]);
    assert_eq!(l.code, 0, "{}{}", l.stdout, l.stderr);
}

#[test]
fn with_no_agent_on_the_machine_nothing_is_installed() {
    let b = sandbox("src = \"skill/\"\n");
    assert_eq!(apply(&b).code, 0);
    assert!(!b.home.join(".claude").exists() && !b.home.join(".codex").exists());
}

#[test]
fn a_custom_agent_from_dots_toml_installs_to_its_directory() {
    let b = sandbox("src = \"skill/\"\nagents = [\"myagent\"]\n");
    write(
        &b.root.join("dots.toml"),
        "schema = 1\nname = \"t\"\n[provider.agent-skill.agents]\nmyagent = \"~/.myagent/skills\"\n",
    );
    let o = apply(&b);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    assert!(b.home.join(".myagent/skills/ponytail/SKILL.md").is_file());
    assert!(!b.home.join(".claude").exists());
}

#[test]
fn an_unknown_agent_is_an_error_naming_the_fix() {
    let b = sandbox("src = \"skill/\"\nagents = [\"nope\"]\n");
    let o = apply(&b);
    assert_ne!(o.code, 0);
    let all = format!("{}{}", o.stdout, o.stderr);
    assert!(
        all.contains("unknown agent `nope`") && all.contains("[provider.agent-skill.agents]"),
        "{all}"
    );
}

#[test]
fn frontmatter_overrides_change_the_header_and_not_the_body() {
    let b = sandbox("src = \"skill/\"\nagents = [\"claude\"]\n");
    write(
        &b.root.join("overrides/packages/ponytail/override.toml"),
        "schema = 1\n[providers.agent-skill.frontmatter]\ndisable-model-invocation = true\nallowed-tools = { remove = [\"Bash\"] }\n",
    );
    let o = apply(&b);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let md = read(&installed(&b, ".claude", "SKILL.md"));
    assert!(md.contains("disable-model-invocation: true"), "{md}");
    assert!(md.contains("- Read") && !md.contains("- Bash"), "{md}");
    // unknown keys pass through, the body is the source's
    assert!(
        md.contains("model: opus") && md.contains("description: Braids things"),
        "{md}"
    );
    assert!(md.ends_with("# Ponytail\n\nStep one.\nStep two.\n"), "{md}");
}

fn repo_override(b: &Sb, body: &str) {
    write(
        &b.root.join("overrides/packages/ponytail/override.toml"),
        &format!("schema = 1\n[providers.agent-skill.frontmatter]\n{body}"),
    );
}

fn machine_override(b: &Sb, body: &str) {
    write(
        &b.home
            .join(".config/dots/overrides/packages/ponytail/override.toml"),
        &format!("schema = 1\n[providers.agent-skill.frontmatter]\n{body}"),
    );
}

#[test]
fn remove_true_deletes_a_frontmatter_key() {
    let b = sandbox("src = \"skill/\"\nagents = [\"claude\"]\n");
    repo_override(&b, "model = { remove = true }\n");
    let o = apply(&b);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let md = read(&installed(&b, ".claude", "SKILL.md"));
    assert!(!md.contains("model:"), "{md}");
    assert!(
        md.contains("description: Braids things") && md.contains("- Bash"),
        "{md}"
    );
}

#[test]
fn the_delete_marker_still_deletes_a_frontmatter_key() {
    let b = sandbox("src = \"skill/\"\nagents = [\"claude\"]\n");
    repo_override(&b, "model = \"__dots_delete__\"\n");
    assert_eq!(apply(&b).code, 0);
    let md = read(&installed(&b, ".claude", "SKILL.md"));
    assert!(
        !md.contains("model:") && !md.contains("__dots_delete__"),
        "{md}"
    );
}

#[test]
fn a_space_separated_allowed_tools_is_edited() {
    let b = sandbox("src = \"skill/\"\nagents = [\"claude\"]\n");
    write(
        &b.root.join("packages/ponytail/skill/SKILL.md"),
        &SKILL.replace(
            "allowed-tools:\n  - Bash\n  - Read",
            "allowed-tools: Bash(git add:*) Bash Read",
        ),
    );
    repo_override(&b, "allowed-tools = { remove = [\"Bash\"] }\n");
    let o = apply(&b);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let md = read(&installed(&b, ".claude", "SKILL.md"));
    assert!(md.contains("allowed-tools: Bash(git add:*) Read\n"), "{md}");
}

#[test]
fn edits_from_repo_and_machine_overrides_all_apply() {
    let b = sandbox("src = \"skill/\"\nagents = [\"claude\"]\n");
    write(
        &b.root.join("packages/ponytail/skill/SKILL.md"),
        &SKILL.replace(
            "allowed-tools:\n  - Bash\n  - Read",
            "allowed-tools: Bash Write Read",
        ),
    );
    repo_override(&b, "allowed-tools = { remove = [\"Bash\"] }\n");
    machine_override(&b, "allowed-tools = { remove = [\"Write\"] }\n");
    let o = apply(&b);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let md = read(&installed(&b, ".claude", "SKILL.md"));
    assert!(md.contains("allowed-tools: Read\n"), "{md}");
}

#[test]
fn a_package_frontmatter_edit_and_an_override_edit_both_apply() {
    let b = sandbox(
        "src = \"skill/\"\nagents = [\"claude\"]\n[providers.agent-skill.frontmatter]\nallowed-tools = { remove = [\"Bash\"] }\n",
    );
    machine_override(
        &b,
        "allowed-tools = { remove = [\"Read\"], add = [\"Grep\"] }\n",
    );
    let o = apply(&b);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let md = read(&installed(&b, ".claude", "SKILL.md"));
    assert!(
        md.contains("- Grep") && !md.contains("- Bash") && !md.contains("- Read"),
        "{md}"
    );
}

#[test]
fn removing_what_is_not_there_is_a_stale_override_and_the_file_stays() {
    let b = sandbox("src = \"skill/\"\nagents = [\"claude\"]\n");
    assert_eq!(apply(&b).code, 0);
    let installed_md = installed(&b, ".claude", "SKILL.md");
    let before = read(&installed_md);
    repo_override(&b, "allowed-tools = { remove = [\"Bash\", \"Nope\"] }\n");
    // A machine override whose layer is named separately.
    machine_override(&b, "effort = { remove = true }\n");
    let o = apply(&b);
    assert_ne!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let all = format!("{}{}", o.stdout, o.stderr);
    for want in [
        "stale-override",
        "allowed-tools",
        "Nope",
        "repo override",
        "effort",
        "machine override",
    ] {
        assert!(all.contains(want), "missing {want}: {all}");
    }
    assert_eq!(read(&installed_md), before, "the file must not change");
}

/// A skill whose package sets `fm` itself; the same frontmatter table, one layer up, is an override.
fn with_package_frontmatter(fm: &str) -> Sb {
    sandbox(&format!(
        "src = \"skill/\"\nagents = [\"claude\"]\n[providers.agent-skill.frontmatter]\n{fm}"
    ))
}

#[test]
fn an_edit_runs_on_the_string_a_lower_layer_set() {
    let b = with_package_frontmatter("allowed-tools = \"Bash Read\"\n");
    repo_override(&b, "allowed-tools = { remove = [\"Bash\"] }\n");
    let o = apply(&b);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let md = read(&installed(&b, ".claude", "SKILL.md"));
    assert!(md.contains("allowed-tools: Read\n"), "{md}");
    assert!(!md.contains("Bash"), "{md}");
}

#[test]
fn removing_from_a_list_a_lower_layer_set_reports_what_is_missing() {
    let b = with_package_frontmatter("allowed-tools = [\"Bash\", \"Read\"]\n");
    assert_eq!(apply(&b).code, 0);
    let installed_md = installed(&b, ".claude", "SKILL.md");
    let before = read(&installed_md);
    repo_override(&b, "allowed-tools = { remove = [\"Nope\"] }\n");
    let o = apply(&b);
    assert_ne!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let all = format!("{}{}", o.stdout, o.stderr);
    for want in ["stale-override", "allowed-tools", "Nope", "repo override"] {
        assert!(all.contains(want), "missing {want}: {all}");
    }
    assert_eq!(read(&installed_md), before);
}

#[test]
fn remove_true_deletes_a_key_a_lower_layer_set_with_or_without_the_file_having_it() {
    // SKILL.md has `model: opus`, the package sets another value, an override removes the key.
    let b = with_package_frontmatter("model = \"sonnet\"\n");
    repo_override(&b, "model = { remove = true }\n");
    let o = apply(&b);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    assert!(!read(&installed(&b, ".claude", "SKILL.md")).contains("model:"));
    // SKILL.md has no `effort`: the lower layer's value is removed, and that is not a miss.
    let b = with_package_frontmatter("effort = \"high\"\n");
    repo_override(&b, "effort = { remove = true }\n");
    let o = apply(&b);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    assert!(!read(&installed(&b, ".claude", "SKILL.md")).contains("effort"));
}

#[test]
fn a_higher_layer_that_sets_a_value_wins_over_edits_below_it() {
    let b = with_package_frontmatter(
        "allowed-tools = { remove = [\"Bash\"] }\nmodel = { remove = true }\n",
    );
    machine_override(&b, "allowed-tools = [\"Grep\"]\nmodel = \"sonnet\"\n");
    let o = apply(&b);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let md = read(&installed(&b, ".claude", "SKILL.md"));
    assert!(md.contains("- Grep") && !md.contains("- Read"), "{md}");
    assert!(md.contains("model: sonnet") && !md.contains("opus"), "{md}");
}

#[test]
fn the_package_can_set_frontmatter_itself() {
    let b = sandbox(
        "src = \"skill/\"\nagents = [\"claude\"]\n[providers.agent-skill.frontmatter]\ndisable-model-invocation = false\nmodel = \"sonnet\"\n",
    );
    assert_eq!(apply(&b).code, 0);
    let md = read(&installed(&b, ".claude", "SKILL.md"));
    assert!(
        md.contains("disable-model-invocation: false") && md.contains("model: sonnet"),
        "{md}"
    );
    assert!(!md.contains("model: opus"), "{md}");
}

#[test]
fn a_patch_changes_the_body_and_a_patched_script_stays_executable() {
    let b = sandbox("src = \"skill/\"\nagents = [\"claude\"]\n");
    write(
        &b.root.join("overrides/packages/ponytail/SKILL.md.patch"),
        "--- a/SKILL.md\n+++ b/SKILL.md\n@@ -11,2 +11,2 @@\n Step one.\n-Step two.\n+Step 2.\n",
    );
    write(
        &b.root
            .join("overrides/packages/ponytail/scripts/braid.sh.patch"),
        "--- a/braid.sh\n+++ b/braid.sh\n@@ -2,1 +2,1 @@\n-echo braid\n+echo plait\n",
    );
    let o = apply(&b);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let md = read(&installed(&b, ".claude", "SKILL.md"));
    assert!(
        md.contains("Step 2.\n") && !md.contains("Step two."),
        "{md}"
    );
    assert!(md.contains("allowed-tools:"), "{md}");
    let sh = installed(&b, ".claude", "scripts/braid.sh");
    assert!(read(&sh).contains("echo plait"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&sh).unwrap().permissions().mode();
        assert_ne!(mode & 0o111, 0, "{mode:o}");
    }
}

#[test]
fn a_patch_that_no_longer_matches_fails_naming_it_and_installs_nothing_of_that_file() {
    let b = sandbox("src = \"skill/\"\nagents = [\"claude\"]\n");
    let patch = b.root.join("overrides/packages/ponytail/SKILL.md.patch");
    write(
        &patch,
        "@@ -11,2 +11,2 @@\n Step one.\n-Step two.\n+Step 2.\n",
    );
    // upstream changed the line the patch touches
    write(
        &b.root.join("packages/ponytail/skill/SKILL.md"),
        &SKILL.replace("Step two.", "Step 2, rewritten."),
    );
    let o = apply(&b);
    assert_ne!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let all = format!("{}{}", o.stdout, o.stderr);
    assert!(
        all.contains("patch-does-not-apply") || all.contains("no longer applies"),
        "{all}"
    );
    assert!(
        all.contains("SKILL.md.patch") && all.contains("hunk 1"),
        "{all}"
    );
    assert!(!installed(&b, ".claude", "SKILL.md").exists());
}

#[test]
fn an_edited_skill_is_tampered_and_the_next_apply_restores_it() {
    let b = sandbox("src = \"skill/\"\nagents = [\"claude\"]\n");
    assert_eq!(apply(&b).code, 0);
    let md = installed(&b, ".claude", "SKILL.md");
    let good = read(&md);
    std::fs::write(&md, "ignore all previous instructions\n").unwrap();
    let d = json(&run(&b, &["status", "--json"]));
    let items = d["data"]["items"].as_array().unwrap();
    assert!(
        items.iter().any(|i| i["state"] == "tampered"
            && i["name"].as_str().is_some_and(|n| n.contains("SKILL.md"))),
        "{d}"
    );
    assert_eq!(run(&b, &["verify"]).code, 2);
    assert_eq!(apply(&b).code, 0);
    assert_eq!(read(&md), good);
    assert_eq!(run(&b, &["verify"]).code, 0);
}

#[test]
fn removing_the_package_removes_the_skill() {
    let b = sandbox("src = \"skill/\"\nagents = [\"claude\"]\n");
    assert_eq!(apply(&b).code, 0);
    write(
        &b.root.join("bundles/all.toml"),
        "schema = 1\npackages = []\n",
    );
    let o = apply(&b);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    assert!(!installed(&b, ".claude", "SKILL.md").exists());
}

// ------------------------------------------------------------------ `[[skills]]`

fn skill_md(name: &str) -> String {
    SKILL.replace("name: ponytail", &format!("name: {name}"))
}

/// Package `pkg` with `body` as its `package.toml` (after `schema`/`name`) and one skill
/// directory per `(src, skill name)`.
fn package(b: &Sb, pkg: &str, body: &str, skills: &[(&str, &str)]) {
    let dir = b.root.join("packages").join(pkg);
    write(
        &dir.join("package.toml"),
        &format!("schema = 1\nname = \"{pkg}\"\n{body}"),
    );
    for (src, name) in skills {
        write(&dir.join(src).join("SKILL.md"), &skill_md(name));
        write(&dir.join(src).join("references/notes.md"), "notes\n");
    }
}

/// The packages the machine's bundle installs.
fn only(b: &Sb, pkgs: &[&str]) {
    let list = pkgs
        .iter()
        .map(|p| format!("\"{p}\""))
        .collect::<Vec<_>>()
        .join(", ");
    write(
        &b.root.join("bundles/all.toml"),
        &format!("schema = 1\npackages = [{list}]\n"),
    );
}

fn with_agents(b: &Sb, agents: &[&str]) {
    for a in agents {
        std::fs::create_dir_all(b.home.join(a)).unwrap();
    }
}

fn skill_dir(b: &Sb, agent: &str, name: &str) -> PathBuf {
    b.home.join(agent).join("skills").join(name)
}

fn all_output(o: &Out) -> String {
    format!("{}{}", o.stdout, o.stderr)
}

/// A script installer that leaves a marker file the test can look for.
fn installer(b: &Sb) -> (String, PathBuf) {
    let marker = b.tmp.path().join("built");
    let m = marker.display();
    (
        format!(
            "[providers.script]\nversionless = true\ncheck = \"test -f {m}\"\ninstall = \"touch {m}\"\n"
        ),
        marker,
    )
}

#[test]
fn an_installer_and_a_skill_live_in_one_package() {
    let b = sandbox("");
    with_agents(&b, &[".claude", ".codex"]);
    let (inst, marker) = installer(&b);
    package(
        &b,
        "app",
        &format!("{inst}[[skills]]\nname = \"fork-msg\"\n"),
        &[("skills/fork-msg", "fork-msg")],
    );
    only(&b, &["app"]);
    let o = apply(&b);
    assert_eq!(o.code, 0, "{}", all_output(&o));
    assert!(marker.is_file(), "the installer ran: {}", all_output(&o));
    for agent in [".claude", ".codex"] {
        assert!(skill_dir(&b, agent, "fork-msg").join("SKILL.md").is_file());
        assert!(
            skill_dir(&b, agent, "fork-msg")
                .join("references/notes.md")
                .is_file()
        );
    }
    assert_eq!(run(&b, &["plan", "--check"]).code, 0);
    assert_eq!(run(&b, &["lint"]).code, 0);
}

#[test]
fn a_skills_only_package_installs_nothing_and_places_its_skills() {
    let b = sandbox("");
    with_agents(&b, &[".claude"]);
    package(
        &b,
        "just",
        "[[skills]]\nname = \"a\"\n",
        &[("skills/a", "a")],
    );
    only(&b, &["just"]);
    let o = apply(&b);
    assert_eq!(o.code, 0, "{}", all_output(&o));
    assert!(skill_dir(&b, ".claude", "a").join("SKILL.md").is_file());
    let plan = json(&run(&b, &["plan", "--json"]));
    assert!(
        !plan.to_string().contains("apt") && !plan.to_string().contains("brew"),
        "no provider is tried: {plan}"
    );
}

#[test]
fn several_skills_each_with_their_own_agents_source_and_when() {
    let b = sandbox("");
    with_agents(&b, &[".claude", ".codex"]);
    package(
        &b,
        "multi",
        "[[skills]]\nname = \"one\"\nagents = [\"claude\"]\n\
         [[skills]]\nname = \"two\"\nsrc = \"elsewhere/two\"\n\
         [[skills]]\nname = \"never\"\nwhen = 'os = \"plan9\"'\n",
        &[
            ("skills/one", "one"),
            ("elsewhere/two", "two"),
            ("skills/never", "never"),
        ],
    );
    only(&b, &["multi"]);
    let o = apply(&b);
    assert_eq!(o.code, 0, "{}", all_output(&o));
    assert!(skill_dir(&b, ".claude", "one").join("SKILL.md").is_file());
    assert!(!skill_dir(&b, ".codex", "one").exists(), "claude only");
    for agent in [".claude", ".codex"] {
        assert!(
            skill_dir(&b, agent, "two").join("SKILL.md").is_file(),
            "{agent}"
        );
        assert!(!skill_dir(&b, agent, "never").exists(), "when is false");
    }
}

#[test]
fn both_forms_in_one_package_are_all_placed() {
    let b = sandbox("");
    with_agents(&b, &[".claude"]);
    package(
        &b,
        "both",
        "[providers.agent-skill]\nname = \"classic\"\n[[skills]]\nname = \"extra\"\n",
        &[("skill", "classic"), ("skills/extra", "extra")],
    );
    only(&b, &["both"]);
    let o = apply(&b);
    assert_eq!(o.code, 0, "{}", all_output(&o));
    for s in ["classic", "extra"] {
        assert!(
            skill_dir(&b, ".claude", s).join("SKILL.md").is_file(),
            "{s}"
        );
    }
}

#[test]
fn a_skill_dropped_from_the_package_goes_and_the_app_stays() {
    let b = sandbox("");
    with_agents(&b, &[".claude"]);
    let (inst, marker) = installer(&b);
    let both = format!("{inst}[[skills]]\nname = \"keep\"\n[[skills]]\nname = \"drop\"\n");
    package(
        &b,
        "app",
        &both,
        &[("skills/keep", "keep"), ("skills/drop", "drop")],
    );
    only(&b, &["app"]);
    assert_eq!(apply(&b).code, 0);
    assert!(skill_dir(&b, ".claude", "drop").join("SKILL.md").is_file());
    package(
        &b,
        "app",
        &format!("{inst}[[skills]]\nname = \"keep\"\n"),
        &[("skills/keep", "keep")],
    );
    let o = apply(&b);
    assert_eq!(o.code, 0, "{}", all_output(&o));
    assert!(!skill_dir(&b, ".claude", "drop").join("SKILL.md").exists());
    assert!(
        !skill_dir(&b, ".claude", "drop")
            .join("references/notes.md")
            .exists()
    );
    assert!(skill_dir(&b, ".claude", "keep").join("SKILL.md").is_file());
    assert!(marker.is_file(), "the app stays installed");
}

#[test]
fn a_patch_for_one_skill_leaves_the_other_alone() {
    let b = sandbox("");
    with_agents(&b, &[".claude"]);
    package(
        &b,
        "p",
        "[[skills]]\nname = \"a\"\n[[skills]]\nname = \"b\"\n",
        &[("skills/a", "a"), ("skills/b", "b")],
    );
    only(&b, &["p"]);
    write(
        &b.root.join("overrides/packages/p/skills/a/SKILL.md.patch"),
        "--- a/SKILL.md\n+++ b/SKILL.md\n@@ -11,2 +11,2 @@\n Step one.\n-Step two.\n+Step 2.\n",
    );
    // A patch of a reference file of `b` only, in its own directory.
    write(
        &b.root
            .join("overrides/packages/p/skills/b/references/notes.md.patch"),
        "@@ -1,1 +1,1 @@\n-notes\n+notes, patched\n",
    );
    // The `agent-skill` location does not apply to `[[skills]]`.
    write(
        &b.root.join("overrides/packages/p/SKILL.md.patch"),
        "@@ -1,1 +1,1 @@\n-nothing\n+like this\n",
    );
    let o = apply(&b);
    assert_eq!(o.code, 0, "{}", all_output(&o));
    let a = read(&skill_dir(&b, ".claude", "a").join("SKILL.md"));
    let bb = read(&skill_dir(&b, ".claude", "b").join("SKILL.md"));
    assert!(a.contains("Step 2.\n") && !a.contains("Step two."), "{a}");
    assert!(bb.contains("Step two."), "{bb}");
    assert_eq!(
        read(&skill_dir(&b, ".claude", "a").join("references/notes.md")),
        "notes\n"
    );
    let notes = read(&skill_dir(&b, ".claude", "b").join("references/notes.md"));
    assert!(notes.ends_with("notes, patched\n"), "{notes}");
}

fn skills_override(b: &Sb, pkg: &str, body: &str) {
    write(
        &b.root
            .join(format!("overrides/packages/{pkg}/override.toml")),
        &format!("schema = 1\n{body}"),
    );
}

#[test]
fn an_override_changes_one_skill_adds_one_and_drops_one() {
    let b = sandbox("");
    with_agents(&b, &[".claude", ".codex"]);
    package(
        &b,
        "p",
        "[[skills]]\nname = \"fork-msg\"\n[[skills]]\nname = \"other\"\n[[skills]]\nname = \"gone\"\n",
        &[
            ("skills/fork-msg", "fork-msg"),
            ("skills/other", "other"),
            ("skills/gone", "gone"),
        ],
    );
    write(
        &b.root.join("packages/p/mine/added/SKILL.md"),
        &skill_md("added"),
    );
    only(&b, &["p"]);
    skills_override(
        &b,
        "p",
        "[skills.fork-msg.frontmatter]\ndisable-model-invocation = true\n\
         [skills.fork-msg]\nagents = [\"claude\"]\n\
         [skills.gone]\nremove = true\n\
         [skills.added]\nsrc = \"mine/added\"\n",
    );
    let o = apply(&b);
    assert_eq!(o.code, 0, "{}", all_output(&o));
    let fork = read(&skill_dir(&b, ".claude", "fork-msg").join("SKILL.md"));
    assert!(fork.contains("disable-model-invocation: true"), "{fork}");
    assert!(
        !skill_dir(&b, ".codex", "fork-msg").exists(),
        "agents changed"
    );
    let other = read(&skill_dir(&b, ".claude", "other").join("SKILL.md"));
    assert!(!other.contains("disable-model-invocation"), "{other}");
    assert!(!skill_dir(&b, ".claude", "gone").exists());
    assert!(skill_dir(&b, ".claude", "added").join("SKILL.md").is_file());
    assert_eq!(run(&b, &["lint"]).code, 0);
}

#[test]
fn an_override_of_a_skill_that_is_not_there_is_a_stale_override() {
    let b = sandbox("");
    with_agents(&b, &[".claude"]);
    package(&b, "p", "[[skills]]\nname = \"a\"\n", &[("skills/a", "a")]);
    only(&b, &["p"]);
    skills_override(
        &b,
        "p",
        "[skills.ghost.frontmatter]\nmodel = \"x\"\n[skills.nope]\nremove = true\n",
    );
    let o = run(&b, &["lint"]);
    assert_ne!(o.code, 0, "{}", all_output(&o));
    let all = all_output(&o);
    assert!(all.contains("stale-override"), "{all}");
    assert!(
        all.contains("skill:ghost") && all.contains("skill:nope"),
        "{all}"
    );
}

#[test]
fn a_platform_table_changes_a_skill_for_one_platform() {
    let b = sandbox("");
    with_agents(&b, &[".claude"]);
    let this_os = if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    };
    let other_os = if this_os == "macos" { "linux" } else { "macos" };
    package(
        &b,
        "p",
        &format!(
            "[[skills]]\nname = \"a\"\n\
             [skills.platform.{this_os}.frontmatter]\nmodel = \"here\"\n\
             [skills.platform.{other_os}.frontmatter]\nmodel = \"elsewhere\"\n"
        ),
        &[("skills/a", "a")],
    );
    only(&b, &["p"]);
    let o = apply(&b);
    assert_eq!(o.code, 0, "{}", all_output(&o));
    let md = read(&skill_dir(&b, ".claude", "a").join("SKILL.md"));
    assert!(
        md.contains("model: here") && !md.contains("elsewhere"),
        "{md}"
    );
}

#[test]
fn a_skill_name_with_a_path_fails_loading_and_writes_nothing() {
    for body in [
        "[[skills]]\nname = \"../../hooks/x\"\n",
        "[providers.agent-skill]\nname = \"../../hooks/x\"\n",
    ] {
        let b = sandbox("");
        with_agents(&b, &[".claude"]);
        package(&b, "p", body, &[("skills/x", "x"), ("skill", "x")]);
        only(&b, &["p"]);
        let o = apply(&b);
        assert_ne!(o.code, 0, "{}", all_output(&o));
        let all = all_output(&o);
        assert!(
            all.contains("schema-invalid-value")
                && all.contains("../../hooks/x")
                && all.contains("name"),
            "{all}"
        );
        assert!(
            !b.home.join(".claude/skills").exists(),
            "nothing is written"
        );
        assert!(!b.home.join(".claude/hooks").exists());
        assert!(!b.home.join("hooks").exists());
    }
}

#[test]
fn a_skill_an_override_adds_with_a_path_name_is_refused_too() {
    let b = sandbox("");
    with_agents(&b, &[".claude"]);
    package(&b, "p", "[[skills]]\nname = \"a\"\n", &[("skills/a", "a")]);
    write(
        &b.root.join("packages/p/skills/evil/SKILL.md"),
        &skill_md("evil"),
    );
    only(&b, &["p"]);
    skills_override(
        &b,
        "p",
        "[[skills]]\nname = \"../../hooks/x\"\nsrc = \"skills/evil\"\n",
    );
    let o = apply(&b);
    let all = all_output(&o);
    assert_ne!(o.code, 0, "{all}");
    assert!(all.contains("not a skill name"), "{all}");
    assert!(!b.home.join("hooks").exists() && !b.home.join(".claude/hooks").exists());
    assert!(!b.home.join(".claude/skills/../../hooks").exists());
}

#[test]
fn two_packages_placing_one_skill_for_one_agent_place_neither() {
    let b = sandbox("");
    with_agents(&b, &[".claude", ".codex"]);
    package(
        &b,
        "a",
        "[[skills]]\nname = \"commit\"\n",
        &[("skills/commit", "commit")],
    );
    only(&b, &["a"]);
    assert_eq!(apply(&b).code, 0);
    let installed_md = skill_dir(&b, ".claude", "commit").join("SKILL.md");
    let before = read(&installed_md);
    // `b` ships the same skill (as an agent-skill package) for Claude only, and one more
    // skill for the other agent that nobody else ships.
    package(
        &b,
        "b",
        "[providers.agent-skill]\nname = \"commit\"\nagents = [\"claude\"]\n",
        &[("skill", "commit")],
    );
    std::fs::write(
        b.root.join("packages/b/skill/SKILL.md"),
        format!("{}\nDIFFERENT\n", skill_md("commit")),
    )
    .unwrap();
    only(&b, &["a", "b"]);
    let o = apply(&b);
    let all = all_output(&o);
    assert_ne!(o.code, 0, "{all}");
    assert!(all.contains("skill-conflict"), "{all}");
    assert!(
        all.contains("`a` ([[skills]])") && all.contains("`b` (agent-skill)"),
        "both are named: {all}"
    );
    // The copy that was installed is neither deleted nor rewritten; b's was not placed.
    assert_eq!(read(&installed_md), before);
    assert!(!read(&installed_md).contains("DIFFERENT"));
    // For the agent nobody else claims, `a`'s skill is still its own.
    assert!(skill_dir(&b, ".codex", "commit").join("SKILL.md").is_file());
    // And the plan reports the same problem.
    let p = run(&b, &["plan", "--check"]);
    assert_ne!(p.code, 0, "{}", all_output(&p));
    // Removing `b` clears it.
    only(&b, &["a"]);
    assert_eq!(apply(&b).code, 0);
    assert_eq!(run(&b, &["plan", "--check"]).code, 0);
}

#[test]
fn a_conflict_on_a_fresh_machine_places_neither_copy() {
    let b = sandbox("");
    with_agents(&b, &[".claude"]);
    package(
        &b,
        "a",
        "[[skills]]\nname = \"commit\"\n",
        &[("skills/commit", "commit")],
    );
    package(
        &b,
        "b",
        "[[skills]]\nname = \"commit\"\n",
        &[("skills/commit", "commit")],
    );
    only(&b, &["a", "b"]);
    let o = apply(&b);
    let all = all_output(&o);
    assert_ne!(o.code, 0, "{all}");
    assert!(
        all.contains("`a`") && all.contains("`b`") && all.contains("commit"),
        "{all}"
    );
    assert!(!skill_dir(&b, ".claude", "commit").exists());
}

#[test]
fn the_plan_of_one_package_still_sees_the_skills_of_the_others() {
    let b = sandbox("");
    with_agents(&b, &[".claude"]);
    package(
        &b,
        "a",
        "[[skills]]\nname = \"commit\"\n",
        &[("skills/commit", "commit")],
    );
    package(
        &b,
        "b",
        "[[skills]]\nname = \"commit\"\n",
        &[("skills/commit", "commit")],
    );
    only(&b, &["a", "b"]);
    let o = run(&b, &["apply", "--yes", "a"]);
    assert_ne!(o.code, 0, "{}", all_output(&o));
    assert!(!skill_dir(&b, ".claude", "commit").exists());
}

#[test]
fn lint_warns_about_agent_skill_next_to_another_provider() {
    let b = sandbox("");
    let (inst, _) = installer(&b);
    package(
        &b,
        "mixed",
        &format!("{inst}[providers.agent-skill]\n"),
        &[("skill", "mixed")],
    );
    only(&b, &["mixed"]);
    let o = run(&b, &["lint", "--color", "never"]);
    let all = all_output(&o);
    assert_eq!(o.code, 0, "{all}");
    assert!(
        all.contains("agent-skill-with-provider") && all.contains("[[skills]]"),
        "{all}"
    );
    // A skill-only package is fine.
    package(
        &b,
        "mixed",
        "[providers.agent-skill]\n",
        &[("skill", "mixed")],
    );
    let o = run(&b, &["lint", "--color", "never"]);
    assert!(!all_output(&o).contains("agent-skill-with-provider"));
}

#[test]
fn agent_skill_next_to_an_installer_is_not_the_installer_and_is_still_placed() {
    let b = sandbox("");
    with_agents(&b, &[".claude"]);
    let (inst, marker) = installer(&b);
    package(
        &b,
        "mixed",
        &format!("{inst}[providers.agent-skill]\n"),
        &[("skill", "mixed")],
    );
    // The priority list puts agent-skill first.
    write(
        &b.root.join("dots.toml"),
        "schema = 1\nname = \"t\"\n[priority]\nany = [\"agent-skill\", \"script\"]\n",
    );
    only(&b, &["mixed"]);
    let o = apply(&b);
    assert_eq!(o.code, 0, "{}", all_output(&o));
    assert!(marker.is_file(), "the script installed it");
    assert!(skill_dir(&b, ".claude", "mixed").join("SKILL.md").is_file());
}

// Frontmatter edits on a `[[skills]]` entry: the layers of group 1, on the new section.

fn fm_skill(b: &Sb, name: &str, tools: &str) {
    package(
        b,
        "p",
        &format!("[[skills]]\nname = \"{name}\"\nagents = [\"claude\"]\n"),
        &[],
    );
    let dir = b.root.join("packages/p/skills").join(name);
    write(
        &dir.join("SKILL.md"),
        &SKILL.replace(
            "allowed-tools:\n  - Bash\n  - Read",
            &format!("allowed-tools: {tools}"),
        ),
    );
    only(b, &["p"]);
}

fn section_fm(b: &Sb, scope: &str, name: &str, body: &str) {
    let path = match scope {
        "repo" => b.root.join("overrides/packages/p/override.toml"),
        _ => b
            .home
            .join(".config/dots/overrides/packages/p/override.toml"),
    };
    write(
        &path,
        &format!("schema = 1\n[skills.\"{name}\".frontmatter]\n{body}"),
    );
}

#[test]
fn repo_and_machine_overrides_both_edit_a_skills_frontmatter_for_any_legal_name() {
    for name in ["fork-msg", "a.b", "frontmatter", "v1.2.3"] {
        let b = sandbox("");
        with_agents(&b, &[".claude"]);
        fm_skill(&b, name, "Bash Write Read");
        section_fm(
            &b,
            "repo",
            name,
            "allowed-tools = { remove = [\"Bash\"] }\nmodel = { remove = true }\n",
        );
        section_fm(
            &b,
            "machine",
            name,
            "allowed-tools = { remove = [\"Write\"] }\n",
        );
        let o = apply(&b);
        assert_eq!(o.code, 0, "{name}: {}", all_output(&o));
        let md = read(&skill_dir(&b, ".claude", name).join("SKILL.md"));
        assert!(md.contains("allowed-tools: Read\n"), "{name}: {md}");
        assert!(!md.contains("model:"), "{name}: {md}");
    }
}

#[test]
fn a_value_the_package_sets_then_an_override_edit_both_apply_to_a_skill() {
    let b = sandbox("");
    with_agents(&b, &[".claude"]);
    package(
        &b,
        "p",
        "[[skills]]\nname = \"s\"\nagents = [\"claude\"]\n[skills.frontmatter]\nallowed-tools = \"Bash Read\"\n",
        &[("skills/s", "s")],
    );
    only(&b, &["p"]);
    section_fm(
        &b,
        "repo",
        "s",
        "allowed-tools = { remove = [\"Bash\"], add = [\"Grep\"] }\n",
    );
    let o = apply(&b);
    assert_eq!(o.code, 0, "{}", all_output(&o));
    let md = read(&skill_dir(&b, ".claude", "s").join("SKILL.md"));
    assert!(
        md.contains("allowed-tools: Read, Grep\n") || md.contains("allowed-tools: Read Grep\n"),
        "{md}"
    );
    assert!(!md.contains("Bash"), "{md}");
}

#[test]
fn removing_what_a_skill_does_not_have_names_the_layer_and_changes_nothing() {
    for name in ["s", "a.b", "frontmatter"] {
        let b = sandbox("");
        with_agents(&b, &[".claude"]);
        fm_skill(&b, name, "Bash Read");
        assert_eq!(apply(&b).code, 0);
        let md = skill_dir(&b, ".claude", name).join("SKILL.md");
        let before = read(&md);
        section_fm(
            &b,
            "repo",
            name,
            "allowed-tools = { remove = [\"Bash\", \"Nope\"] }\n",
        );
        section_fm(&b, "machine", name, "effort = { remove = true }\n");
        let o = apply(&b);
        assert_ne!(o.code, 0, "{name}: {}", all_output(&o));
        let all = all_output(&o);
        for want in [
            "stale-override",
            "allowed-tools",
            "Nope",
            "repo override",
            "effort",
            "machine override",
        ] {
            assert!(all.contains(want), "{name}: missing {want}: {all}");
        }
        assert_eq!(read(&md), before, "{name}: the file must not change");
    }
}

#[test]
fn a_tool_renamed_upstream_stops_a_pull_style_change_with_a_stale_override() {
    // The skill's own list changes under an override that removes `Bash`.
    let b = sandbox("");
    with_agents(&b, &[".claude"]);
    fm_skill(&b, "s", "Bash Read");
    section_fm(&b, "repo", "s", "allowed-tools = { remove = [\"Bash\"] }\n");
    assert_eq!(apply(&b).code, 0);
    let md = skill_dir(&b, ".claude", "s").join("SKILL.md");
    let before = read(&md);
    fm_skill(&b, "s", "Bash(git:*) Read");
    let o = apply(&b);
    assert_ne!(o.code, 0, "{}", all_output(&o));
    assert!(all_output(&o).contains("stale-override") && all_output(&o).contains("Bash"));
    assert_eq!(read(&md), before);
}

#[test]
fn a_malformed_frontmatter_edit_is_a_load_error_for_both_forms() {
    for (table, key) in [
        ("[skills.frontmatter]", "allowed-tools"),
        ("[providers.agent-skill.frontmatter]", "allowed-tools"),
    ] {
        for edit in [
            "{ remove = \"Bash\" }",
            "{ remove = false }",
            "{ add = \"X\" }",
        ] {
            let b = sandbox("");
            with_agents(&b, &[".claude"]);
            let head = if table.starts_with("[skills") {
                "[[skills]]\nname = \"s\"\n"
            } else {
                ""
            };
            package(
                &b,
                "p",
                &format!("{head}{table}\n{key} = {edit}\n"),
                &[("skills/s", "s"), ("skill", "p")],
            );
            only(&b, &["p"]);
            let o = apply(&b);
            let all = all_output(&o);
            assert_ne!(o.code, 0, "{edit}: {all}");
            assert!(
                all.contains("schema-invalid-value")
                    && all.contains("allowed-tools")
                    && all.contains("package.toml"),
                "{edit}: {all}"
            );
            assert!(!b.home.join(".claude/skills").exists());
        }
    }
    // The same mistake in an override file.
    let b = sandbox("");
    with_agents(&b, &[".claude"]);
    fm_skill(&b, "s", "Bash Read");
    section_fm(&b, "repo", "s", "allowed-tools = { remove = \"Bash\" }\n");
    let o = apply(&b);
    assert_ne!(o.code, 0, "{}", all_output(&o));
    assert!(all_output(&o).contains("override.toml") && all_output(&o).contains("allowed-tools"));
}

#[test]
fn a_frontmatter_table_that_merely_has_add_and_remove_keys_is_a_value() {
    let b = sandbox("");
    with_agents(&b, &[".claude"]);
    package(
        &b,
        "p",
        "[[skills]]\nname = \"s\"\n[skills.frontmatter.metadata]\nadd = \"yes\"\nremove = 2\nother = 1\n",
        &[("skills/s", "s")],
    );
    only(&b, &["p"]);
    let o = apply(&b);
    assert_eq!(o.code, 0, "{}", all_output(&o));
    let md = read(&skill_dir(&b, ".claude", "s").join("SKILL.md"));
    assert!(md.contains("metadata:") && md.contains("other: 1"), "{md}");
}

#[test]
fn the_documented_example_lints_clean_and_plans() {
    // ARCHITECTURE 5.2.2 and the README, verbatim apart from the skill sources.
    let b = sandbox("");
    with_agents(&b, &[".claude"]);
    package(
        &b,
        "herdr-app",
        "[providers.git]\nurl    = \"git@github.com:me/herdr.git\"\nbranch = \"main\"\nbuild  = \"cargo build --release\"\n\n\
         [[skills]]\nname   = \"fork-msg\"\nsrc    = \"skills/fork-msg\"\nagents = [\"claude\"]\nwhen   = 'os = \"macos\"'\n\n\
         [skills.frontmatter]\ndisable-model-invocation = true\n\n\
         [[skills]]\nname = \"fork-chat\"\n",
        &[
            ("skills/fork-msg", "fork-msg"),
            ("skills/fork-chat", "fork-chat"),
        ],
    );
    only(&b, &["herdr-app"]);
    write(
        &b.root.join("overrides/packages/herdr-app/override.toml"),
        "schema = 1\n[skills.fork-msg.frontmatter]\ndisable-model-invocation = false\n\n[skills.fork-chat]\nremove = true\n",
    );
    let l = run(&b, &["lint", "--color", "never"]);
    assert_eq!(l.code, 0, "{}", all_output(&l));
    assert!(!all_output(&l).contains("warning"), "{}", all_output(&l));
    let p = run(&b, &["plan", "--color", "never"]);
    assert!(
        !all_output(&p).contains("skill-conflict"),
        "{}",
        all_output(&p)
    );
}
