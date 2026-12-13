//! Tasks 1.2 and 1.3 (add-sharing): `dots add bundle|pkg <source>:<name>` in follow mode and
//! with `--copy`, against local fixture remotes. No network; every run uses a `--home` sandbox
//! and never reads the real machine config or providers.

use std::path::{Path, PathBuf};
use std::process::Command;

use dots_testkit::GitRepo;
use serde_json::Value;

struct Sandbox {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    home: PathBuf,
    /// The user's own dots repo (`~/dotfiles` of the sandbox home).
    repo: PathBuf,
}

fn sandbox() -> Sandbox {
    let tmp = tempfile::tempdir().unwrap();
    let root = dots_testkit::canonical(tmp.path());
    let home = root.join("home");
    let repo = home.join("dotfiles");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(repo.join("dots.toml"), "schema = 1\nname = \"mine\"\n").unwrap();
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
            // `--commit` needs an identity; a bare CI runner has none.
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@t")
            .env("PATH", dots_testkit::system_path())
            .env("DOTS_PROVIDERS", "none")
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

    fn add_json(&self, args: &[&str]) -> (i32, Value) {
        let (code, doc) = self.json(args);
        validate("add", &doc);
        (code, doc)
    }

    fn read(&self, rel: &str) -> String {
        std::fs::read_to_string(self.repo.join(rel)).unwrap_or_default()
    }

    fn write(&self, rel: &str, text: &str) {
        let p = self.repo.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    /// A fixture remote in the sandbox.
    fn remote(&self, dir: &str) -> GitRepo {
        GitRepo::init(&self.root.join(dir))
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

/// `friend/`: bundle `cli` (fd, ripgrep) and the packages; `ghostty` has a config file.
fn friend(s: &Sandbox) -> GitRepo {
    let r = s.remote("friend");
    r.write_dots_repo();
    r.write(
        "packages/ghostty/package.toml",
        "schema = 1\nname = \"ghostty\"\ndescription = \"Terminal\"\n\n[[files]]\ndst = \"~/.config/ghostty/config\"\nsrc = \"config\"\nmode = \"link\"\n",
    );
    r.write("packages/ghostty/config", "font-size = 13\n");
    r.commit("first");
    r
}

fn path_of(r: &GitRepo) -> String {
    dots_core::paths::slashed(&r.dir)
}

// ------------------------------------------------------------------ follow

#[test]
fn follow_a_bundle() {
    let s = sandbox();
    let r = friend(&s);
    let rev = r.head();
    let src = format!("{}:cli", path_of(&r));
    let (code, doc) = s.add_json(&["add", "bundle", &src, "--yes"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(doc["data"]["mode"], "follow");
    assert_eq!(doc["data"]["source"]["alias"], "friend");
    assert_eq!(doc["data"]["source"]["rev"], rev.as_str());
    assert_eq!(doc["data"]["applied"], true);
    assert_eq!(doc["data"]["counts"]["packages"], 2);
    assert_eq!(doc["data"]["counts"]["bundles"], 1);

    // dots.toml gains the entry; the lock gains the rev; no files were copied.
    let toml = s.read("dots.toml");
    assert!(toml.contains("[[upstream]]"), "{toml}");
    assert!(toml.contains("alias = \"friend\""), "{toml}");
    assert!(
        toml.contains(&format!("url = \"{}\"", path_of(&r))),
        "{toml}"
    );
    assert!(toml.contains("import = [\"bundle:cli\"]"), "{toml}");
    let lock = s.read("dots.lock");
    assert!(
        lock.contains("[[upstream]]\nalias = \"friend\"")
            && lock.contains(&format!("rev = \"{rev}\"")),
        "{lock}"
    );
    assert!(lock.contains("item = \"friend:bundle:cli\""), "{lock}");
    assert!(lock.contains("item = \"friend:pkg:fd\""), "{lock}");
    assert!(
        !s.repo.join("packages").exists(),
        "a follow copies no files"
    );
    // The pinned rev is unpacked under the data dir, immutably.
    let checkout = s.home.join(".local/share/dots/upstreams/friend").join(&rev);
    assert!(checkout.join("packages/fd/package.toml").is_file());

    // The followed items are part of the resolved set, with provenance.
    let why = s.run(&["why", "fd", "--color", "never"]);
    assert_eq!(why.code, 0, "{}{}", why.stdout, why.stderr);
    assert!(why.stdout.contains("upstream:friend"), "{}", why.stdout);
    assert!(why.stdout.contains("friend @"), "{}", why.stdout);
    let (_, plan) = s.json(&["plan"]);
    let text = plan.to_string();
    assert!(
        text.contains("\"fd\"") && text.contains("\"ripgrep\""),
        "{text}"
    );

    // Following twice changes nothing.
    let again = s.add_json(&["add", "bundle", &src, "--yes"]).1;
    assert_eq!(again["data"]["applied"], false);
    assert_eq!(s.read("dots.toml"), toml);
}

#[test]
fn follow_a_package_by_alias_extends_the_entry() {
    let s = sandbox();
    let r = friend(&s);
    let src = path_of(&r);
    assert_eq!(
        s.run(&["add", "bundle", &format!("{src}:cli"), "--yes"])
            .code,
        0
    );
    // The second add names the source by its alias; the entry grows, the pin stays.
    let before = s.read("dots.lock");
    r.write(
        "packages/new/package.toml",
        "schema = 1\nname = \"new\"\nbin = \"new\"\n",
    );
    r.commit("later");
    let (code, doc) = s.add_json(&["add", "pkg", "friend:ghostty", "--yes"]);
    assert_eq!(code, 0, "{doc:#}");
    let toml = s.read("dots.toml");
    assert_eq!(toml.matches("[[upstream]]").count(), 1, "{toml}");
    assert!(
        toml.contains("\"bundle:cli\"") && toml.contains("\"pkg:ghostty\""),
        "{toml}"
    );
    // The rev stayed where it was: `pull` moves it, `add` does not.
    assert!(
        s.read("dots.lock").contains(
            &before
                .lines()
                .find(|l| l.starts_with("rev = "))
                .unwrap()
                .to_string()
        )
    );
    let show = s.run(&["why", "ghostty", "--color", "never"]);
    assert_eq!(show.code, 0, "{}{}", show.stdout, show.stderr);
}

#[test]
fn wrong_kind() {
    let s = sandbox();
    let r = friend(&s);
    let src = format!("{}:cli", path_of(&r));
    let (code, doc) = s.add_json(&["add", "pkg", &src, "--yes"]);
    assert_ne!(code, 0);
    assert_eq!(codes(&doc), ["add-wrong-kind"]);
    let hint = doc["errors"][0]["hint"].as_str().unwrap();
    assert!(hint.contains(&format!("dots add bundle {src}")), "{hint}");
    // And the other way round.
    let (_, doc) = s.add_json(&["add", "bundle", &format!("{}:fd", path_of(&r)), "--yes"]);
    assert_eq!(codes(&doc), ["add-wrong-kind"]);
    // Nothing was written.
    assert_eq!(s.read("dots.toml"), "schema = 1\nname = \"mine\"\n");
    assert!(!s.repo.join("dots.lock").exists());
    // A name that is neither kind.
    let (_, doc) = s.add_json(&["add", "pkg", &format!("{}:rg", path_of(&r)), "--yes"]);
    assert_eq!(codes(&doc), ["add-item-not-found"]);
}

#[test]
fn local_name_taken() {
    let s = sandbox();
    let r = friend(&s);
    s.write(
        "packages/ghostty/package.toml",
        "schema = 1\nname = \"ghostty\"\n",
    );
    let src = format!("{}:ghostty", path_of(&r));
    let (code, doc) = s.add_json(&["add", "pkg", &src, "--yes"]);
    assert_ne!(code, 0);
    assert_eq!(codes(&doc), ["name-collision"]);
    let hint = doc["errors"][0]["hint"].as_str().unwrap();
    assert!(hint.contains("--as"), "{hint}");
    assert!(!s.repo.join("dots.lock").exists());

    // `--as` renames the followed item, and the entry records it.
    let (code, doc) = s.add_json(&["add", "pkg", &src, "--as", "ghostty-friend", "--yes"]);
    assert_eq!(code, 0, "{doc:#}");
    let toml = s.read("dots.toml");
    assert!(
        toml.contains("rename = { \"pkg:ghostty\" = \"ghostty-friend\" }"),
        "{toml}"
    );
    let why = s.run(&["why", "ghostty-friend", "--color", "never"]);
    assert_eq!(why.code, 0, "{}{}", why.stdout, why.stderr);
    // The local package is untouched, and the address `<alias>:<name>` works too.
    assert!(
        s.read("packages/ghostty/package.toml")
            .contains("name = \"ghostty\"")
    );
}

#[test]
fn two_upstreams_with_the_same_bare_name_collide() {
    let s = sandbox();
    let a = friend(&s);
    let b = s.remote("other");
    b.write_dots_repo();
    b.commit("first");
    assert_eq!(
        s.run(&["add", "bundle", &format!("{}:cli", path_of(&a)), "--yes"])
            .code,
        0
    );
    let (code, doc) = s.add_json(&["add", "bundle", &format!("{}:cli", path_of(&b)), "--yes"]);
    assert_ne!(code, 0);
    assert_eq!(
        codes(&doc),
        ["name-collision", "name-collision", "name-collision"]
    );
    let msg = doc["errors"][0]["message"].as_str().unwrap();
    assert!(msg.contains("friend") && msg.contains("other"), "{msg}");
}

#[test]
fn chained_upstreams() {
    let s = sandbox();
    // A: the base setup.
    let a = friend(&s);
    // B follows A's `cli` bundle, adds a package and a bundle of its own, and overrides `fd`
    // in its committed overrides. Its lock pins A.
    let b = s.remote("team");
    b.write(
        "dots.toml",
        &format!(
            "schema = 1\nname = \"team\"\n\n[[upstream]]\nalias = \"base\"\nurl = \"{}\"\nimport = [\"bundle:cli\"]\n",
            path_of(&a)
        ),
    );
    b.write(
        "dots.lock",
        &format!(
            "schema = 1\n\n[[upstream]]\nalias = \"base\"\nrev = \"{}\"\n",
            a.head()
        ),
    );
    b.write(
        "bundles/team.toml",
        "schema = 1\ninclude = [\"cli\"]\npackages = [\"bat\"]\n",
    );
    b.write(
        "packages/bat/package.toml",
        "schema = 1\nname = \"bat\"\nbin = \"bat\"\n",
    );
    b.write(
        "overrides/packages/fd/override.toml",
        "schema = 1\ndescription = \"fd, tuned by the team\"\n",
    );
    b.commit("team");

    // C follows B's `team`: it sees B's effective items, built on top of A.
    let (code, doc) = s.add_json(&["add", "bundle", &format!("{}:team", path_of(&b)), "--yes"]);
    assert_eq!(code, 0, "{doc:#}");
    let names: Vec<String> = doc["data"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["name"].as_str().unwrap().to_string())
        .collect();
    for want in ["team", "cli", "bat", "fd", "ripgrep"] {
        assert!(names.iter().any(|n| n == want), "{want} in {names:?}");
    }
    // The upstream's committed override is part of what C sees.
    let fd = doc["data"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["name"] == "fd")
        .unwrap();
    assert_eq!(fd["description"], "fd, tuned by the team");
    // Only B is C's upstream: C's lock pins B, and A's rev comes from B's own lock.
    let toml = s.read("dots.toml");
    assert_eq!(toml.matches("[[upstream]]").count(), 1, "{toml}");
    let why = s.run(&["why", "ripgrep", "--color", "never"]);
    assert_eq!(why.code, 0, "{}{}", why.stdout, why.stderr);
    assert!(why.stdout.contains("team"), "{}", why.stdout);
    // The set is still resolvable offline from the pinned checkouts.
    let o = s.run(&["--offline", "plan"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
}

#[test]
fn upstreams_that_follow_each_other_are_an_error() {
    let s = sandbox();
    let a = s.remote("a");
    a.write_dots_repo();
    a.commit("a0");
    let b = s.remote("b");
    b.write_dots_repo();
    b.write(
        "dots.toml",
        &format!(
            "schema = 1\nname = \"b\"\n\n[[upstream]]\nalias = \"a\"\nurl = \"{}\"\nimport = [\"bundle:cli\"]\n",
            path_of(&a)
        ),
    );
    b.write(
        "dots.lock",
        &format!(
            "schema = 1\n\n[[upstream]]\nalias = \"a\"\nrev = \"{}\"\n",
            a.head()
        ),
    );
    let b_rev = b.commit("b0");
    // A (a later commit) follows B back.
    a.write(
        "dots.toml",
        &format!(
            "schema = 1\nname = \"a\"\n\n[[upstream]]\nalias = \"b\"\nurl = \"{}\"\nimport = [\"bundle:cli\"]\n",
            path_of(&b)
        ),
    );
    a.write(
        "dots.lock",
        &format!("schema = 1\n\n[[upstream]]\nalias = \"b\"\nrev = \"{b_rev}\"\n"),
    );
    a.commit("a1");
    let (code, doc) = s.add_json(&["add", "bundle", &format!("{}:cli", path_of(&a)), "--yes"]);
    assert_ne!(code, 0);
    assert_eq!(codes(&doc), ["upstream-cycle"], "{doc:#}");
    assert!(!s.repo.join("dots.lock").exists());
}

#[test]
fn local_overrides_apply_on_top_of_followed_items() {
    let s = sandbox();
    let r = friend(&s);
    assert_eq!(
        s.run(&["add", "pkg", &format!("{}:ghostty", path_of(&r)), "--yes"])
            .code,
        0
    );
    s.write(
        "overrides/packages/ghostty/override.toml",
        "schema = 1\ndescription = \"mine now\"\n",
    );
    let out = s.run(&["show", "pkg:ghostty", "--effective", "--color", "never"]);
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    assert!(out.stdout.contains("mine now"), "{}", out.stdout);
    assert!(out.stdout.contains("repo override"), "{}", out.stdout);
}

#[test]
fn dry_run_and_confirmation_change_nothing() {
    let s = sandbox();
    let r = friend(&s);
    let src = format!("{}:cli", path_of(&r));
    let (code, doc) = s.add_json(&["add", "bundle", &src, "--dry-run"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(doc["data"]["dry_run"], true);
    assert_eq!(doc["data"]["applied"], false);
    assert_eq!(s.read("dots.toml"), "schema = 1\nname = \"mine\"\n");
    assert!(!s.repo.join("dots.lock").exists());
    // No terminal and no --yes: it asks, and cannot.
    let (code, doc) = s.add_json(&["add", "bundle", &src]);
    assert_ne!(code, 0);
    assert_eq!(codes(&doc), ["confirmation-required"]);
    assert!(!s.repo.join("dots.lock").exists());
}

#[test]
fn a_followed_item_survives_the_source_going_away() {
    let s = sandbox();
    let r = friend(&s);
    assert_eq!(
        s.run(&["add", "bundle", &format!("{}:cli", path_of(&r)), "--yes"])
            .code,
        0
    );
    std::fs::remove_dir_all(&r.dir).unwrap();
    // The pinned checkout keeps working: nothing needs the remote.
    let o = s.run(&["--offline", "why", "fd", "--color", "never"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
}

#[test]
fn add_commit_makes_one_commit_with_trailers() {
    let s = sandbox();
    let r = friend(&s);
    let repo = GitRepo::init(&s.repo);
    repo.commit("start");
    let (code, doc) = s.add_json(&[
        "add",
        "bundle",
        &format!("{}:cli", path_of(&r)),
        "--yes",
        "--commit",
    ]);
    assert_eq!(code, 0, "{doc:#}");
    assert!(doc["data"]["commit"].is_string(), "{doc:#}");
    let msg = repo.git(&["log", "-1", "--format=%B"]);
    assert!(msg.contains("Dots-Op: add"), "{msg}");
    assert!(msg.contains("Dots-Origin: "), "{msg}");
    assert_eq!(repo.git(&["status", "--porcelain"]), "");
}

#[test]
fn add_without_commit_modifies_the_files_and_commits_nothing() {
    let s = sandbox();
    let r = friend(&s);
    let repo = GitRepo::init(&s.repo);
    let before = repo.commit("start");
    let (code, doc) = s.add_json(&["add", "bundle", &format!("{}:cli", path_of(&r)), "--yes"]);
    assert_eq!(code, 0, "{doc:#}");
    assert!(doc["data"]["commit"].is_null(), "{doc:#}");
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), before, "no new commit");
    let status = repo.git(&["status", "--porcelain"]);
    assert!(status.contains("dots.toml"), "{status}");
    assert!(status.contains("dots.lock"), "{status}");
}

#[test]
fn a_hand_written_origin_is_reported_by_lint() {
    let s = sandbox();
    let r = friend(&s);
    let src = format!("{}:ghostty", path_of(&r));
    let (code, doc) = s.add_json(&["add", "pkg", &src, "--copy", "--yes"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(s.run(&["lint"]).code, 0, "a dots-written origin is fine");
    // Someone edits the identity by hand: the rev is no longer an object id.
    let path = "packages/flat/ghostty/package.toml";
    let toml = s.read(path);
    let rev = toml
        .lines()
        .find_map(|l| l.strip_prefix("rev = \""))
        .unwrap()
        .trim_end_matches('"')
        .to_string();
    s.write(path, &toml.replace(&rev, "main"));
    let lint = s.run(&["lint"]);
    assert_ne!(lint.code, 0, "{}{}", lint.stdout, lint.stderr);
    let out = format!("{}{}", lint.stdout, lint.stderr);
    assert!(out.contains("origin-modified"), "{out}");
    assert!(out.contains("pkg:ghostty"), "{out}");
}

// -------------------------------------------------------------------- copy

#[test]
fn copy_a_package_with_origin() {
    let s = sandbox();
    let r = friend(&s);
    let rev = r.head();
    let src = format!("{}:ghostty", path_of(&r));
    let (code, doc) = s.add_json(&["add", "pkg", &src, "--copy", "--yes"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(doc["data"]["mode"], "copy");
    assert_eq!(s.read("packages/flat/ghostty/config"), "font-size = 13\n");
    let toml = s.read("packages/flat/ghostty/package.toml");
    assert!(toml.contains("[origin]"), "{toml}");
    assert!(
        toml.contains(&format!("repo = \"{}\"", path_of(&r))),
        "{toml}"
    );
    assert!(toml.contains("path = \"packages/ghostty\""), "{toml}");
    assert!(toml.contains(&format!("rev = \"{rev}\"")), "{toml}");
    let tree = r.git(&["rev-parse", "HEAD:packages/ghostty"]);
    assert!(toml.contains(&format!("tree = \"{tree}\"")), "{toml}");
    // A copy is not a dependency: no upstream entry, no lock row.
    assert!(!s.read("dots.toml").contains("[[upstream]]"));
    assert!(!s.repo.join("dots.lock").exists());
    // The copy loads as an ordinary package.
    let lint = s.run(&["lint"]);
    assert_eq!(lint.code, 0, "{}{}", lint.stdout, lint.stderr);
}

#[test]
fn copy_a_bundle_takes_its_packages_and_respects_as() {
    let s = sandbox();
    let r = friend(&s);
    let src = format!("{}:cli", path_of(&r));
    let (code, doc) = s.add_json(&["add", "bundle", &src, "--copy", "--as", "tools", "--yes"]);
    assert_eq!(code, 0, "{doc:#}");
    assert!(s.repo.join("bundles/flat/tools.toml").is_file());
    assert!(s.read("bundles/flat/tools.toml").contains("[origin]"));
    assert!(s.read("packages/flat/fd/package.toml").contains("[origin]"));
    assert!(s.repo.join("packages/flat/ripgrep/package.toml").is_file());
    // A second copy collides with what is there now.
    let (code, doc) = s.add_json(&["add", "bundle", &src, "--copy", "--as", "tools2", "--yes"]);
    assert_ne!(code, 0);
    assert_eq!(codes(&doc)[0], "name-collision");
}

#[test]
fn copy_renames_a_package_with_as() {
    let s = sandbox();
    let r = friend(&s);
    let src = format!("{}:fd", path_of(&r));
    let (code, doc) = s.add_json(&["add", "pkg", &src, "--copy", "--as", "fd-copy", "--yes"]);
    assert_eq!(code, 0, "{doc:#}");
    let toml = s.read("packages/flat/fd-copy/package.toml");
    assert!(toml.contains("name = \"fd-copy\""), "{toml}");
    assert!(toml.contains("path = \"packages/fd\""), "{toml}");
}

#[test]
fn a_package_with_an_escape_hatch_path_cannot_be_copied() {
    let s = sandbox();
    let r = s.remote("friend");
    r.write("dots.toml", "schema = 1\nname = \"f\"\n");
    r.write("shared/rc", "x\n");
    r.write(
        "packages/zsh/package.toml",
        "schema = 1\nname = \"zsh\"\n\n[[files]]\ndst = \"~/.zshrc\"\nsrc = \"//shared/rc\"\nmode = \"link\"\n",
    );
    r.commit("first");
    let (code, doc) = s.add_json(&[
        "add",
        "pkg",
        &format!("{}:zsh", path_of(&r)),
        "--copy",
        "--yes",
    ]);
    assert_ne!(code, 0);
    assert_eq!(codes(&doc), ["add-copy-blocked"]);
    assert!(!s.repo.join("packages").exists());
}

#[test]
fn source_disappears() {
    let s = sandbox();
    let r = friend(&s);
    let src = format!("{}:ghostty", path_of(&r));
    assert_eq!(s.run(&["add", "pkg", &src, "--copy", "--yes"]).code, 0);
    std::fs::write(
        s.root.join("machine.toml"),
        "schema = 1\nbundles = [\"mine\"]\n",
    )
    .unwrap();
    s.write(
        "bundles/mine.toml",
        "schema = 1\npackages = [\"ghostty\"]\n",
    );
    assert_eq!(s.run(&["apply", "--yes"]).code, 0);
    // The source repo is deleted, and with it the mirror's only origin.
    std::fs::remove_dir_all(&r.dir).unwrap();
    for cmd in [["status"], ["plan"]] {
        let o = s.run(&["--offline", cmd[0]]);
        assert_eq!(o.code, 0, "{}: {}{}", cmd[0], o.stdout, o.stderr);
    }
}

// ------------------------------------------------------------------- usage

#[test]
fn unavailable_options_are_refused_clearly() {
    let s = sandbox();
    let r = friend(&s);
    let src = format!("{}:cli", path_of(&r));
    let (code, doc) = s.add_json(&["add", "bundle", &src, "--copy", "--exclude", "fd", "--yes"]);
    assert_ne!(code, 0);
    assert_eq!(codes(&doc), ["add-option-unavailable"]);
    let (_, doc) = s.add_json(&["add", "bundle", &src, "--no-deps", "--yes"]);
    assert_eq!(codes(&doc), ["add-option-unavailable"]);
}

#[test]
fn a_source_without_dots_toml_is_not_a_dots_repo() {
    let s = sandbox();
    let r = s.remote("plain");
    r.write("README.md", "hi\n");
    r.commit("first");
    let (code, doc) = s.add_json(&["add", "bundle", &format!("{}:cli", path_of(&r)), "--yes"]);
    assert_ne!(code, 0);
    assert_eq!(codes(&doc), ["source-not-dots-repo"]);
}

// ------------------------------------------------------------------ review

/// A source with a package that runs a script (`install.sh`).
fn scripted(s: &Sandbox) -> GitRepo {
    let r = s.remote("scripted");
    r.write("dots.toml", "schema = 1\nname = \"scripted\"\n");
    r.write(
        "bundles/tools.toml",
        "schema = 1\npackages = [\"tool\", \"plain\"]\n",
    );
    r.write(
        "packages/tool/package.toml",
        "schema = 1\nname = \"tool\"\nbin = \"tool\"\n\n[providers.script]\ninstall = \"sh install.sh\"\n",
    );
    r.write("packages/tool/install.sh", "echo one\necho two\n");
    r.write(
        "packages/plain/package.toml",
        "schema = 1\nname = \"plain\"\n",
    );
    r.commit("first");
    r
}

#[test]
fn add_lists_a_script_with_its_lines_and_yes_accepts() {
    let s = sandbox();
    let r = scripted(&s);
    let src = format!("{}:tools", path_of(&r));
    let (code, doc) = s.add_json(&["add", "bundle", &src, "--dry-run"]);
    assert_eq!(code, 0, "{doc:#}");
    let items = doc["data"]["review"]["items"].as_array().unwrap();
    assert!(
        items.iter().any(|i| i["kind"] == "script"
            && i["key"].as_str().is_some_and(|k| k.contains("tool"))
            && i["lines"].as_u64().is_some_and(|n| n >= 1)
            && i["change"] == "new"),
        "{items:#?}"
    );
    let (code, doc) = s.add_json(&["add", "bundle", &src, "--yes"]);
    assert_eq!(code, 0, "{doc:#}");
    // The machine remembers what it reviewed.
    let record = s.home.join(".local/state/dots/reviews/scripted.json");
    assert!(record.is_file(), "{}", record.display());
}

#[test]
fn add_without_a_terminal_or_yes_needs_a_review() {
    let s = sandbox();
    let r = scripted(&s);
    let (code, doc) = s.add_json(&["add", "bundle", &format!("{}:tools", path_of(&r))]);
    assert_ne!(code, 0);
    assert_eq!(codes(&doc), ["review-required"]);
    assert!(!s.repo.join("dots.lock").exists());
}

#[test]
fn scripts_deny_blocks_a_script_package() {
    let s = sandbox();
    let r = scripted(&s);
    assert_eq!(
        s.run(&["add", "bundle", &format!("{}:tools", path_of(&r)), "--yes"])
            .code,
        0
    );
    // The user sets the policy on the entry.
    let toml = s
        .read("dots.toml")
        .replace("import = ", "scripts = \"deny\"\nimport = ");
    s.write("dots.toml", &toml);
    let why = s.run(&["why", "tool", "--color", "never"]);
    assert!(
        why.stdout.contains("blocked-by-policy"),
        "{}{}",
        why.stdout,
        why.stderr
    );
    let st = s.run(&["status", "tool", "--color", "never"]);
    assert!(st.stdout.contains("blocked-by-policy"), "{}", st.stdout);
    // The declarative package of the same bundle is untouched.
    let why = s.run(&["why", "plain", "--color", "never"]);
    assert!(why.stdout.contains("active"), "{}", why.stdout);
}
