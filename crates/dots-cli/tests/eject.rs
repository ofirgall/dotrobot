//! Task 2.2 (add-sharing): `dots eject` and `dots uneject`, against local fixture remotes. No
//! network; every run uses a `--home` sandbox.

use std::path::{Path, PathBuf};
use std::process::Command;

use dots_testkit::GitRepo;
use serde_json::Value;

struct Sandbox {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    home: PathBuf,
    repo: PathBuf,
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

    fn exists(&self, rel: &str) -> bool {
        self.repo.join(rel).exists()
    }

    fn write(&self, rel: &str, text: &str) {
        let p = self.repo.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn remote(&self, dir: &str) -> GitRepo {
        GitRepo::init(&self.root.join(dir))
    }

    /// Accept every held skill, as `dots skill accept` will: a `[[skill]]` row with the hash
    /// `plan --json` reports for it. (A followed skill is held until its content is accepted.)
    fn accept_held_skills(&self) {
        let (_, doc) = self.json(&["plan"]);
        let mut lock = self.read("dots.lock");
        for h in doc["data"]["held_skills"].as_array().unwrap_or(&vec![]) {
            lock.push_str(&format!(
                "\n[[skill]]\nitem = \"{}\"\nsha256 = \"{}\"\nrev = \"x\"\n",
                h["item"].as_str().unwrap(),
                h["sha256"].as_str().unwrap()
            ));
        }
        self.write("dots.lock", &lock);
    }

    fn git(&self, args: &[&str]) -> String {
        let o = Command::new("git")
            .arg("-C")
            .arg(&self.repo)
            .args(args)
            .output()
            .unwrap();
        String::from_utf8_lossy(&o.stdout).into_owned()
    }
}

fn validate(command: &str, doc: &Value) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../schemas/dots-{command}.schema.json"));
    let schema: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    if let Err(e) = jsonschema::validator_for(&schema).unwrap().validate(doc) {
        panic!("violates schema: {e}\n{doc:#}");
    }
}

