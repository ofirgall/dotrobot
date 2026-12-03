//! Task 2.4 (add-sharing): the content hashes of followed upstreams, author pins and the
//! rewritten-history warning, against local fixture remotes. No network; every run uses a
//! `--home` sandbox and never reads the real machine config or providers.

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

    fn json(&self, command: &str, args: &[&str]) -> (i32, Value) {
        let mut a = vec![command];
        a.extend_from_slice(args);
        a.push("--json");
        let o = self.run(&a);
        let doc: Value = serde_json::from_str(&o.stdout)
            .unwrap_or_else(|e| panic!("{e}: {}\n{}", o.stdout, o.stderr));
        // A failed run has an empty `data`, which only the error envelope describes.
        if doc["ok"] == true {
            validate(command, &doc);
        }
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

    /// The unpacked checkout of `alias` at the pinned `rev`.
    fn checkout(&self, alias: &str, rev: &str) -> PathBuf {
        self.home
            .join(".local/share/dots/upstreams")
            .join(alias)
            .join(rev)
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

fn warning_codes(doc: &Value) -> Vec<String> {
    doc["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["code"].as_str().unwrap().to_string())
        .collect()
}

/// `friend/`: package `ghostty` (one config file, one script) and the `fd`/`ripgrep` bundle.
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

/// `ghostty` of `friend`, followed and pinned at its first commit.
fn followed(s: &Sandbox) -> GitRepo {
    let r = friend(s);
    let o = s.run(&["add", "pkg", &format!("{}:ghostty", path_of(&r)), "--yes"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    r
}

fn lock_rev(s: &Sandbox) -> String {
    let lock = s.read("dots.lock");
    let at = lock.find("alias = \"friend\"").unwrap();
    let rest = &lock[at..];
    let r = rest.find("rev = \"").unwrap() + 7;
    rest[r..r + 40].to_string()
}

fn check<'a>(doc: &'a Value, kind: &str) -> Vec<&'a Value> {
    doc["data"]["checks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["kind"] == kind)
        .collect()
}

// ------------------------------------------------------------ upstream content hashes

#[test]
#[cfg_attr(
    windows,
    ignore = "Windows has no exec bit on disk, so an unpacked tree cannot be hashed (add-sharing design: such a row is `unverified`)"
)]
fn verify_checks_the_unpacked_upstream_against_the_lock() {
    let s = sandbox();
    let r = followed(&s);
    let (code, doc) = s.json("verify", &[]);
    assert_eq!(code, 0, "{doc:#}");
    let up = check(&doc, "upstream");
    assert_eq!(up.len(), 1, "{doc:#}");
    assert_eq!(up[0]["item"], "friend:pkg:ghostty");
    assert_eq!(up[0]["status"], "ok");
    // The recomputed hash is the git tree id of the package at the pinned rev.
    let tree = r.git(&["rev-parse", "HEAD:packages/ghostty"]);
    assert_eq!(up[0]["expected"], tree.as_str());
    assert_eq!(up[0]["actual"], tree.as_str());
}

#[test]
#[cfg_attr(
    windows,
    ignore = "Windows has no exec bit on disk, so an unpacked tree cannot be hashed (add-sharing design: such a row is `unverified`)"
)]
fn a_changed_checkout_is_an_integrity_mismatch_naming_the_item_and_both_hashes() {
    let s = sandbox();
    let r = followed(&s);
    let rev = lock_rev(&s);
    let tree = r.git(&["rev-parse", "HEAD:packages/ghostty"]);
    std::fs::write(
        s.checkout("friend", &rev).join("packages/ghostty/config"),
        "font-size = 99\n",
    )
    .unwrap();

    let (code, doc) = s.json("verify", &[]);
    assert_eq!(code, 2, "{doc:#}");
    assert_eq!(codes(&doc), ["integrity-mismatch"]);
    let msg = doc["errors"][0]["message"].as_str().unwrap();
    assert!(msg.contains("friend:pkg:ghostty"), "{msg}");
    assert!(msg.contains(&tree), "expected hash: {msg}");
    let up = check(&doc, "upstream");
    assert_eq!(up[0]["status"], "mismatch");
    assert_ne!(up[0]["actual"], tree.as_str());
    assert!(up[0]["actual"].as_str().unwrap().len() == 40);

    // `verify <item>` narrows to it (by alias, name or id).
    for item in ["friend", "ghostty", "friend:pkg:ghostty"] {
        let (code, _) = s.json("verify", &[item]);
        assert_eq!(code, 2, "{item}");
    }

    // Apply refuses with the same error, and writes nothing.
    let (code, doc) = s.json("apply", &["--yes"]);
    assert_ne!(code, 0, "{doc:#}");
    assert_eq!(codes(&doc), ["integrity-mismatch"]);
    assert!(
        !s.home.join(".config/ghostty/config").exists(),
        "nothing was placed"
    );
}

