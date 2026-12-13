//! package-categories 3 and 4: sources that keep items in category folders, and where `add
//! --copy` and `eject` write new items (`--category`, default `flat`).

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

fn path_of(r: &GitRepo) -> String {
    dots_core::paths::slashed(&r.dir)
}

/// A source that keeps `ghostty` at `packages/term/ghostty/`, `fd` and a bundle `cli` over them,
/// and a bundle `mac` at `bundles/desktop/mac.toml`.
fn categorized_source(s: &Sandbox) -> GitRepo {
    let r = s.remote("them");
    r.write("dots.toml", "schema = 1\nname = \"them\"\n");
    r.write(
        "packages/term/ghostty/package.toml",
        "schema = 1\nname = \"ghostty\"\ndescription = \"Terminal\"\n\n[[files]]\ndst = \"~/.config/ghostty/config\"\nsrc = \"config\"\nmode = \"link\"\n",
    );
    r.write("packages/term/ghostty/config", "font-size = 13\n");
    r.write(
        "packages/cli/fd/package.toml",
        "schema = 1\nname = \"fd\"\ndescription = \"find\"\n",
    );
    r.write(
        "bundles/desktop/mac.toml",
        "schema = 1\ndescription = \"Mac\"\npackages = [\"ghostty\"]\n",
    );
    r.write(
        "bundles/cli.toml",
        "schema = 1\ndescription = \"CLI\"\npackages = [\"fd\"]\n",
    );
    r.commit("first");
    r
}

#[test]
fn copy_from_a_categorized_source_records_the_real_origin_path() {
    let s = sandbox();
    let r = categorized_source(&s);
    let src = format!("{}:ghostty", path_of(&r));
    let (code, doc) = s.add_json(&["add", "pkg", &src, "--copy", "--yes"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(s.read("packages/flat/ghostty/config"), "font-size = 13\n");
    let toml = s.read("packages/flat/ghostty/package.toml");
    assert!(toml.contains("path = \"packages/term/ghostty\""), "{toml}");
    let tree = r.git(&["rev-parse", "HEAD:packages/term/ghostty"]);
    assert!(toml.contains(&format!("tree = \"{tree}\"")), "{toml}");
    assert_eq!(s.run(&["lint"]).code, 0);
}

#[test]
fn copy_into_a_category() {
    let s = sandbox();
    let r = categorized_source(&s);
    let src = format!("{}:ghostty", path_of(&r));
    let (code, doc) = s.add_json(&["add", "pkg", &src, "--copy", "--category", "term", "--yes"]);
    assert_eq!(code, 0, "{doc:#}");
    assert!(s.repo.join("packages/term/ghostty/package.toml").is_file());
    assert!(!s.repo.join("packages/flat").exists());
    let src = format!("{}:cli", path_of(&r));
    let (code, doc) = s.add_json(&[
        "add",
        "bundle",
        &src,
        "--copy",
        "--category",
        "a/b",
        "--yes",
    ]);
    assert_eq!(code, 0, "{doc:#}");
    assert!(s.repo.join("bundles/a/b/cli.toml").is_file());
    assert!(s.repo.join("packages/a/b/fd/package.toml").is_file());
    assert_eq!(s.run(&["lint"]).code, 0);
}

#[test]
fn an_invalid_category_is_a_usage_error() {
    let s = sandbox();
    let r = categorized_source(&s);
    let src = format!("{}:ghostty", path_of(&r));
    for bad in ["../x", "", "a//b", "/abs", ".hidden", "a/./b", "."] {
        let o = s.run(&["add", "pkg", &src, "--copy", "--category", bad, "--yes"]);
        assert_eq!(o.code, 64, "{bad:?}: {}{}", o.stdout, o.stderr);
        assert!(o.stderr.contains("--category"), "{bad:?}: {}", o.stderr);
    }
    assert!(!s.repo.join("packages").exists());
}

#[test]
fn a_name_in_a_category_clashes_with_a_copy() {
    let s = sandbox();
    let r = categorized_source(&s);
    s.write(
        "packages/cli/fd/package.toml",
        "schema = 1\nname = \"fd\"\n",
    );
    let src = format!("{}:fd", path_of(&r));
    let (code, doc) = s.add_json(&["add", "pkg", &src, "--copy", "--yes"]);
    assert_ne!(code, 0);
    assert_eq!(codes(&doc), ["name-collision"]);
    let msg = doc["errors"][0]["message"].as_str().unwrap();
    assert!(msg.contains("packages/cli/fd/package.toml"), "{msg}");
}

#[test]
fn a_followed_categorized_bundle_contributes_its_name() {
    let s = sandbox();
    let r = categorized_source(&s);
    let src = format!("{}:mac", path_of(&r));
    let (code, doc) = s.add_json(&["add", "bundle", &src, "--yes"]);
    assert_eq!(code, 0, "{doc:#}");
    assert!(!s.repo.join("bundles").exists());
    let lock = s.read("dots.lock");
    let blob = r.git(&["rev-parse", "HEAD:bundles/desktop/mac.toml"]);
    assert!(lock.contains(":bundle:mac"), "{lock}");
    assert!(lock.contains(&blob), "{lock}");
    let why = s.run(&["why", "ghostty"]);
    assert_eq!(why.code, 0, "{}{}", why.stdout, why.stderr);
    // The source moves nothing: pull sees the item at its category path.
    let pull = s.run(&["pull", "--dry-run"]);
    assert_eq!(pull.code, 0, "{}{}", pull.stdout, pull.stderr);
    assert!(!pull.stdout.contains("removed"), "{}", pull.stdout);
}

#[test]
fn eject_writes_to_flat_by_default_and_to_a_category_when_asked() {
    let s = sandbox();
    let r = categorized_source(&s);
    let o = s.run(&["add", "bundle", &format!("{}:cli", path_of(&r)), "--yes"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let (code, doc) = s.json(&["eject", "bundle:cli"]);
    assert_eq!(code, 0, "{doc:#}");
    assert!(s.repo.join("bundles/flat/cli.toml").is_file());
    let (code, doc) = s.json(&["eject", "pkg:fd", "--category", "tools/cli"]);
    assert_eq!(code, 0, "{doc:#}");
    assert!(s.repo.join("packages/tools/cli/fd/package.toml").is_file());
    let toml = s.read("packages/tools/cli/fd/package.toml");
    assert!(toml.contains("path = \"packages/cli/fd\""), "{toml}");
    assert_eq!(s.run(&["lint"]).code, 0);
}
