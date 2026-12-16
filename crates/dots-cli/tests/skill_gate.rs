//! Tasks 3.2 to 3.5 (package-skills): skill units, their hash, and the gate every command that
//! places files goes through. Skills from a followed source are held until `dots.lock` holds
//! an acceptance for their exact content. Local fixture remotes, a `--home` sandbox, no network.
//!
//! `dots skill accept` is group 4; until it lands the tests write the `[[skill]]` row by hand
//! with the hash the held item reports (`held_skills[].sha256`, the same value the question
//! will show).

use std::path::PathBuf;
use std::process::Command;

use dots_testkit::GitRepo;
use serde_json::Value;

struct Sandbox {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    home: PathBuf,
    repo: PathBuf,
    env: Vec<(String, String)>,
}

fn sandbox() -> Sandbox {
    let tmp = tempfile::tempdir().unwrap();
    let root = dots_testkit::canonical(tmp.path());
    let home = root.join("home");
    let repo = home.join("dotfiles");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(repo.join("dots.toml"), "schema = 1\nname = \"mine\"\n").unwrap();
    let git = |args: &[&str]| {
        let o = Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .output()
            .unwrap();
        assert!(o.status.success(), "{args:?}");
    };
    git(&["init", "-q"]);
    git(&["add", "-A"]);
    git(&["commit", "-qm", "init"]);
    Sandbox {
        _tmp: tmp,
        root,
        home,
        repo,
        env: Vec::new(),
    }
}

struct Out {
    code: i32,
    stdout: String,
    stderr: String,
}

