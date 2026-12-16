//! Task 2.1 (add-sharing): `dots sources` and `dots pull`, against local fixture remotes. No
//! network; every run uses a `--home` sandbox and never reads the real machine config or
//! providers.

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

fn pull_json(s: &Sandbox, args: &[&str]) -> (i32, Value) {
    let mut a = vec!["pull"];
    a.extend_from_slice(args);
    let (code, doc) = s.json(&a);
    validate("pull", &doc);
    (code, doc)
}

fn sources_json(s: &Sandbox, args: &[&str]) -> Value {
    let mut a = vec!["sources"];
    a.extend_from_slice(args);
    let (code, doc) = s.json(&a);
    assert_eq!(code, 0, "{doc:#}");
    validate("sources", &doc);
    doc
}

fn lock_rev(s: &Sandbox, alias: &str) -> String {
    let lock = s.read("dots.lock");
    let at = lock
        .find(&format!("alias = \"{alias}\""))
        .unwrap_or_else(|| panic!("{lock}"));
    let rest = &lock[at..];
    let r = rest.find("rev = \"").unwrap() + 7;
    rest[r..r + 40].to_string()
}

/// `friend` followed (bundle `cli`), pinned at its first commit.
fn followed(s: &Sandbox) -> GitRepo {
    let r = friend(s);
    let o = s.run(&["add", "bundle", &format!("{}:cli", path_of(&r)), "--yes"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    r
}

fn advance(r: &GitRepo, n: usize) {
    for i in 0..n {
        r.write("unrelated.txt", &format!("{i}\n"));
        r.commit(&format!("unrelated {i}"));
    }
}

// ----------------------------------------------------------------- sources

#[test]
fn sources_with_nothing_followed_says_so() {
    let s = sandbox();
    let doc = sources_json(&s, &[]);
    assert_eq!(doc["data"]["sources"].as_array().unwrap().len(), 0);
    assert_eq!(doc["data"]["copies"].as_array().unwrap().len(), 0);
}

#[test]
fn behind_upstream() {
    let s = sandbox();
    let r = followed(&s);
    let pin = r.head();
    advance(&r, 2);
    r.write(
        "packages/fd/package.toml",
        "schema = 1\nname = \"fd\"\ndescription = \"A faster find\"\n",
    );
    r.commit("touch fd");
    r.write(
        "packages/ripgrep/package.toml",
        "schema = 1\nname = \"ripgrep\"\ndescription = \"grep\"\nbin = \"rg\"\n",
    );
    r.commit("touch ripgrep");
    r.write("README.md", "hi\n");
    r.commit("readme");

    // Without --refresh the mirror is read as it is: still at the pin.
    let doc = sources_json(&s, &[]);
    let src = &doc["data"]["sources"][0];
    assert_eq!(src["name"], "friend");
    assert_eq!(src["rev"], pin.as_str());
    assert_eq!(src["behind"], 0, "{src:#}");
    assert!(src["checked_at"].is_string(), "{src:#}");

    let doc = sources_json(&s, &["--refresh"]);
    let src = &doc["data"]["sources"][0];
    assert_eq!(src["alias"], "friend");
    assert_eq!(src["url"], path_of(&r).as_str());
    assert_eq!(src["head"], r.head().as_str());
    assert_eq!(src["behind"], 5);
    assert_eq!(src["changed"], 2, "{src:#}");
    assert_eq!(src["state"], "ok");
    let changed: Vec<&str> = src["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["change"] == "changed")
        .map(|i| i["name"].as_str().unwrap())
        .collect();
    assert_eq!(changed, ["fd", "ripgrep"]);

    let human = s.run(&["sources", "--refresh", "--color", "never"]);
    assert!(human.stdout.contains("friend"), "{}", human.stdout);
    assert!(human.stdout.contains("5 behind"), "{}", human.stdout);
    assert!(human.stdout.contains("2 changed"), "{}", human.stdout);
    assert!(human.stdout.contains("dots pull"), "{}", human.stdout);
}

#[test]
fn offline_never_fetches() {
    let s = sandbox();
    let r = followed(&s);
    advance(&r, 3);
    let doc = sources_json(&s, &["--refresh", "--offline"]);
    assert_eq!(doc["data"]["refreshed"], false);
    assert_eq!(doc["data"]["sources"][0]["behind"], 0);
}

#[test]
fn sources_lists_copies_and_whether_their_source_moved() {
    let s = sandbox();
    let r = friend(&s);
    let src = format!("{}:ghostty", path_of(&r));
    assert_eq!(s.run(&["add", "pkg", &src, "--copy", "--yes"]).code, 0);
    let doc = sources_json(&s, &["--refresh"]);
    let c = &doc["data"]["copies"][0];
    assert_eq!(c["name"], "ghostty");
    assert_eq!(c["moved"], false, "{c:#}");
    r.write("packages/ghostty/config", "font-size = 14\n");
    r.commit("bigger");
    let doc = sources_json(&s, &["--refresh"]);
    let c = &doc["data"]["copies"][0];
    assert_eq!(c["moved"], true, "{c:#}");
    assert_eq!(c["behind"], 1);
    assert_eq!(c["state"], "ok");
}

#[test]
fn sources_reports_a_vanished_source_as_a_state() {
    let s = sandbox();
    let r = followed(&s);
    std::fs::remove_dir_all(&r.dir).unwrap();
    let doc = sources_json(&s, &["--refresh"]);
    let src = &doc["data"]["sources"][0];
    assert_ne!(src["state"], "ok", "{src:#}");
}

// -------------------------------------------------------------------- pull

#[test]
fn pull_moves_the_pin_and_the_content_rows() {
    let s = sandbox();
    let r = followed(&s);
    let old = r.head();
    r.write(
        "packages/fd/package.toml",
        "schema = 1\nname = \"fd\"\ndescription = \"A faster find\"\n",
    );
    let new = r.commit("fd");
    let before = s.read("dots.toml");
    let (code, doc) = pull_json(&s, &["--yes"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(doc["data"]["applied"], true);
    let node = &doc["data"]["sources"][0];
    assert_eq!(node["status"], "pulled");
    assert_eq!(node["from"], old.as_str());
    assert_eq!(node["to"], new.as_str());
    assert_eq!(lock_rev(&s, "friend"), new);
    let lock = s.read("dots.lock");
    let fd_tree = r.git(&["rev-parse", "HEAD:packages/fd"]);
    assert!(lock.contains(&fd_tree), "{lock}");
    assert_eq!(s.read("dots.toml"), before, "pull writes only dots.lock");
    let checkout = s.home.join(".local/share/dots/upstreams/friend").join(&new);
    assert!(checkout.join("packages/fd/package.toml").is_file());
    let why = s.run(&["show", "pkg:fd", "--effective", "--color", "never"]);
    assert!(
        why.stdout.contains("A faster find"),
        "{}{}",
        why.stdout,
        why.stderr
    );
    // Nothing more to pull.
    let (code, doc) = pull_json(&s, &["--yes"]);
    assert_eq!(code, 0);
    assert_eq!(doc["data"]["sources"][0]["status"], "up-to-date");
    assert_eq!(doc["data"]["applied"], false);
}

#[test]
fn pull_dry_run_changes_nothing() {
    let s = sandbox();
    let r = followed(&s);
    advance(&r, 1);
    let lock = s.read("dots.lock");
    let (code, doc) = pull_json(&s, &["--dry-run"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(doc["data"]["sources"][0]["status"], "would-pull");
    assert_eq!(doc["data"]["applied"], false);
    assert_eq!(s.read("dots.lock"), lock);
}

#[test]
fn pin_to_a_specific_rev_even_an_older_one() {
    let s = sandbox();
    let r = followed(&s);
    let old = r.head();
    advance(&r, 2);
    let (code, doc) = pull_json(&s, &["friend", "--yes"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(lock_rev(&s, "friend"), r.head());
    let (code, doc) = pull_json(&s, &["friend", "--to", &old, "--yes"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(lock_rev(&s, "friend"), old);
    assert_eq!(doc["data"]["sources"][0]["to"], old.as_str());
    // A short prefix works too.
    let (code, _) = pull_json(&s, &["friend", "--to", &r.head()[..10], "--yes"]);
    assert_eq!(code, 0);
    assert_eq!(lock_rev(&s, "friend"), r.head());
}

#[test]
fn to_without_a_target_is_a_usage_error() {
    let s = sandbox();
    let _r = followed(&s);
    let o = s.run(&["pull", "--to", "abc", "--json"]);
    assert_ne!(o.code, 0);
    assert!(o.stdout.contains("usage-error"), "{}", o.stdout);
}

#[test]
fn unknown_target_lists_the_known_ones() {
    let s = sandbox();
    let _r = followed(&s);
    let (code, doc) = pull_json(&s, &["nope", "--yes"]);
    assert_ne!(code, 0);
    assert_eq!(codes(&doc), ["pull-target-unknown"]);
    assert!(
        doc["errors"][0]["message"]
            .as_str()
            .unwrap()
            .contains("friend")
    );
}

#[test]
fn stale_override_stops_the_pull() {
    let s = sandbox();
    let r = friend(&s);
    assert_eq!(
        s.run(&["add", "pkg", &format!("{}:ghostty", path_of(&r)), "--yes"])
            .code,
        0
    );
    s.write(
        "overrides/packages/ghostty/override.toml",
        "schema = 1\n[files.\"~/.config/ghostty/config\"]\nmode = \"copy\"\n",
    );
    assert_eq!(s.run(&["lint"]).code, 0);
    let lock = s.read("dots.lock");
    // Upstream renames the file entry the override targets.
    r.write(
        "packages/ghostty/package.toml",
        "schema = 1\nname = \"ghostty\"\ndescription = \"Terminal\"\n\n[[files]]\ndst = \"~/.config/ghostty/config.toml\"\nsrc = \"config\"\nmode = \"link\"\n",
    );
    r.commit("rename");
    let (code, doc) = pull_json(&s, &["--yes"]);
    assert_ne!(code, 0, "{doc:#}");
    let c = codes(&doc);
    assert!(c.contains(&"pull-stopped".to_string()), "{c:?}");
    assert!(c.contains(&"stale-override".to_string()), "{c:?}");
    let all = doc["errors"].to_string();
    assert!(all.contains("~/.config/ghostty/config"), "{all}");
    assert!(
        all.contains("config.toml"),
        "suggests the new address: {all}"
    );
    assert_eq!(s.read("dots.lock"), lock, "the lock is unchanged");
    assert_eq!(doc["data"]["sources"][0]["status"], "blocked");
    // `sources` warns about it ahead of time.
    let doc = sources_json(&s, &["--refresh"]);
    let b = doc["data"]["sources"][0]["pull_blockers"].to_string();
    assert!(b.contains("stale-override"), "{b}");
    // Fix the override, and the pull goes through.
    s.write(
        "overrides/packages/ghostty/override.toml",
        "schema = 1\n[files.\"~/.config/ghostty/config.toml\"]\nmode = \"copy\"\n",
    );
    let (code, doc) = pull_json(&s, &["--yes"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(lock_rev(&s, "friend"), r.head());
}

// ------------------------------------------------- the TUI's view of `sources`

/// Replace what differs from run to run (paths, commit ids, times) so the JSON can be stored.
fn stable(v: &mut Value, root: &str, revs: &mut Vec<String>) {
    match v {
        Value::String(t) => {
            let slashed_root = root.replace('\\', "/");
            *t = t
                .replace(root, "/sandbox")
                .replace(&slashed_root, "/sandbox");
            if t.starts_with("/sandbox") {
                *t = t.replace('\\', "/");
            }
            // git quotes a Windows path with a backslash after the root.
            *t = t.replace("/sandbox\\", "/sandbox/");
            let is_rev = |w: &str| w.len() == 40 && w.bytes().all(|b| b.is_ascii_hexdigit());
            let mapped: Vec<String> = t
                .split(' ')
                .map(|w| {
                    if !is_rev(w) {
                        return w.to_string();
                    }
                    let at = revs.iter().position(|r| r == w).unwrap_or_else(|| {
                        revs.push(w.to_string());
                        revs.len() - 1
                    });
                    "abcdef0123456789"
                        .chars()
                        .nth(at)
                        .unwrap()
                        .to_string()
                        .repeat(40)
                })
                .collect();
            *t = mapped.join(" ");
        }
        Value::Array(a) => a.iter_mut().for_each(|x| stable(x, root, revs)),
        Value::Object(o) => {
            for (k, x) in o.iter_mut() {
                if k == "checked_at" && x.is_string() {
                    *x = Value::String("2026-06-01T11:00:00Z".into());
                } else {
                    stable(x, root, revs);
                }
            }
        }
        _ => {}
    }
}

/// The TUI's Sources panel and Home "bundle updates" line are tested (in `dots-tui`) against
/// `tests/fixtures/sources-real.json`, which this test generates from the real command:
/// a followed source that is 14 commits behind with a stale override, a copy whose source
/// moved, and a source that vanished. It fails when the command's output drifts from the
/// stored fixture; `DOTS_UPDATE_GOLDEN=1` rewrites it.
#[test]
fn sources_json_matches_the_fixture_the_tui_is_tested_against() {
    let s = sandbox();
    let r = friend(&s);
    let o = s.run(&["add", "pkg", &format!("{}:ghostty", path_of(&r)), "--yes"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    // A copy from a second source, which later moves; and a followed one that disappears.
    let other = s.remote("other");
    other.write_dots_repo();
    other.write("packages/zsh/package.toml", "schema = 1\nname = \"zsh\"\n");
    other.commit("zsh");
    let o = s.run(&[
        "add",
        "pkg",
        &format!("{}:zsh", path_of(&other)),
        "--copy",
        "--yes",
    ]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let gone = s.remote("gone");
    gone.write_dots_repo();
    gone.write(
        "packages/tmux/package.toml",
        "schema = 1\nname = \"tmux\"\n",
    );
    gone.commit("tmux");
    let o = s.run(&["add", "pkg", &format!("{}:tmux", path_of(&gone)), "--yes"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    s.write(
        "overrides/packages/ghostty/override.toml",
        "schema = 1\n[files.\"~/.config/ghostty/config\"]\nmode = \"copy\"\n",
    );
    advance(&r, 13);
    r.write(
        "packages/ghostty/package.toml",
        "schema = 1\nname = \"ghostty\"\ndescription = \"Terminal\"\n\n[[files]]\ndst = \"~/.config/ghostty/config.toml\"\nsrc = \"config\"\nmode = \"link\"\n",
    );
    r.commit("rename");
    advance(&other, 2);
    other.write(
        "packages/zsh/package.toml",
        "schema = 1\nname = \"zsh\"\ndescription = \"Shell\"\n",
    );
    other.commit("describe");
    std::fs::remove_dir_all(&gone.dir).unwrap();

    let doc = sources_json(&s, &["--refresh"]);
    let mut data = doc["data"].clone();
    let sources = data["sources"].as_array().unwrap();
    let row = |n: &str| sources.iter().find(|x| x["name"] == n).unwrap().clone();
    assert_eq!(row("friend")["behind"], 14, "{data:#}");
    assert!(
        row("friend")["pull_blockers"]
            .to_string()
            .contains("stale-override"),
        "{data:#}"
    );
    assert_eq!(row("gone")["state"], "stale", "{data:#}");
    assert_eq!(data["copies"][0]["moved"], true, "{data:#}");

    stable(&mut data, &s.root.to_string_lossy(), &mut Vec::new());
    let text = serde_json::to_string_pretty(&data).unwrap() + "\n";
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../dots-tui/tests/fixtures/sources-real.json");
    dots_testkit::Golden::new("unused", path.parent().unwrap()).compare(&path, &text);
}

// ----------------------------------------------------------------- review

/// A review item's diff as `+line`/`-line` text.
fn diff_text(item: &Value) -> String {
    item["diff"]
        .as_array()
        .map(|l| {
            l.iter()
                .map(|x| {
                    format!(
                        "{}{}",
                        x["tag"].as_str().unwrap_or(""),
                        x["text"].as_str().unwrap_or("")
                    )
                })
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

fn scripted(s: &Sandbox) -> GitRepo {
    let r = s.remote("scripted");
    r.write("dots.toml", "schema = 1\nname = \"scripted\"\n");
    r.write(
        "bundles/tools.toml",
        "schema = 1\npackages = [\"tool\", \"plain\"]\n",
    );
    r.write(
        "packages/tool/package.toml",
        "schema = 1\nname = \"tool\"\nbin = \"tool\"\n\n[providers.script]\ninstall = \"install.sh\"\n",
    );
    r.write("packages/tool/install.sh", "echo one\necho two\n");
    r.write(
        "packages/plain/package.toml",
        "schema = 1\nname = \"plain\"\n",
    );
    r.commit("first");
    r
}

fn scripted_followed(s: &Sandbox) -> GitRepo {
    let r = scripted(s);
    let o = s.run(&["add", "bundle", &format!("{}:tools", path_of(&r)), "--yes"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    r
}

#[test]
fn pull_with_a_changed_script_shows_its_diff_and_needs_confirmation() {
    let s = sandbox();
    let r = scripted_followed(&s);
    let lock = s.read("dots.lock");
    r.write("packages/tool/install.sh", "echo one\necho three\n");
    r.commit("change script");
    // No terminal and no --yes: the review cannot be answered.
    let (code, doc) = pull_json(&s, &[]);
    assert_ne!(code, 0);
    assert_eq!(codes(&doc), ["review-required"]);
    assert_eq!(s.read("dots.lock"), lock);
    // --dry-run shows the diff and nothing else.
    let (code, doc) = pull_json(&s, &["--dry-run"]);
    assert_eq!(code, 0, "{doc:#}");
    let items = doc["data"]["sources"][0]["review"]["items"]
        .as_array()
        .unwrap();
    let it = items
        .iter()
        .find(|i| i["kind"] == "script" && i["change"] == "changed")
        .unwrap_or_else(|| panic!("{items:#?}"));
    assert!(
        diff_text(it).contains("-echo two") && diff_text(it).contains("+echo three"),
        "{it:#}"
    );
    assert_eq!(s.read("dots.lock"), lock);
    let human = s.run(&["pull", "--dry-run", "--color", "never"]);
    assert!(
        human.stdout.contains("Code that will run") && human.stdout.contains("install.sh"),
        "{}",
        human.stdout
    );
    // --yes accepts and records.
    let (code, doc) = pull_json(&s, &["--yes"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(lock_rev(&s, "scripted"), r.head());
}

#[test]
fn only_code_changed_since_the_record_is_shown() {
    let s = sandbox();
    let r = scripted_followed(&s);
    r.write(
        "packages/plain/package.toml",
        "schema = 1\nname = \"plain\"\ndescription = \"x\"\n",
    );
    r.commit("declarative only");
    let (code, doc) = pull_json(&s, &["--dry-run"]);
    assert_eq!(code, 0, "{doc:#}");
    let items = doc["data"]["sources"][0]["review"]["items"]
        .as_array()
        .unwrap();
    assert!(
        items.iter().all(|i| i["change"] == "unchanged"),
        "{items:#?}"
    );
}

#[test]
fn scripts_deny_applies_to_a_pulled_script() {
    let s = sandbox();
    let r = scripted_followed(&s);
    let toml = s
        .read("dots.toml")
        .replace("import = ", "scripts = \"deny\"\nimport = ");
    s.write("dots.toml", &toml);
    r.write("packages/tool/install.sh", "echo changed\n");
    r.commit("change");
    let (code, doc) = pull_json(&s, &["--yes"]);
    assert_eq!(code, 0, "{doc:#}");
    let why = s.run(&["why", "tool", "--color", "never"]);
    assert!(why.stdout.contains("blocked-by-policy"), "{}", why.stdout);
}

#[test]
fn build_command_changed_on_pull() {
    let s = sandbox();
    let r = s.remote("plugins");
    r.write("dots.toml", "schema = 1\nname = \"plugins\"\n");
    r.write("bundles/p.toml", "schema = 1\npackages = [\"plug\"]\n");
    r.write(
        "packages/plug/package.toml",
        "schema = 1\nname = \"plug\"\n\n[providers.script]\ninstall = \"sh build.sh\"\n",
    );
    r.write("packages/plug/build.sh", "make\n");
    r.commit("first");
    let o = s.run(&["add", "bundle", &format!("{}:p", path_of(&r)), "--yes"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    r.write(
        "packages/plug/package.toml",
        "schema = 1\nname = \"plug\"\n\n[providers.script]\ninstall = \"sh build.sh --release\"\n",
    );
    r.commit("build changed");
    let (code, doc) = pull_json(&s, &["--dry-run"]);
    assert_eq!(code, 0, "{doc:#}");
    let items = doc["data"]["sources"][0]["review"]["items"]
        .as_array()
        .unwrap();
    assert!(
        items
            .iter()
            .any(|i| i["change"] == "changed" && diff_text(i).contains("--release")),
        "{items:#?}"
    );
    let human = s.run(&["pull", "--dry-run", "--color", "never"]);
    assert!(
        human.stdout.contains("Code that will run")
            && human.stdout.contains("providers.script.install"),
        "{}",
        human.stdout
    );
}

// ------------------------------------------------------------------- copy

fn copied(s: &Sandbox) -> GitRepo {
    let r = s.remote("friend");
    r.write_dots_repo();
    r.write(
        "packages/ghostty/package.toml",
        "schema = 1\nname = \"ghostty\"\ndescription = \"Terminal\"\n\n[[files]]\ndst = \"~/.config/ghostty/config\"\nsrc = \"config\"\nmode = \"link\"\n",
    );
    r.write(
        "packages/ghostty/config",
        "a = 1\nb = 2\nc = 3\nd = 4\ne = 5\n",
    );
    r.commit("first");
    let o = s.run(&[
        "add",
        "pkg",
        &format!("{}:ghostty", path_of(&r)),
        "--copy",
        "--yes",
    ]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    r
}

#[test]
fn copy_pull_merges_upstream_into_local_edits() {
    let s = sandbox();
    let r = copied(&s);
    s.write(
        "packages/flat/ghostty/config",
        "a = 1\nb = 2\nc = 3\nd = 4\ne = mine\n",
    );
    r.write(
        "packages/ghostty/config",
        "a = new\nb = 2\nc = 3\nd = 4\ne = 5\n",
    );
    let new = r.commit("upstream edit");
    let (code, doc) = pull_json(&s, &["ghostty", "--yes"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(
        s.read("packages/flat/ghostty/config"),
        "a = new\nb = 2\nc = 3\nd = 4\ne = mine\n"
    );
    let toml = s.read("packages/flat/ghostty/package.toml");
    assert!(toml.contains(&format!("rev = \"{new}\"")), "{toml}");
    let tree = r.git(&["rev-parse", "HEAD:packages/ghostty"]);
    assert!(toml.contains(&format!("tree = \"{tree}\"")), "{toml}");
    let item = &doc["data"]["sources"][0]["items"][0];
    assert_eq!(item["status"], "merged", "{item:#}");
    // A second pull has nothing left to do.
    let (code, doc) = pull_json(&s, &["--yes"]);
    assert_eq!(code, 0);
    assert_eq!(doc["data"]["applied"], false);
}

#[test]
fn copy_pull_leaves_standard_conflict_markers() {
    let s = sandbox();
    let r = copied(&s);
    s.write(
        "packages/flat/ghostty/config",
        "a = mine\nb = 2\nc = 3\nd = 4\ne = 5\n",
    );
    r.write(
        "packages/ghostty/config",
        "a = theirs\nb = 2\nc = 3\nd = 4\ne = 5\n",
    );
    r.commit("upstream edit");
    let (code, doc) = pull_json(&s, &["--yes"]);
    assert_ne!(code, 0, "{doc:#}");
    assert!(
        codes(&doc).contains(&"pull-merge-conflicts".to_string()),
        "{doc:#}"
    );
    let text = s.read("packages/flat/ghostty/config");
    assert!(
        text.contains("<<<<<<< yours")
            && text.contains("=======")
            && text.contains(">>>>>>> theirs"),
        "{text}"
    );
    assert!(
        text.contains("a = mine") && text.contains("a = theirs"),
        "{text}"
    );
    let item = &doc["data"]["sources"][0]["items"][0];
    assert_eq!(item["status"], "conflicts");
    assert_eq!(item["files"]["conflicts"][0], "config");
    // The origin moved, so a second pull does not merge the same change twice.
    let (_, doc) = pull_json(&s, &["--yes"]);
    assert_eq!(doc["data"]["applied"], false);
    assert_eq!(s.read("packages/flat/ghostty/config"), text);
}

#[test]
fn copy_pull_dry_run_reports_conflicts_and_writes_nothing() {
    let s = sandbox();
    let r = copied(&s);
    s.write(
        "packages/flat/ghostty/config",
        "a = mine\nb = 2\nc = 3\nd = 4\ne = 5\n",
    );
    r.write(
        "packages/ghostty/config",
        "a = theirs\nb = 2\nc = 3\nd = 4\ne = 5\n",
    );
    r.commit("upstream edit");
    let before = s.read("packages/flat/ghostty/config");
    let toml = s.read("packages/flat/ghostty/package.toml");
    let (code, doc) = pull_json(&s, &["--dry-run"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(doc["data"]["sources"][0]["status"], "would-conflict");
    assert_eq!(s.read("packages/flat/ghostty/config"), before);
    assert_eq!(s.read("packages/flat/ghostty/package.toml"), toml);
}

#[test]
fn copy_pull_adds_and_removes_files() {
    let s = sandbox();
    let r = copied(&s);
    r.write("packages/ghostty/extra.conf", "new file\n");
    r.commit("add file");
    let (code, doc) = pull_json(&s, &["--yes"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(s.read("packages/flat/ghostty/extra.conf"), "new file\n");
    r.remove("packages/ghostty/extra.conf");
    r.commit("remove file");
    let (code, doc) = pull_json(&s, &["--yes"]);
    assert_eq!(code, 0, "{doc:#}");
    assert!(!s.repo.join("packages/flat/ghostty/extra.conf").exists());
}

#[test]
fn copy_whose_item_left_the_source_is_kept_with_a_warning() {
    let s = sandbox();
    let r = copied(&s);
    r.remove("packages/ghostty/package.toml");
    r.remove("packages/ghostty/config");
    r.commit("gone");
    let before = s.read("packages/flat/ghostty/config");
    let (code, doc) = pull_json(&s, &["--yes"]);
    assert_eq!(code, 0, "{doc:#}");
    let w = doc["warnings"].to_string();
    assert!(w.contains("pull-gone-upstream"), "{w}");
    assert_eq!(s.read("packages/flat/ghostty/config"), before);
}

#[test]
fn source_disappears_pull_reports_it_unreachable() {
    let s = sandbox();
    let r = copied(&s);
    std::fs::remove_dir_all(&r.dir).unwrap();
    let (code, doc) = pull_json(&s, &["--yes"]);
    assert_ne!(code, 0, "{doc:#}");
    let c = codes(&doc);
    assert!(
        c.iter()
            .any(|c| c == "source-unreachable" || c == "source-not-cached"),
        "{c:?}"
    );
    assert_eq!(doc["data"]["applied"], false);
    // Everything else still works.
    assert_eq!(s.run(&["status"]).code, 0);
}

#[test]
fn one_unreachable_source_does_not_stop_the_others() {
    let s = sandbox();
    let a = followed(&s);
    let b = s.remote("other");
    b.write_dots_repo();
    b.write(
        "packages/ghostty/package.toml",
        "schema = 1\nname = \"ghostty\"\n",
    );
    b.commit("first");
    let o = s.run(&["add", "pkg", &format!("{}:ghostty", path_of(&b)), "--yes"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    advance(&a, 1);
    std::fs::remove_dir_all(&b.dir).unwrap();
    let (code, doc) = pull_json(&s, &["--yes"]);
    assert_ne!(code, 0, "{doc:#}");
    assert_eq!(lock_rev(&s, "friend"), a.head());
}

#[test]
fn pull_commit_makes_one_commit_with_trailers() {
    let s = sandbox();
    let r = followed(&s);
    let repo = GitRepo::init(&s.repo);
    repo.commit("start");
    advance(&r, 1);
    let (code, doc) = pull_json(&s, &["--yes", "--commit"]);
    assert_eq!(code, 0, "{doc:#}");
    assert!(doc["data"]["commit"].is_string(), "{doc:#}");
    let msg = repo.git(&["log", "-1", "--format=%B"]);
    assert!(msg.contains("Dots-Op: pull"), "{msg}");
    assert!(msg.contains("Dots-Origin: "), "{msg}");
    assert_eq!(repo.git(&["status", "--porcelain"]), "");
    // Reverting the lock commit undoes the pull.
    repo.git(&["revert", "--no-edit", "HEAD"]);
    assert_ne!(lock_rev(&s, "friend"), r.head());
}

#[test]
fn a_patch_that_goes_stale_on_pull_stops_it() {
    let s = sandbox();
    let r = s.remote("skills");
    r.write("dots.toml", "schema = 1\nname = \"skills\"\n");
    r.write("bundles/k.toml", "schema = 1\npackages = [\"ponytail\"]\n");
    r.write(
        "packages/ponytail/package.toml",
        "schema = 1\nname = \"ponytail\"\n\n[providers.agent-skill]\nsrc = \"skill/\"\nagents = [\"claude\"]\n",
    );
    let skill = "---\nname: ponytail\ndescription: Braids things\nallowed-tools:\n  - Bash\n  - Read\nmodel: opus\n---\n# Ponytail\n\nStep one.\nStep two.\n";
    r.write("packages/ponytail/skill/SKILL.md", skill);
    r.commit("first");
    let o = s.run(&["add", "bundle", &format!("{}:k", path_of(&r)), "--yes"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    s.write(
        "overrides/packages/ponytail/SKILL.md.patch",
        "@@ -11,2 +11,2 @@\n Step one.\n-Step two.\n+Step 2.\n",
    );
    let lock = s.read("dots.lock");
    r.write(
        "packages/ponytail/skill/SKILL.md",
        &skill.replace("Step two.", "Step 2, rewritten."),
    );
    r.commit("rewrite");
    let (code, doc) = pull_json(&s, &["--yes"]);
    assert_ne!(code, 0, "{doc:#}");
    let all = doc["errors"].to_string();
    assert!(
        all.contains("SKILL.md.patch") && all.contains("hunk 1"),
        "{all}"
    );
    assert_eq!(s.read("dots.lock"), lock);
}

#[test]
fn a_frontmatter_edit_that_goes_stale_on_pull_stops_it() {
    let s = sandbox();
    let r = s.remote("skills");
    r.write("dots.toml", "schema = 1\nname = \"skills\"\n");
    r.write("bundles/k.toml", "schema = 1\npackages = [\"ponytail\"]\n");
    r.write(
        "packages/ponytail/package.toml",
        "schema = 1\nname = \"ponytail\"\n\n[providers.agent-skill]\nsrc = \"skill/\"\nagents = [\"claude\"]\n",
    );
    let skill = "---\nname: ponytail\ndescription: Braids things\nallowed-tools: Bash Read\n---\n# Ponytail\n";
    r.write("packages/ponytail/skill/SKILL.md", skill);
    r.commit("first");
    let o = s.run(&["add", "bundle", &format!("{}:k", path_of(&r)), "--yes"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    s.write(
        "overrides/packages/ponytail/override.toml",
        "schema = 1\n[providers.agent-skill.frontmatter]\nallowed-tools = { remove = [\"Bash\"] }\n",
    );
    let lock = s.read("dots.lock");
    // Upstream narrows `Bash` to `Bash(git:*)`: the removal no longer matches anything.
    r.write(
        "packages/ponytail/skill/SKILL.md",
        &skill.replace("Bash Read", "Bash(git:*) Read"),
    );
    r.commit("narrow");
    let (code, doc) = pull_json(&s, &["--yes"]);
    assert_ne!(code, 0, "{doc:#}");
    let all = doc["errors"].to_string();
    assert!(
        all.contains("stale-override") && all.contains("Bash") && all.contains("repo override"),
        "{all}"
    );
    assert_eq!(s.read("dots.lock"), lock);
}

#[test]
fn copy_pull_keeps_a_copy_moved_into_a_category() {
    let s = sandbox();
    let r = copied(&s);
    let (from, to) = (
        s.repo.join("packages/flat/ghostty"),
        s.repo.join("packages/term/ghostty"),
    );
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    std::fs::rename(&from, &to).unwrap();
    r.write(
        "packages/ghostty/config",
        "a = new\nb = 2\nc = 3\nd = 4\ne = 5\n",
    );
    r.commit("upstream edit");
    let (code, doc) = pull_json(&s, &["ghostty", "--yes"]);
    assert_eq!(code, 0, "{doc:#}");
    assert!(
        s.read("packages/term/ghostty/config")
            .starts_with("a = new\n")
    );
    assert!(!from.exists(), "the pull must not recreate the flat copy");
}