#[test]
#[cfg_attr(
    windows,
    ignore = "Windows has no exec bit on disk, so an unpacked tree cannot be hashed (add-sharing design: such a row is `unverified`)"
)]
fn rewritten_history_in_the_lock_is_detected() {
    // The lock claims another tree for the pinned rev than that rev's content (a rewritten or
    // hand-edited lock): the checkout built from the mirror does not match it.
    let s = sandbox();
    let r = followed(&s);
    let tree = r.git(&["rev-parse", "HEAD:packages/ghostty"]);
    let lock = s.read("dots.lock");
    let forged = "0123456789abcdef0123456789abcdef01234567";
    s.write("dots.lock", &lock.replace(&tree, forged));
    let (code, doc) = s.json("apply", &["--dry-run"]);
    assert_ne!(code, 0, "{doc:#}");
    assert_eq!(codes(&doc), ["integrity-mismatch"]);
    let msg = doc["errors"][0]["message"].as_str().unwrap();
    assert!(msg.contains(forged) && msg.contains(&tree), "{msg}");
}

#[test]
#[cfg_attr(
    windows,
    ignore = "Windows has no exec bit on disk, so an unpacked tree cannot be hashed (add-sharing design: such a row is `unverified`)"
)]
fn a_missing_checkout_is_unpacked_again_and_still_verified() {
    let s = sandbox();
    let _r = followed(&s);
    let rev = lock_rev(&s);
    std::fs::remove_dir_all(s.checkout("friend", &rev)).unwrap();
    let (code, doc) = s.json("verify", &[]);
    assert_eq!(code, 0, "{doc:#}");
    // Loading the repo rebuilt it from the mirror, byte for byte.
    assert_eq!(check(&doc, "upstream")[0]["status"], "ok", "{doc:#}");
}