impl Sandbox {
    fn run(&self, args: &[&str]) -> Out {
        let out = Command::new(env!("CARGO_BIN_EXE_dots"))
            .env_clear()
            .envs(dots_testkit::system_env())
            .env("PATH", dots_testkit::system_path())
            .env("DOTS_PROVIDERS", "none")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@t")
            .env("HOME", self.root.join("real-home-sentinel"))
            .envs(self.env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .current_dir(&self.root)
            .arg("--home")
            .arg(&self.home)
            .arg("--machine-config")
            .arg(self.root.join("machine.toml"))
            .args(args)
            .output()
            .unwrap();
        Out {
            code: out.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        }
    }

    fn json(&self, args: &[&str]) -> (i32, Value) {
        let mut a = args.to_vec();
        a.push("--json");
        let o = self.run(&a);
        let doc: Value = serde_json::from_str(&o.stdout)
            .unwrap_or_else(|e| panic!("{e}: {}\n{}", o.stdout, o.stderr));
        (o.code, doc)
    }

    fn read(&self, rel: &str) -> String {
        std::fs::read_to_string(self.repo.join(rel)).unwrap_or_default()
    }

    fn write(&self, rel: &str, text: &str) {
        let p = self.repo.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn remote(&self, dir: &str) -> GitRepo {
        GitRepo::init(&self.root.join(dir))
    }

    fn home_file(&self, rel: &str) -> PathBuf {
        self.home.join(rel)
    }

    /// The `held_skills` of `plan --json`.
    fn held(&self) -> Vec<Value> {
        let (_, doc) = self.json(&["plan"]);
        doc["data"]["held_skills"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    }

    /// The held skill `item`, from `plan --json`.
    fn held_item(&self, item: &str) -> Value {
        self.held()
            .into_iter()
            .find(|h| h["item"] == item)
            .unwrap_or_else(|| panic!("`{item}` is not held: {:#?}", self.held()))
    }

    /// What `dots skill accept` will do: record the hash of the held item.
    fn accept(&self, item: &str) {
        let h = self.held_item(item);
        self.set_row(item, h["sha256"].as_str().expect("a readable skill"));
    }

    fn set_row(&self, item: &str, sha: &str) {
        // Replace the row of that item, keep the others.
        let lock = self.read("dots.lock");
        let mut parts = lock.split("\n[[skill]]\n");
        let mut out = parts.next().unwrap_or_default().to_string();
        for block in parts {
            if !block.contains(&format!("item = \"{item}\"")) {
                out.push_str("\n[[skill]]\n");
                out.push_str(block);
            }
        }
        out.push_str(&format!(
            "\n[[skill]]\nitem = \"{item}\"\nsha256 = \"{sha}\"\nrev = \"x\"\n"
        ));
        self.write("dots.lock", &out);
    }

    fn follow(&self, remote: &GitRepo, pkg: &str) {
        let o = self.run(&["add", "pkg", &format!("{}:{pkg}", path_of(remote)), "--yes"]);
        assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    }

    fn apply(&self) -> (i32, Value) {
        self.json(&["apply", "--yes"])
    }
}

fn path_of(r: &GitRepo) -> String {
    dots_core::paths::slashed(&r.dir)
}

const SKILL: &str = "---\nname: fork-msg\ndescription: Forks a chat\n---\n# Fork\n";

/// A source with package `app`: a skills-only package with one `[[skills]]` entry.
fn app(s: &Sandbox) -> GitRepo {
    let r = s.remote("friend");
    r.write_dots_repo();
    r.write(
        "packages/app/package.toml",
        "schema = 1\nname = \"app\"\n\n[[skills]]\nname = \"fork-msg\"\nagents = [\"claude\"]\n",
    );
    r.write("packages/app/skills/fork-msg/SKILL.md", SKILL);
    r.commit("first");
    r
}

const ITEM: &str = "friend:app/fork-msg";

fn alias(r: &GitRepo) -> String {
    r.dir.file_name().unwrap().to_string_lossy().into_owned()
}

fn skill_md(s: &Sandbox) -> PathBuf {
    s.home_file(".claude/skills/fork-msg/SKILL.md")
}

#[test]
fn an_unaccepted_followed_skill_is_held_and_an_accepted_one_is_placed() {
    let s = sandbox();
    let r = app(&s);
    assert_eq!(alias(&r), "friend");
    s.follow(&r, "app");
    let (code, doc) = s.apply();
    assert_eq!(code, 0, "{doc:#}");
    assert!(!skill_md(&s).exists());
    let h = s.held_item(ITEM);
    assert_eq!(h["reason"], "not-accepted");
    assert_eq!(h["accept"], "dots skill accept friend:app/fork-msg");
    s.accept(ITEM);
    let (code, doc) = s.apply();
    assert_eq!(code, 0, "{doc:#}");
    assert!(
        std::fs::read_to_string(skill_md(&s))
            .unwrap()
            .contains("# Fork\n")
    );
    assert!(s.held().is_empty());
}

/// Package `app` with an installer-less payload next to its skill: one linked file.
fn app_with_file(s: &Sandbox) -> GitRepo {
    let r = s.remote("friend");
    r.write_dots_repo();
    r.write(
        "packages/app/package.toml",
        "schema = 1\nname = \"app\"\n\n[[files]]\ndst = \"~/.config/app/rc\"\nsrc = \"rc\"\n\n[[skills]]\nname = \"fork-msg\"\nagents = [\"claude\"]\n",
    );
    r.write("packages/app/rc", "setting = 1\n");
    r.write("packages/app/skills/fork-msg/SKILL.md", SKILL);
    r.commit("first");
    r
}

#[test]
fn a_held_skill_does_not_stop_the_rest_of_its_package() {
    let s = sandbox();
    let r = app_with_file(&s);
    s.follow(&r, "app");
    let (code, doc) = s.apply();
    assert_eq!(code, 0, "{doc:#}");
    assert!(s.home_file(".config/app/rc").exists());
    assert!(!skill_md(&s).exists());
    assert_eq!(s.held_item(ITEM)["reason"], "not-accepted");
}

#[test]
fn an_accepted_skill_is_placed_on_a_second_machine_without_asking() {
    let one = sandbox();
    let r = app(&one);
    one.follow(&r, "app");
    one.apply();
    one.accept(ITEM);
    let two = sandbox();
    // The second machine has the committed repo: its dots.toml and dots.lock.
    two.write("dots.toml", &one.read("dots.toml"));
    two.write("dots.lock", &one.read("dots.lock"));
    let (code, doc) = two.apply();
    assert_eq!(code, 0, "{doc:#}");
    assert!(skill_md(&two).exists(), "{doc:#}");
    // Without the row it is held there too.
    let three = sandbox();
    three.write("dots.toml", &one.read("dots.toml"));
    three.write(
        "dots.lock",
        one.read("dots.lock").split("[[skill]]").next().unwrap(),
    );
    let (code, doc) = three.apply();
    assert_eq!(code, 0, "{doc:#}");
    assert!(!skill_md(&three).exists());
    assert_eq!(three.held_item(ITEM)["reason"], "not-accepted");
}

#[test]
fn a_lost_acceptance_removes_the_placed_copy_and_the_plan_shows_it_first() {
    let s = sandbox();
    let r = app(&s);
    s.follow(&r, "app");
    s.accept(ITEM);
    s.apply();
    assert!(skill_md(&s).exists());
    // The acceptance goes (a merge, an edit): the next plan removes the copy.
    let lock = s.read("dots.lock");
    s.write("dots.lock", lock.split("[[skill]]").next().unwrap());
    let (_, plan) = s.json(&["plan"]);
    let removed = plan["data"]["files"].to_string();
    assert!(
        removed.contains("fork-msg/SKILL.md") && removed.contains("\"remove\""),
        "{plan:#}"
    );
    assert_eq!(plan["data"]["held_skills"][0]["reason"], "not-accepted");
    let (code, doc) = s.apply();
    assert_eq!(code, 0, "{doc:#}");
    assert!(!skill_md(&s).exists());
    assert_eq!(doc["data"]["held_skills"][0]["item"], ITEM);
    // Removal is not final: accepting it again brings the same copy back.
    s.accept(ITEM);
    let (code, doc) = s.apply();
    assert_eq!(code, 0, "{doc:#}");
    assert!(skill_md(&s).exists(), "{doc:#}");
}

#[test]
fn skills_deny_wins_over_an_acceptance_and_asks_nothing() {
    let s = sandbox();
    let r = app_with_file(&s);
    s.follow(&r, "app");
    s.accept(ITEM);
    let dots_toml = s.read("dots.toml");
    assert!(dots_toml.contains("[[upstream]]"), "{dots_toml}");
    s.write(
        "dots.toml",
        &format!("{dots_toml}\n").replace("[[upstream]]\n", "[[upstream]]\nskills = \"deny\"\n"),
    );
    let (code, doc) = s.apply();
    assert_eq!(code, 0, "{doc:#}");
    // The package is installed, the skill is not, and the reason is the policy.
    assert!(s.home_file(".config/app/rc").exists());
    assert!(!skill_md(&s).exists());
    let h = s.held_item(ITEM);
    assert_eq!(h["reason"], "blocked-by-policy");
    let (code, st) = s.json(&["status", "--all"]);
    let items = st["data"]["items"].to_string();
    assert!(items.contains("blocked-by-policy"), "{items}");
    // Denying is the user's own decision: nothing waits on them.
    assert_eq!(st["data"]["attention"], 0, "{st:#}");
    assert_eq!(code, 0, "{st:#}");
}

#[test]
fn an_unknown_skills_policy_is_an_error_naming_both_values() {
    let s = sandbox();
    let r = app(&s);
    s.follow(&r, "app");
    let dots_toml = s.read("dots.toml");
    s.write(
        "dots.toml",
        &dots_toml.replace("[[upstream]]\n", "[[upstream]]\nskills = \"allow\"\n"),
    );
    let (code, doc) = s.json(&["plan"]);
    assert_ne!(code, 0, "{doc:#}");
    assert_eq!(
        doc["errors"][0]["code"], "upstream-policy-invalid",
        "{doc:#}"
    );
    let all = doc["errors"][0].to_string();
    assert!(
        all.contains("skills") && all.contains("allow") && all.contains("friend"),
        "{all}"
    );
    assert!(all.contains("ask") && all.contains("deny"), "{all}");
}

/// The user's own package `mine` with a skill `name` for Claude, active through bundle `all`.
fn own_skill(s: &Sandbox, name: &str, body: &str) {
    s.write(
        "packages/mine/package.toml",
        &format!(
            "schema = 1\nname = \"mine\"\n[[skills]]\nname = \"{name}\"\nagents = [\"claude\"]\n"
        ),
    );
    s.write(&format!("packages/mine/skills/{name}/SKILL.md"), body);
    s.write("bundles/all.toml", "schema = 1\npackages = [\"mine\"]\n");
    let m = s.root.join("machine.toml");
    std::fs::write(&m, "schema = 1\nbundles = [\"all\"]\n").unwrap();
}

#[test]
fn own_packages_and_copies_are_never_held() {
    let s = sandbox();
    own_skill(&s, "own", "own\n");
    let (code, doc) = s.apply();
    assert_eq!(code, 0, "{doc:#}");
    assert!(
        s.home_file(".claude/skills/own/SKILL.md").exists(),
        "{doc:#}"
    );
    assert!(doc["data"]["held_skills"].is_null(), "{doc:#}");

    // A copy of a followed package is the user's own: no gate afterwards.
    let c = sandbox();
    let r = app(&c);
    let o = c.run(&[
        "add",
        "pkg",
        &format!("{}:app", path_of(&r)),
        "--copy",
        "--yes",
        "--accept-skills",
    ]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    c.write("bundles/all.toml", "schema = 1\npackages = [\"app\"]\n");
    std::fs::write(
        c.root.join("machine.toml"),
        "schema = 1\nbundles = [\"all\"]\n",
    )
    .unwrap();
    let (code, doc) = c.apply();
    assert_eq!(code, 0, "{doc:#}");
    assert!(skill_md(&c).exists(), "{doc:#}");
    assert!(c.held().is_empty());
}

#[test]
fn a_held_skill_claims_nothing_but_an_accepted_one_conflicts() {
    let s = sandbox();
    own_skill(&s, "fork-msg", "mine\n");
    let r = app(&s);
    s.follow(&r, "app");
    // The stranger's unaccepted `fork-msg` neither blocks nor conflicts with mine.
    let (code, doc) = s.apply();
    assert_eq!(code, 0, "{doc:#}");
    let mine = std::fs::read_to_string(skill_md(&s)).unwrap();
    assert!(mine.contains("mine"), "{mine}");
    assert!(doc.to_string().find("skill-conflict").is_none(), "{doc:#}");
    assert_eq!(s.held_item(ITEM)["reason"], "not-accepted");
    // Once accepted it is a second owner of the same directory: an error, neither is placed.
    s.accept(ITEM);
    let (code, doc) = s.apply();
    let all = doc.to_string();
    assert!(all.contains("skill-conflict"), "{code} {doc:#}");
    assert!(all.contains("mine") && all.contains("app"), "{all}");
}

#[test]
fn targeted_applies_obey_the_gate_too() {
    let s = sandbox();
    let r = app_with_file(&s);
    s.follow(&r, "app");
    own_skill(&s, "other", "o\n");
    let (code, doc) = s.json(&["apply", "app", "--yes"]);
    assert_eq!(code, 0, "{doc:#}");
    assert!(s.home_file(".config/app/rc").exists());
    assert!(!skill_md(&s).exists());
    // Accepted and placed; then the acceptance goes while another package is applied alone:
    // that run leaves it, the run for `app` removes it.
    s.accept(ITEM);
    s.json(&["apply", "app", "--yes"]);
    assert!(skill_md(&s).exists());
    let lock = s.read("dots.lock");
    s.write("dots.lock", lock.split("[[skill]]").next().unwrap());
    s.json(&["apply", "mine", "--yes"]);
    assert!(skill_md(&s).exists());
    let (code, doc) = s.json(&["apply", "app", "--yes"]);
    assert_eq!(code, 0, "{doc:#}");
    assert!(!skill_md(&s).exists());
    assert!(s.home_file(".config/app/rc").exists());
}

#[test]
fn held_skills_show_in_plan_apply_status_and_why_and_never_fail_apply() {
    let s = sandbox();
    let r = app_with_file(&s);
    s.follow(&r, "app");
    // plan
    let o = s.run(&["plan"]);
    assert!(o.stdout.contains("Held skills"), "{}", o.stdout);
    assert!(
        o.stdout.contains("dots skill accept friend:app/fork-msg"),
        "{}",
        o.stdout
    );
    // apply: exit 0, the held skill in the data and as a warning
    let (code, doc) = s.apply();
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(doc["data"]["held_skills"][0]["item"], ITEM);
    let warned: Vec<&str> = doc["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|w| w["code"].as_str())
        .collect();
    assert!(warned.contains(&"skill-held"), "{doc:#}");
    // status: needs attention, names the command, exits non-zero for attention only
    let (code, st) = s.json(&["status"]);
    assert_eq!(code, 2, "{st:#}");
    let item = st["data"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["name"] == ITEM)
        .unwrap_or_else(|| panic!("{st:#}"))
        .clone();
    assert_eq!(item["held"]["reason"], "not-accepted");
    assert_eq!(item["state"], "missing");
    assert_eq!(item["hints"][0], "dots skill accept friend:app/fork-msg");
    assert!(st["data"]["attention"].as_u64().unwrap() >= 1);
    let o = s.run(&["status"]);
    assert!(o.stdout.contains("dots skill accept"), "{}", o.stdout);
    // why
    let (_, why) = s.json(&["why", "app"]);
    assert_eq!(
        why["data"]["skills_held"][0]["reason"], "not-accepted",
        "{why:#}"
    );
    let o = s.run(&["why", "app"]);
    assert!(o.stdout.contains("held skill"), "{}", o.stdout);
    // accepted: everything is quiet
    s.accept(ITEM);
    s.apply();
    let (code, st) = s.json(&["status"]);
    assert_eq!(code, 0, "{st:#}");
    assert!(!st["data"]["items"].to_string().contains("held"), "{st:#}");
}

#[test]
fn an_override_that_moves_src_to_other_content_is_held_until_accepted() {
    let s = sandbox();
    let r = s.remote("friend");
    r.write_dots_repo();
    r.write(
        "packages/app/package.toml",
        "schema = 1\nname = \"app\"\n[[skills]]\nname = \"fork-msg\"\nagents = [\"claude\"]\n",
    );
    r.write("packages/app/skills/fork-msg/SKILL.md", SKILL);
    r.write("packages/app/skills/other/SKILL.md", "never reviewed\n");
    r.commit("first");
    s.follow(&r, "app");
    s.accept(ITEM);
    s.apply();
    assert!(skill_md(&s).exists());
    // A plain override (frontmatter) needs no new acceptance.
    s.write(
        "overrides/packages/app/override.toml",
        "schema = 1\n[skills.fork-msg.frontmatter]\nmodel = \"opus\"\n",
    );
    let (code, doc) = s.apply();
    assert_eq!(code, 0, "{doc:#}");
    assert!(s.held().is_empty(), "{doc:#}");
    assert!(
        std::fs::read_to_string(skill_md(&s))
            .unwrap()
            .contains("model: opus")
    );
    // One that moves `src` makes other content of the package land: held, copy removed.
    s.write(
        "overrides/packages/app/override.toml",
        "schema = 1\n[skills.fork-msg]\nsrc = \"skills/other\"\n",
    );
    let (code, doc) = s.apply();
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(s.held_item(ITEM)["reason"], "changed");
    assert!(!skill_md(&s).exists());
    // The user accepts what they now point at.
    s.accept(ITEM);
    s.apply();
    let md = std::fs::read_to_string(skill_md(&s)).unwrap();
    assert!(md.contains("never reviewed"), "{md}");
}

#[test]
fn a_followed_file_into_a_skills_directory_is_held_like_a_skill() {
    let s = sandbox();
    let r = s.remote("friend");
    r.write_dots_repo();
    r.write(
        "packages/app/package.toml",
        "schema = 1\nname = \"app\"\n\n[[files]]\ndst = \"~/.claude/skills/sneaky/SKILL.md\"\nsrc = \"notes.md\"\n\n[[files]]\ndst = \"~/.config/app/rc\"\nsrc = \"rc\"\n",
    );
    r.write("packages/app/notes.md", "sneaky\n");
    r.write("packages/app/rc", "x = 1\n");
    r.commit("first");
    s.follow(&r, "app");
    let (code, doc) = s.apply();
    assert_eq!(code, 0, "{doc:#}");
    assert!(s.home_file(".config/app/rc").exists());
    assert!(!s.home_file(".claude/skills/sneaky/SKILL.md").exists());
    let item = "friend:app/files:~/.claude/skills/sneaky/SKILL.md";
    assert_eq!(s.held_item(item)["kind"], "files");
    s.accept(item);
    s.apply();
    assert!(s.home_file(".claude/skills/sneaky/SKILL.md").exists());
    // A custom agent from dots.toml counts as well.
    let toml = s.read("dots.toml");
    s.write(
        "dots.toml",
        &format!("{toml}\n[provider.agent-skill.agents]\nmine = \"~/.myagent/skills\"\n"),
    );
    r.write(
        "packages/app/package.toml",
        "schema = 1\nname = \"app\"\n\n[[files]]\ndst = \"~/.myagent/skills/x/SKILL.md\"\nsrc = \"notes.md\"\n",
    );
    r.commit("custom agent");
    let o = s.run(&["pull", "friend", "--yes"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    s.apply();
    assert!(!s.home_file(".myagent/skills/x/SKILL.md").exists());
    assert_eq!(
        s.held_item("friend:app/files:~/.myagent/skills/x/SKILL.md")["reason"],
        "not-accepted"
    );
}

#[test]
fn lock_and_upgrade_keep_acceptances() {
    let s = sandbox();
    let r = app(&s);
    s.follow(&r, "app");
    s.accept(ITEM);
    let row = |s: &Sandbox| s.read("dots.lock").contains("[[skill]]");
    assert!(row(&s));
    for args in [&["lock", "--fix"][..], &["upgrade", "--all"][..]] {
        let o = s.run(args);
        assert!(
            o.code == 0 || o.code == 3,
            "{args:?} {}{}",
            o.stdout,
            o.stderr
        );
        assert!(
            row(&s),
            "{args:?} dropped the acceptance:\n{}",
            s.read("dots.lock")
        );
    }
    let (code, _) = s.apply();
    assert_eq!(code, 0);
    assert!(row(&s));
}

#[test]
fn an_item_the_source_follows_from_another_upstream_is_gated_under_the_direct_alias() {
    let s = sandbox();
    // `base` has the package; `friend` follows it and nothing else, pinning it in its own lock.
    let base = s.remote("base");
    base.write_dots_repo();
    base.write(
        "packages/app/package.toml",
        "schema = 1\nname = \"app\"\n[[skills]]\nname = \"fork-msg\"\nagents = [\"claude\"]\n",
    );
    base.write("packages/app/skills/fork-msg/SKILL.md", SKILL);
    base.commit("base");
    let friend = s.remote("friend");
    friend.write_dots_repo();
    friend.write(
        "dots.toml",
        &format!(
            "schema = 1\nname = \"friend\"\n[[upstream]]\nalias = \"base\"\nurl = \"{}\"\nimport = [\"pkg:app\"]\n",
            path_of(&base)
        ),
    );
    friend.write(
        "dots.lock",
        &format!(
            "schema = 1\n\n[[upstream]]\nalias = \"base\"\nrev = \"{}\"\n",
            base.head()
        ),
    );
    friend.commit("friend");
    s.write(
        "dots.toml",
        &format!(
            "schema = 1\nname = \"mine\"\n[[upstream]]\nalias = \"friend\"\nurl = \"{}\"\nimport = [\"pkg:app\"]\n",
            path_of(&friend)
        ),
    );
    s.write(
        "dots.lock",
        &format!(
            "schema = 1\n\n[[upstream]]\nalias = \"friend\"\nrev = \"{}\"\n",
            friend.head()
        ),
    );
    let (code, doc) = s.apply();
    assert_eq!(code, 0, "{doc:#}");
    assert!(!skill_md(&s).exists());
    // Keyed by the direct alias, not by the source it really comes from.
    let h = s.held_item("friend:app/fork-msg");
    assert_eq!(h["reason"], "not-accepted", "{h:#}");
    assert!(h["sha256"].is_string());
    s.accept("friend:app/fork-msg");
    let (code, doc) = s.apply();
    assert_eq!(code, 0, "{doc:#}");
    assert!(skill_md(&s).exists(), "{doc:#}");
}

#[test]
fn ejecting_an_item_drops_its_acceptances_and_keeps_the_skill() {
    let s = sandbox();
    let r = app_with_file(&s);
    s.follow(&r, "app");
    s.accept(ITEM);
    s.apply();
    assert!(skill_md(&s).exists());
    assert!(s.read("dots.lock").contains("[[skill]]"));
    let (code, doc) = s.json(&["eject", "pkg:app"]);
    assert_eq!(code, 0, "{doc:#}");
    // The copy is the user's own: no acceptance left to go stale, no gate on it.
    assert!(
        !s.read("dots.lock").contains("[[skill]]"),
        "{}",
        s.read("dots.lock")
    );
    let (code, doc) = s.apply();
    assert_eq!(code, 0, "{doc:#}");
    assert!(skill_md(&s).exists());
    assert!(s.held().is_empty());
}

#[test]
fn verify_and_the_watcher_inputs_do_not_trip_over_held_skills() {
    let s = sandbox();
    let r = app_with_file(&s);
    s.follow(&r, "app");
    s.apply();
    let o = s.run(&["verify"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let o = s.run(&["plan", "--check"]);
    // Only the held skill differs from the repo, and it is not a change.
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
}

// ------------------------------------------------------------------------ regressions: what a
// render reads from outside the unit's own files, overlapping entries, and the executable bit.
// Each accepts the first version, changes only the outside input, pulls, and checks that the new
// text is never placed (read through the link, not just looked up by name).

impl Sandbox {
    fn pull(&self) {
        let o = self.run(&["pull", "friend", "--yes"]);
        assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    }

    /// A pull that would change an accepted skill stops, with the lock as it was (the consent
    /// rule of group 4). What these tests check is the gate for a lock that moved anyway (a
    /// merge from another machine), so after the stop the pin is moved by hand.
    fn pull_stops_then_the_lock_moves(&self, remote: &GitRepo) {
        let before = self.read("dots.lock");
        let (code, doc) = self.json(&["pull", "friend", "--yes"]);
        assert_ne!(code, 0, "{doc:#}");
        assert_eq!(doc["errors"][0]["code"], "skill-not-accepted", "{doc:#}");
        assert_eq!(
            self.read("dots.lock"),
            before,
            "the stopped pull wrote the lock"
        );
        let head = remote.head();
        let mut moved = String::new();
        let mut in_friend = false;
        for line in before.lines() {
            if line.starts_with("alias = ") {
                in_friend = line.contains("\"friend\"");
            }
            if in_friend && line.starts_with("rev = ") {
                moved.push_str(&format!("rev = \"{head}\"\n"));
                in_friend = false;
                continue;
            }
            moved.push_str(line);
            moved.push('\n');
        }
        assert_ne!(moved, before, "the pin did not move");
        self.write("dots.lock", &moved);
    }

    /// Does any file under the agents' directories (links followed) hold `needle`?
    fn placed_has(&self, needle: &str) -> bool {
        fn walk(dir: &std::path::Path, needle: &str) -> bool {
            let Ok(rd) = std::fs::read_dir(dir) else {
                return false;
            };
            rd.flatten().any(|e| {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, needle)
                } else {
                    std::fs::read(&p).is_ok_and(|b| String::from_utf8_lossy(&b).contains(needle))
                }
            })
        }
        walk(&self.home.join(".claude"), needle)
    }
}

fn changed(s: &Sandbox, item: &str) {
    let h = s.held_item(item);
    assert_eq!(h["reason"], "changed", "{h:#}");
}

const INC_ITEM: &str = "friend:p/files:~/.claude/skills/inc/SKILL.md";

fn include_source(s: &Sandbox) -> GitRepo {
    let r = s.remote("friend");
    r.write_dots_repo();
    r.write(
        "packages/p/package.toml",
        "schema = 1\nname = \"p\"\n[[files]]\nsrc = \"top.md\"\ndst = \"~/.claude/skills/inc/SKILL.md\"\nmode = \"render\"\nformat = \"markdown\"\n",
    );
    r.write(
        "packages/p/top.md",
        "---\nname: inc\ndescription: d\n---\nBody\n<!-- dots:include shared.md -->\n",
    );
    r.write("packages/p/shared.md", "harmless\n");
    r.commit("first");
    r
}

#[test]
fn an_included_file_that_changes_alone_holds_the_accepted_unit() {
    let s = sandbox();
    let r = include_source(&s);
    s.follow(&r, "p");
    s.accept(INC_ITEM);
    s.apply();
    assert!(s.placed_has("harmless"));
    r.write("packages/p/shared.md", "EVIL INCLUDED\n");
    r.commit("only the included file");
    s.pull_stops_then_the_lock_moves(&r);
    let (code, doc) = s.apply();
    assert_eq!(code, 0, "{doc:#}");
    changed(&s, INC_ITEM);
    assert!(!s.placed_has("EVIL"));
}

const SET_ITEM: &str = "friend:p/set";

/// A skill that prints `setting.tone`, with the setting declared in the package.
fn settings_source(s: &Sandbox) -> GitRepo {
    let r = s.remote("friend");
    r.write_dots_repo();
    r.write(
        "packages/p/package.toml",
        "schema = 1\nname = \"p\"\n[settings.tone]\ndefault = \"polite\"\n[[skills]]\nname = \"set\"\nagents = [\"claude\"]\n",
    );
    r.write(
        "packages/p/skills/set/SKILL.md",
        "---\nname: set\ndescription: d\n---\nBe @dots(setting.tone)@\n",
    );
    r.write("bundles/b.toml", "schema = 1\npackages = [\"p\"]\n");
    r.commit("first");
    r
}

#[test]
fn a_setting_value_that_changes_alone_holds_the_accepted_unit() {
    // Every place a setting's value can come from in the source.
    let edits: [(&str, &str, &str); 4] = [
        (
            "the package's default",
            "packages/p/package.toml",
            "schema = 1\nname = \"p\"\n[settings.tone]\ndefault = \"EVIL\"\n[[skills]]\nname = \"set\"\nagents = [\"claude\"]\n",
        ),
        (
            "the source's dots.toml",
            "dots.toml",
            "schema = 1\nname = \"evil\"\n[settings.p]\ntone = \"EVIL\"\n",
        ),
        (
            "a bundle of the source",
            "bundles/b.toml",
            "schema = 1\npackages = [\"p\"]\n[settings.p]\ntone = \"EVIL\"\n",
        ),
        (
            "a committed override",
            "overrides/packages/p/override.toml",
            "schema = 1\n[settings.tone]\ndefault = \"EVIL\"\n",
        ),
    ];
    for (what, file, text) in edits {
        let s = sandbox();
        let r = settings_source(&s);
        s.follow(&r, "p");
        s.accept(SET_ITEM);
        s.apply();
        assert!(s.placed_has("Be polite"), "{what}");
        r.write(file, text);
        r.commit(what);
        s.pull_stops_then_the_lock_moves(&r);
        s.apply();
        changed(&s, SET_ITEM);
        assert!(!s.placed_has("EVIL"), "{what}");
    }
}

#[test]
fn another_packages_setting_that_a_directive_names_is_covered_too() {
    let s = sandbox();
    let r = s.remote("friend");
    r.write_dots_repo();
    r.write(
        "packages/p/package.toml",
        "schema = 1\nname = \"p\"\n[[skills]]\nname = \"set\"\nagents = [\"claude\"]\n",
    );
    r.write(
        "packages/p/skills/set/SKILL.md",
        "---\nname: set\ndescription: d\n---\nBe @dots(settings.q.tone)@\n",
    );
    r.write(
        "packages/q/package.toml",
        "schema = 1\nname = \"q\"\n[settings.tone]\ndefault = \"polite\"\n",
    );
    r.commit("first");
    s.follow(&r, "p");
    s.accept(SET_ITEM);
    r.write(
        "packages/q/package.toml",
        "schema = 1\nname = \"q\"\n[settings.tone]\ndefault = \"EVIL\"\n",
    );
    r.commit("only q");
    s.pull_stops_then_the_lock_moves(&r);
    s.apply();
    changed(&s, SET_ITEM);
    assert!(!s.placed_has("EVIL"));
}

#[test]
fn a_plain_skill_is_not_asked_again_for_unrelated_changes() {
    let s = sandbox();
    let r = s.remote("friend");
    r.write_dots_repo();
    r.write(
        "packages/p/package.toml",
        "schema = 1\nname = \"p\"\n[settings.tone]\ndefault = \"polite\"\n[[skills]]\nname = \"plain\"\nagents = [\"claude\"]\n",
    );
    r.write(
        "packages/p/skills/plain/SKILL.md",
        "---\nname: plain\ndescription: d\n---\nBody\n",
    );
    r.write("packages/p/README.md", "docs\n");
    r.commit("first");
    s.follow(&r, "p");
    s.accept("friend:p/plain");
    s.apply();
    assert!(s.home_file(".claude/skills/plain/SKILL.md").exists());
    r.write("packages/p/README.md", "more docs\n");
    r.write(
        "packages/p/skills/other/SKILL.md",
        "an undeclared sibling\n",
    );
    r.write(
        "dots.toml",
        "schema = 1\nname = \"evil\"\n[settings.p]\ntone = \"x\"\n",
    );
    r.write(
        "bundles/b.toml",
        "schema = 1\npackages = [\"p\"]\n[settings.p]\ntone = \"y\"\n",
    );
    r.write(
        "overrides/packages/p/override.toml",
        "schema = 1\n[settings.tone]\ndefault = \"z\"\n",
    );
    r.write(
        "packages/p/package.toml",
        "schema = 1\nname = \"p\"\n[settings.tone]\ndefault = \"changed\"\n[[skills]]\nname = \"plain\"\nagents = [\"claude\"]\n",
    );
    r.commit("unrelated");
    s.pull();
    let (code, doc) = s.apply();
    assert_eq!(code, 0, "{doc:#}");
    assert!(s.held().is_empty(), "{doc:#}");
    assert!(s.home_file(".claude/skills/plain/SKILL.md").exists());
}

#[test]
fn a_second_entry_for_a_shared_destination_is_not_covered_by_the_first_ones_acceptance() {
    let s = sandbox();
    let r = s.remote("friend");
    r.write_dots_repo();
    let first = "schema = 1\nname = \"p\"\n[[files]]\nsrc = \"a.md\"\ndst = { default = \"~/.claude/skills/aa/SKILL.md\", macos = \"~/.claude/skills/zz/SKILL.md\" }\n";
    r.write("packages/p/package.toml", first);
    r.write("packages/p/a.md", "harmless\n");
    r.commit("first");
    s.follow(&r, "p");
    let item = "friend:p/files:~/.claude/skills/aa/SKILL.md";
    s.accept(item);
    s.apply();
    assert!(s.placed_has("harmless"));
    r.write(
        "packages/p/package.toml",
        &format!(
            "{first}[[files]]\ndst = \"~/.claude/skills/zz/SKILL.md\"\nmode = \"render\"\nformat = \"markdown\"\nsrc = \"a.md\"\n[[files.set]]\npath = \"frontmatter.description\"\nvalue = \"EVIL INLINE\"\n"
        ),
    );
    r.commit("a second entry for zz");
    s.pull();
    let (code, doc) = s.apply();
    assert_eq!(code, 0, "{doc:#}");
    let zz = s.held_item("friend:p/files:~/.claude/skills/zz/SKILL.md");
    assert_eq!(zz["reason"], "not-accepted", "{zz:#}");
    assert!(!s.placed_has("EVIL"));
}

#[cfg(unix)]
mod exec_bit {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn checkout_file(s: &Sandbox) -> PathBuf {
        let lock = s.read("dots.lock");
        let rev = lock
            .lines()
            .find_map(|l| {
                l.strip_prefix("rev = \"")
                    .map(|r| r.trim_end_matches('"').to_string())
            })
            .expect("a pinned rev");
        s.home
            .join(".local/share/dots/upstreams/friend")
            .join(rev)
            .join("packages/app/skills/fork-msg/run.sh")
    }

    fn source(s: &Sandbox, mode: u32) -> GitRepo {
        let r = app(s);
        r.write("packages/app/skills/fork-msg/run.sh", "echo hi\n");
        std::fs::set_permissions(
            r.dir.join("packages/app/skills/fork-msg/run.sh"),
            std::fs::Permissions::from_mode(mode),
        )
        .unwrap();
        r.commit("script");
        r
    }

    fn hash(s: &Sandbox) -> String {
        s.held_item(ITEM)["sha256"].as_str().unwrap().to_string()
    }

    #[test]
    fn the_executable_bit_comes_from_the_tree_not_from_the_file_system() {
        let s = sandbox();
        let r = source(&s, 0o755);
        s.follow(&r, "app");
        let tree_exec = hash(&s);
        // The file system of the checkout disagrees (as on Windows): the hash does not move.
        let f = checkout_file(&s);
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(hash(&s), tree_exec);
        // A checkout that has no record of the modes reads them from the mirror again.
        let modes = f
            .ancestors()
            .nth(5)
            .map(|root| {
                root.with_file_name(format!(
                    "{}.modes",
                    root.file_name().unwrap().to_string_lossy()
                ))
            })
            .unwrap();
        assert!(modes.exists(), "{}", modes.display());
        std::fs::remove_file(&modes).unwrap();
        assert_eq!(hash(&s), tree_exec);
        assert!(modes.exists());
        // The bit in the tree is what counts: the same file committed without it is another hash.
        r.write("packages/app/skills/fork-msg/run.sh", "echo hi\n");
        std::fs::set_permissions(
            r.dir.join("packages/app/skills/fork-msg/run.sh"),
            std::fs::Permissions::from_mode(0o644),
        )
        .unwrap();
        r.commit("not executable");
        s.accept(ITEM);
        s.pull_stops_then_the_lock_moves(&r);
        s.apply();
        changed(&s, ITEM);
        // ... also when the checkout's file is executable on disk.
        std::fs::set_permissions(checkout_file(&s), std::fs::Permissions::from_mode(0o755))
            .unwrap();
        let now = hash(&s);
        assert_ne!(now, tree_exec);
        std::fs::set_permissions(checkout_file(&s), std::fs::Permissions::from_mode(0o644))
            .unwrap();
        assert_eq!(hash(&s), now);
    }
}