fn codes(doc: &Value) -> Vec<String> {
    doc["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["code"].as_str().unwrap().to_string())
        .collect()
}

const GHOSTTY: &str = "schema = 1\nname = \"ghostty\"\ndescription = \"Terminal\"\n\n[[files]]\ndst = \"~/.config/ghostty/config\"\nsrc = \"config\"\nmode = \"link\"\n";

fn friend(s: &Sandbox) -> GitRepo {
    let r = s.remote("friend");
    r.write_dots_repo();
    r.write("packages/ghostty/package.toml", GHOSTTY);
    r.write("packages/ghostty/config", "font-size = 13\n");
    r.commit("first");
    r
}

fn path_of(r: &GitRepo) -> String {
    dots_core::paths::slashed(&r.dir)
}

fn eject(s: &Sandbox, args: &[&str]) -> (i32, Value) {
    let mut a = vec!["eject"];
    a.extend_from_slice(args);
    let (code, doc) = s.json(&a);
    validate("eject", &doc);
    (code, doc)
}

fn uneject(s: &Sandbox, args: &[&str]) -> (i32, Value) {
    let mut a = vec!["uneject"];
    a.extend_from_slice(args);
    let (code, doc) = s.json(&a);
    validate("uneject", &doc);
    (code, doc)
}

/// `ghostty` followed, with a repo override that changes the description and the link mode.
fn followed_with_override(s: &Sandbox) -> GitRepo {
    let r = friend(s);
    let o = s.run(&["add", "pkg", &format!("{}:ghostty", path_of(&r)), "--yes"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    s.write(
        "overrides/packages/ghostty/override.toml",
        "schema = 1\ndescription = \"My terminal\"\n[files.\"~/.config/ghostty/config\"]\nmode = \"copy\"\n",
    );
    assert_eq!(s.run(&["lint"]).code, 0);
    r
}

fn description(s: &Sandbox, pkg: &str) -> String {
    let o = s.run(&["show", &format!("pkg:{pkg}"), "--effective", "--json"]);
    let doc: Value = serde_json::from_str(&o.stdout).unwrap();
    doc.to_string()
}

#[test]
fn eject_a_followed_package_folds_the_override_and_keeps_the_files() {
    let s = sandbox();
    let r = followed_with_override(&s);
    let pin = r.head();
    let before = description(&s, "ghostty");
    assert!(before.contains("My terminal"), "{before}");

    let (code, doc) = eject(&s, &["pkg:ghostty"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(doc["data"]["applied"], true);
    assert_eq!(doc["data"]["item"]["address"], "pkg:ghostty");
    assert_eq!(doc["data"]["source"]["rev"], pin.as_str());

    // The effective definition is local, with its files and an origin.
    let pkg = s.read("packages/flat/ghostty/package.toml");
    assert!(pkg.contains("description = \"My terminal\""), "{pkg}");
    assert!(pkg.contains("mode = \"copy\""), "{pkg}");
    assert!(pkg.contains("[origin]"), "{pkg}");
    assert!(pkg.contains(&format!("rev = \"{pin}\"")), "{pkg}");
    assert_eq!(s.read("packages/flat/ghostty/config"), "font-size = 13\n");
    // No longer imported; the folded override is gone.
    assert!(
        s.read("dots.toml").contains("ejected"),
        "{}",
        s.read("dots.toml")
    );
    assert!(s.read("dots.toml").contains("pkg:ghostty"));
    assert!(
        !s.read("dots.lock").contains("friend:pkg:ghostty"),
        "{}",
        s.read("dots.lock")
    );
    assert!(!s.exists("overrides/packages/ghostty/override.toml"));
    // It still resolves, and to the same thing.
    assert_eq!(s.run(&["lint"]).code, 0);
    let after = description(&s, "ghostty");
    assert!(after.contains("My terminal"), "{after}");
    let why = s.run(&["why", "ghostty"]);
    assert_eq!(why.code, 0, "{}{}", why.stdout, why.stderr);
    assert!(!why.stdout.contains("followed"), "{}", why.stdout);
    // `sources` lists it as a copy now.
    let (c, src) = s.json(&["sources"]);
    assert_eq!(c, 0);
    assert_eq!(src["data"]["copies"][0]["name"], "ghostty", "{src:#}");
}

#[test]
fn eject_folds_frontmatter_edits_of_two_layers_without_labels() {
    let s = sandbox();
    let r = s.remote("skills");
    r.write_dots_repo();
    r.write(
        "packages/ponytail/package.toml",
        "schema = 1\nname = \"ponytail\"\n[providers.agent-skill]\nsrc = \"skill/\"\nagents = [\"claude\"]\n[providers.agent-skill.frontmatter]\nallowed-tools = { remove = [\"Bash\"] }\n",
    );
    r.write(
        "packages/ponytail/skill/SKILL.md",
        "---\nname: ponytail\ndescription: d\nallowed-tools: Bash Write Read\n---\nbody\n",
    );
    r.commit("first");
    let o = s.run(&["add", "pkg", &format!("{}:ponytail", path_of(&r)), "--yes"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    s.write(
        "overrides/packages/ponytail/override.toml",
        "schema = 1\n[providers.agent-skill.frontmatter]\nallowed-tools = { remove = [\"Write\"] }\n",
    );
    assert_eq!(s.run(&["lint"]).code, 0);
    let shown = description(&s, "ponytail");
    assert!(shown.contains("Bash") && shown.contains("Write"), "{shown}");
    // Ejecting makes the skill the user's own: it has to be accepted first.
    s.accept_held_skills();
    let (code, doc) = eject(&s, &["pkg:ponytail"]);
    assert_eq!(code, 0, "{doc:#}");
    let pkg = s.read("packages/flat/ponytail/package.toml");
    assert!(!pkg.contains("layer"), "{pkg}");
    assert!(pkg.contains("Bash") && pkg.contains("Write"), "{pkg}");
    assert_eq!(s.run(&["lint"]).code, 0);
    std::fs::create_dir_all(s.home.join(".claude")).unwrap();
    let o = s.run(&["apply", "--yes"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let md = std::fs::read_to_string(s.home.join(".claude/skills/ponytail/SKILL.md")).unwrap();
    assert!(md.contains("allowed-tools: Read\n"), "{md}");
    // Back to following: the two edits come back as one override and still mean the same.
    let (code, doc) = uneject(&s, &["pkg:ponytail"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(s.run(&["lint"]).code, 0);
    // Followed again, the skill is held until its content is accepted.
    s.accept_held_skills();
    let o = s.run(&["apply", "--yes"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let md = std::fs::read_to_string(s.home.join(".claude/skills/ponytail/SKILL.md")).unwrap();
    assert!(md.contains("allowed-tools: Read\n"), "{md}");
}

#[test]
fn eject_and_uneject_keep_a_value_and_the_edit_that_follows_it() {
    let s = sandbox();
    let r = s.remote("skills");
    r.write_dots_repo();
    r.write(
        "packages/ponytail/package.toml",
        "schema = 1\nname = \"ponytail\"\n[providers.agent-skill]\nsrc = \"skill/\"\nagents = [\"claude\"]\n[providers.agent-skill.frontmatter]\nallowed-tools = \"Bash Write Read\"\n",
    );
    r.write(
        "packages/ponytail/skill/SKILL.md",
        "---\nname: ponytail\ndescription: d\nallowed-tools: Nope\n---\nbody\n",
    );
    r.commit("first");
    let o = s.run(&["add", "pkg", &format!("{}:ponytail", path_of(&r)), "--yes"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    s.write(
        "overrides/packages/ponytail/override.toml",
        "schema = 1\n[providers.agent-skill.frontmatter]\nallowed-tools = { remove = [\"Write\"] }\n",
    );
    assert_eq!(s.run(&["lint"]).code, 0);
    // Ejecting makes the skill the user's own: it has to be accepted first.
    s.accept_held_skills();
    let (code, doc) = eject(&s, &["pkg:ponytail"]);
    assert_eq!(code, 0, "{doc:#}");
    let pkg = s.read("packages/flat/ponytail/package.toml");
    assert!(!pkg.contains("layer"), "{pkg}");
    assert!(pkg.contains("set = ") && pkg.contains("Write"), "{pkg}");
    assert_eq!(s.run(&["lint"]).code, 0);
    std::fs::create_dir_all(s.home.join(".claude")).unwrap();
    let skill_md = s.home.join(".claude/skills/ponytail/SKILL.md");
    let o = s.run(&["apply", "--yes"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let md = std::fs::read_to_string(&skill_md).unwrap();
    assert!(md.contains("allowed-tools: Bash Read\n"), "{md}");
    let (code, doc) = uneject(&s, &["pkg:ponytail"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(s.run(&["lint"]).code, 0);
    // Followed again, the skill is held until its content is accepted.
    s.accept_held_skills();
    let o = s.run(&["apply", "--yes"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let md = std::fs::read_to_string(&skill_md).unwrap();
    assert!(md.contains("allowed-tools: Bash Read\n"), "{md}");
}

#[test]
fn eject_dry_run_writes_nothing() {
    let s = sandbox();
    followed_with_override(&s);
    let (toml, lock) = (s.read("dots.toml"), s.read("dots.lock"));
    let (code, doc) = eject(&s, &["pkg:ghostty", "--dry-run"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(doc["data"]["applied"], false);
    assert_eq!(doc["data"]["dry_run"], true);
    assert!(
        doc["data"]["written"]
            .to_string()
            .contains("packages/flat/ghostty/config")
    );
    assert!(!s.exists("packages/flat/ghostty"));
    assert!(s.exists("overrides/packages/ghostty/override.toml"));
    assert_eq!((s.read("dots.toml"), s.read("dots.lock")), (toml, lock));
}

#[test]
fn eject_by_alias_address_and_bare_name() {
    let s = sandbox();
    let r = friend(&s);
    s.run(&["add", "pkg", &format!("{}:ghostty", path_of(&r)), "--yes"]);
    let (code, doc) = eject(&s, &["friend:ghostty"]);
    assert_eq!(code, 0, "{doc:#}");
    assert!(s.exists("packages/flat/ghostty/package.toml"));
    // Nothing was overridden: the source's file is copied as it is.
    assert_eq!(doc["data"]["regenerated"], false);
}

#[test]
fn eject_a_bundle_keeps_its_members_followed() {
    let s = sandbox();
    let r = friend(&s);
    r.write(
        "bundles/cli.toml",
        "schema = 1\ndescription = \"CLI\"\npackages = [\"ghostty\"]\n",
    );
    r.commit("bundle");
    let o = s.run(&["add", "bundle", &format!("{}:cli", path_of(&r)), "--yes"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let (code, doc) = eject(&s, &["bundle:cli"]);
    assert_eq!(code, 0, "{doc:#}");
    let b = s.read("bundles/flat/cli.toml");
    assert!(b.contains("[origin]") && b.contains("ghostty"), "{b}");
    assert_eq!(s.run(&["lint"]).code, 0);
    // The member is still supplied by the source.
    assert!(!s.exists("packages/flat/ghostty"));
    let why = s.run(&["why", "ghostty"]);
    assert_eq!(why.code, 0, "{}{}", why.stdout, why.stderr);
}

#[test]
fn eject_refuses_what_is_not_followed() {
    let s = sandbox();
    let r = friend(&s);
    s.run(&["add", "pkg", &format!("{}:ghostty", path_of(&r)), "--yes"]);
    s.write(
        "packages/mine/package.toml",
        "schema = 1\nname = \"mine\"\ndescription = \"x\"\n",
    );
    let (code, doc) = eject(&s, &["pkg:mine"]);
    assert_ne!(code, 0);
    assert_eq!(codes(&doc), ["eject-not-followed"]);
    let (_, doc) = eject(&s, &["pkg:nothing"]);
    assert_eq!(codes(&doc), ["eject-target-unknown"]);
    // Twice: the second finds a copy.
    assert_eq!(eject(&s, &["pkg:ghostty"]).0, 0);
    let (_, doc) = eject(&s, &["pkg:ghostty"]);
    assert_eq!(codes(&doc), ["eject-not-followed"]);
}

#[test]
fn an_ejected_copy_takes_upstream_changes_through_pull() {
    let s = sandbox();
    let r = followed_with_override(&s);
    assert_eq!(eject(&s, &["pkg:ghostty"]).0, 0);
    r.write("packages/ghostty/config", "font-size = 14\n");
    r.commit("bigger");
    let o = s.run(&["pull", "ghostty", "--yes"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    assert_eq!(s.read("packages/flat/ghostty/config"), "font-size = 14\n");
    // The local edit survived the merge.
    assert!(
        s.read("packages/flat/ghostty/package.toml")
            .contains("My terminal")
    );
}

#[test]
fn eject_commit_makes_one_commit_with_trailers() {
    let s = sandbox();
    let r = followed_with_override(&s);
    s.git(&["add", "-A"]);
    s.git(&[
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@t",
        "commit",
        "-qm",
        "base",
    ]);
    let (code, doc) = eject(&s, &["pkg:ghostty", "--commit"]);
    assert_eq!(code, 0, "{doc:#}");
    assert!(doc["data"]["commit"].is_string(), "{doc:#}");
    let msg = s.git(&["log", "-1", "--format=%B"]);
    assert!(msg.contains("Dots-Op: eject"), "{msg}");
    assert!(
        msg.contains(&format!("Dots-Origin: {}@{}", path_of(&r), &r.head()[..12])),
        "{msg}"
    );
    assert_eq!(s.git(&["status", "--porcelain"]).trim(), "");
}

// ----------------------------------------------------------------- uneject

#[test]
fn uneject_after_eject_goes_back_to_following_with_the_edits_as_an_override() {
    let s = sandbox();
    let r = followed_with_override(&s);
    assert_eq!(eject(&s, &["pkg:ghostty"]).0, 0);
    let (code, doc) = uneject(&s, &["pkg:ghostty"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(doc["data"]["applied"], true);
    assert!(!s.exists("packages/flat/ghostty"));
    assert!(
        !s.read("dots.toml").contains("ejected"),
        "{}",
        s.read("dots.toml")
    );
    assert!(s.read("dots.lock").contains("friend:pkg:ghostty"));
    let ov = s.read("overrides/packages/ghostty/override.toml");
    assert!(ov.contains("description = \"My terminal\""), "{ov}");
    assert!(ov.contains("copy"), "{ov}");
    assert_eq!(s.run(&["lint"]).code, 0);
    let again = description(&s, "ghostty");
    assert!(again.contains("My terminal"), "{again}");
    // Followed again: a pull moves it.
    r.write("packages/ghostty/config", "font-size = 15\n");
    r.commit("bigger");
    let o = s.run(&["pull", "friend", "--yes"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
}

#[test]
fn uneject_with_a_hand_edited_linked_file_refuses_and_shows_the_edit() {
    let s = sandbox();
    followed_with_override(&s);
    assert_eq!(eject(&s, &["pkg:ghostty"]).0, 0);
    s.write("packages/flat/ghostty/config", "font-size = 99\n");
    let toml = s.read("dots.toml");
    let (code, doc) = uneject(&s, &["pkg:ghostty"]);
    assert_ne!(code, 0);
    assert_eq!(codes(&doc), ["uneject-not-expressible"], "{doc:#}");
    let e = &doc["data"]["unexpressible"][0];
    assert_eq!(e["file"], "packages/flat/ghostty/config");
    assert_eq!(e["kind"], "changed");
    let diff = e["diff"].to_string();
    assert!(
        diff.contains("+font-size = 99") && diff.contains("-font-size = 13"),
        "{diff}"
    );
    // Nothing moved.
    assert!(s.exists("packages/flat/ghostty/package.toml"));
    assert_eq!(s.read("packages/flat/ghostty/config"), "font-size = 99\n");
    assert_eq!(s.read("dots.toml"), toml);
    // Plain output shows the edit too.
    let o = s.run(&["uneject", "pkg:ghostty"]);
    assert!(
        o.stderr.contains("packages/flat/ghostty/config"),
        "{}",
        o.stderr
    );
}

#[test]
fn uneject_a_plain_copy_creates_the_entry_and_expresses_setting_edits() {
    let s = sandbox();
    let r = friend(&s);
    let o = s.run(&[
        "add",
        "pkg",
        &format!("{}:ghostty", path_of(&r)),
        "--copy",
        "--yes",
    ]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    // A definition edit: a changed description and an added requirement.
    let p = s.read("packages/flat/ghostty/package.toml");
    s.write(
        "packages/flat/ghostty/package.toml",
        &p.replace(
            "description = \"Terminal\"",
            "description = \"Mine\"\nrequires = [\"fd\"]",
        ),
    );
    s.write("packages/fd/package.toml", "schema = 1\nname = \"fd\"\n");
    let (code, doc) = uneject(&s, &["pkg:ghostty", "--dry-run"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(doc["data"]["source"]["new_entry"], true);
    assert!(s.exists("packages/flat/ghostty"), "dry run keeps the copy");
    let (code, doc) = uneject(&s, &["pkg:ghostty"]);
    assert_eq!(code, 0, "{doc:#}");
    assert!(!s.exists("packages/flat/ghostty"));
    assert!(s.read("dots.toml").contains("[[upstream]]"));
    assert!(s.read("dots.toml").contains("pkg:ghostty"));
    let ov = s.read("overrides/packages/ghostty/override.toml");
    assert!(ov.contains("Mine") && ov.contains("fd"), "{ov}");
    assert_eq!(s.run(&["lint"]).code, 0);
    assert!(description(&s, "ghostty").contains("Mine"));
}

#[test]
fn uneject_refuses_an_item_that_is_not_a_copy() {
    let s = sandbox();
    s.write(
        "packages/mine/package.toml",
        "schema = 1\nname = \"mine\"\ndescription = \"x\"\n",
    );
    let (code, doc) = uneject(&s, &["pkg:mine"]);
    assert_ne!(code, 0);
    assert_eq!(codes(&doc), ["uneject-not-a-copy"]);
    let (_, doc) = uneject(&s, &["pkg:nope"]);
    assert_eq!(codes(&doc), ["uneject-target-unknown"]);
}