#[test]
fn a_followed_bundle_is_hashed_as_a_blob() {
    let s = sandbox();
    let r = friend(&s);
    let o = s.run(&["add", "bundle", &format!("{}:cli", path_of(&r)), "--yes"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let (code, doc) = s.json("verify", &[]);
    assert_eq!(code, 0, "{doc:#}");
    let bundle: Vec<_> = check(&doc, "upstream")
        .into_iter()
        .filter(|c| c["item"] == "friend:bundle:cli")
        .collect();
    assert_eq!(bundle.len(), 1, "{doc:#}");
    assert_eq!(bundle[0]["status"], "ok");

    let rev = lock_rev(&s);
    let f = s.checkout("friend", &rev).join("bundles/cli.toml");
    let text = std::fs::read_to_string(&f).unwrap();
    std::fs::write(&f, text.replace("fd", "fdfind")).unwrap();
    let (code, doc) = s.json("verify", &[]);
    assert_eq!(code, 2, "{doc:#}");
}

// -------------------------------------------------------------- rewritten history (pull)

#[test]
fn a_force_pushed_upstream_warns_on_pull_and_the_pinned_content_still_verifies() {
    let s = sandbox();
    let r = followed(&s);
    let pinned = r.head();
    // Rewrite history: the pinned commit disappears from the branch.
    r.git(&["reset", "--quiet", "--hard", "HEAD~0"]);
    r.write("packages/ghostty/config", "font-size = 15\n");
    r.git(&["commit", "--quiet", "--amend", "-am", "rewritten"]);
    assert_ne!(r.head(), pinned);

    let (code, doc) = s.json("pull", &["--dry-run"]);
    assert_eq!(code, 0, "{doc:#}");
    assert!(
        warning_codes(&doc).contains(&"upstream-history-rewritten".to_string()),
        "{doc:#}"
    );
    // Nothing moved, and the pinned checkout is still what the lock says.
    assert_eq!(lock_rev(&s), pinned);
    let (code, doc) = s.json("verify", &[]);
    assert_eq!(code, 0, "{doc:#}");

    // Accepting the rewritten history records its content.
    let (code, doc) = s.json("pull", &["--yes"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(lock_rev(&s), r.head());
    let (code, _) = s.json("verify", &[]);
    assert_eq!(code, 0);
}

#[test]
fn a_normal_pull_does_not_warn_about_history() {
    let s = sandbox();
    let r = followed(&s);
    r.write("unrelated.txt", "x\n");
    r.commit("more");
    let (code, doc) = s.json("pull", &["--yes"]);
    assert_eq!(code, 0, "{doc:#}");
    assert!(
        !warning_codes(&doc).contains(&"upstream-history-rewritten".to_string()),
        "{doc:#}"
    );
}

// ----------------------------------------------------------------------- author pins

fn sha256_of(text: &str) -> String {
    dots_files::sha256_hex(text.as_bytes())
}

#[test]
fn an_override_pin_holds_until_a_pull_changes_the_file() {
    let s = sandbox();
    let r = followed(&s);
    let pin = sha256_of("font-size = 13\n");
    s.write(
        "overrides/packages/ghostty/override.toml",
        &format!("schema = 1\n[integrity]\n\"config\" = \"sha256:{pin}\"\n"),
    );
    let (code, doc) = s.json("verify", &[]);
    assert_eq!(code, 0, "{doc:#}");
    let pins = check(&doc, "pin");
    assert_eq!(pins.len(), 1, "{doc:#}");
    assert_eq!(pins[0]["status"], "ok");

    // The author changes the pinned file; the pull refuses and the lock stays.
    let lock = s.read("dots.lock");
    r.write("packages/ghostty/config", "font-size = 14\n");
    r.commit("bigger");
    let (code, doc) = s.json("pull", &["--yes"]);
    assert_ne!(code, 0, "{doc:#}");
    let c = codes(&doc);
    assert!(c.contains(&"pull-stopped".to_string()), "{c:?}");
    assert!(c.contains(&"integrity-mismatch".to_string()), "{c:?}");
    let all = doc["errors"].to_string();
    assert!(all.contains(&pin), "names the expected hash: {all}");
    assert!(
        all.contains(&sha256_of("font-size = 14\n")),
        "names the actual hash: {all}"
    );
    assert_eq!(s.read("dots.lock"), lock, "the lock is unchanged");

    // Updating the pin lets the pull through.
    let new = sha256_of("font-size = 14\n");
    s.write(
        "overrides/packages/ghostty/override.toml",
        &format!("schema = 1\n[integrity]\n\"config\" = \"sha256:{new}\"\n"),
    );
    let (code, doc) = s.json("pull", &["--yes"]);
    assert_eq!(code, 0, "{doc:#}");
}

#[test]
fn a_package_pin_on_a_file_refuses_the_apply_when_it_no_longer_matches() {
    let s = sandbox();
    let r = friend(&s);
    let pin = sha256_of("font-size = 12\n");
    r.write(
        "packages/ghostty/package.toml",
        &format!(
            "schema = 1\nname = \"ghostty\"\ndescription = \"Terminal\"\n\n[integrity]\n\"config\" = \"sha256:{pin}\"\n\n[[files]]\ndst = \"~/.config/ghostty/config\"\nsrc = \"config\"\nmode = \"link\"\n"
        ),
    );
    r.commit("pin it");
    let o = s.run(&["add", "pkg", &format!("{}:ghostty", path_of(&r)), "--yes"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    // The package's file is not what its author pinned.
    let (code, doc) = s.json("verify", &[]);
    assert_eq!(code, 2, "{doc:#}");
    assert_eq!(check(&doc, "pin")[0]["status"], "mismatch");
    let (code, doc) = s.json("apply", &["--yes"]);
    assert_ne!(code, 0, "{doc:#}");
    assert_eq!(codes(&doc), ["integrity-mismatch"]);
    assert!(!s.home.join(".config/ghostty/config").exists());
}

#[test]
fn a_tree_pin_covers_every_file_but_package_toml() {
    let s = sandbox();
    let r = friend(&s);
    // The listing `sha256sum` prints for the package, without package.toml.
    let listing = format!("{}  config\n", sha256_of("font-size = 13\n"));
    let tree = sha256_of(&listing);
    r.write(
        "packages/ghostty/package.toml",
        &format!(
            "schema = 1\nname = \"ghostty\"\ndescription = \"Terminal\"\n\n[integrity]\ntree = \"sha256:{tree}\"\n\n[[files]]\ndst = \"~/.config/ghostty/config\"\nsrc = \"config\"\nmode = \"link\"\n"
        ),
    );
    r.commit("tree pin");
    let o = s.run(&["add", "pkg", &format!("{}:ghostty", path_of(&r)), "--yes"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let (code, doc) = s.json("verify", &[]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(check(&doc, "pin")[0]["status"], "ok");

    // A new file in the package changes the tree.
    r.write("packages/ghostty/extra", "x\n");
    r.commit("extra");
    let (code, doc) = s.json("pull", &["--yes"]);
    assert_ne!(code, 0, "{doc:#}");
    assert!(codes(&doc).contains(&"integrity-mismatch".to_string()));
}

#[test]
fn a_pin_that_is_not_a_hash_is_a_mismatch_not_a_crash() {
    let s = sandbox();
    let _r = followed(&s);
    s.write(
        "overrides/packages/ghostty/override.toml",
        "schema = 1\n[integrity]\n\"config\" = \"sha256:abc\"\n\"../x\" = \"sha256:abc\"\n",
    );
    let (code, doc) = s.json("verify", &[]);
    assert_eq!(code, 2, "{doc:#}");
    let pins = check(&doc, "pin");
    assert_eq!(pins.len(), 2);
    assert!(pins.iter().all(|p| p["status"] == "mismatch"));
}
