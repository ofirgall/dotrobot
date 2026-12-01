//! Task 2.3 (add-sharing): patch layers over followed files and `dots adopt --as-patch`, against
//! local fixture remotes. No network; every run uses a `--home` sandbox.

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
    let root = tmp.path().canonicalize().unwrap();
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

impl Out {
    fn all(&self) -> String {
        format!("{}{}", self.stdout, self.stderr)
    }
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

    fn json(&self, args: &[&str]) -> (i32, Value) {
        let mut a = args.to_vec();
        a.push("--json");
        let o = self.run(&a);
        let doc: Value = serde_json::from_str(&o.stdout)
            .unwrap_or_else(|e| panic!("{e}: {}\n{}", o.stdout, o.stderr));
        (o.code, doc)
    }

    /// `--json` output, checked against the command's schema.
    fn json_valid(&self, args: &[&str]) -> (i32, Value) {
        let (code, doc) = self.json(args);
        validate(args[0], &doc);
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

    fn home_read(&self, rel: &str) -> String {
        std::fs::read_to_string(self.home.join(rel)).unwrap_or_default()
    }

    fn is_link(&self, rel: &str) -> bool {
        std::fs::symlink_metadata(self.home.join(rel)).is_ok_and(|m| m.file_type().is_symlink())
    }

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

const RC: &str =
    "# friend's zshrc\nexport EDITOR=vim\nalias ll='ls -l'\nalias la='ls -a'\nexport PAGER=less\n";
const PROFILE: &str = "export LANG=C\n";

/// A friend's repo with a `shell` package of two linked files, followed through bundle `all`.
fn followed(s: &Sandbox) -> GitRepo {
    let r = s.remote("friend");
    r.write_dots_repo();
    r.write("bundles/all.toml", "schema = 1\npackages = [\"shell\"]\n");
    r.write(
        "packages/shell/package.toml",
        "schema = 1\nname = \"shell\"\n\n[[files]]\ndst = \"~/.zshrc\"\nsrc = \"rc\"\nmode = \"link\"\n\n[[files]]\ndst = \"~/.zprofile\"\nsrc = \"profile\"\nmode = \"link\"\n",
    );
    r.write("packages/shell/rc", RC);
    r.write("packages/shell/profile", PROFILE);
    r.commit("first");
    let o = s.run(&[
        "add",
        "bundle",
        &format!("{}:all", r.dir.display()),
        "--yes",
    ]);
    assert_eq!(o.code, 0, "{}", o.all());
    r
}

const PATCH_REL: &str = "overrides/packages/shell/files/home/.zshrc.patch";
const EDITOR_PATCH: &str = "--- a/.zshrc\n+++ b/.zshrc\n@@ -1,3 +1,3 @@\n # friend's zshrc\n-export EDITOR=vim\n+export EDITOR=nvim\n alias ll='ls -l'\n";

#[test]
fn a_patch_layers_over_a_followed_file() {
    let s = sandbox();
    followed(&s);
    s.write(PATCH_REL, EDITOR_PATCH);
    let o = s.run(&["apply", "--yes"]);
    assert_eq!(o.code, 0, "{}", o.all());
    let rc = s.home_read(".zshrc");
    assert!(rc.contains("export EDITOR=nvim\n"), "{rc}");
    assert!(!rc.contains("EDITOR=vim"), "{rc}");
    assert!(rc.contains("alias la='ls -a'"), "{rc}");
    // The unpatched file is still a link into the checkout.
    assert!(s.is_link(".zprofile"));
}

const STALE_PATCH: &str = "@@ -1,3 +1,3 @@\n # friend's zshrc\n-export EDITOR=emacs\n+export EDITOR=nvim\n alias ll='ls -l'\n";

#[test]
fn a_patch_that_does_not_apply_writes_nothing_of_its_package() {
    let s = sandbox();
    followed(&s);
    s.write(PATCH_REL, STALE_PATCH);
    let o = s.run(&["apply", "--yes"]);
    assert_ne!(o.code, 0, "{}", o.all());
    let all = o.all();
    assert!(all.contains("patch-does-not-apply"), "{all}");
    assert!(
        all.contains(".zshrc.patch") && all.contains("hunk 1"),
        "{all}"
    );
    // Neither file of the package was written, not even the one with no patch.
    assert!(!s.home.join(".zshrc").exists(), "{all}");
    assert!(!s.home.join(".zprofile").exists(), "{all}");
}

fn pull(s: &Sandbox, args: &[&str]) -> (i32, Value) {
    let mut a = vec!["pull"];
    a.extend_from_slice(args);
    s.json_valid(&a)
}

#[test]
fn a_patch_that_goes_stale_on_pull_stops_it_and_changes_nothing() {
    let s = sandbox();
    let r = followed(&s);
    s.write(PATCH_REL, EDITOR_PATCH);
    assert_eq!(s.run(&["apply", "--yes"]).code, 0);
    let (lock, shown) = (s.read("dots.lock"), s.home_read(".zshrc"));
    assert!(shown.contains("EDITOR=nvim"), "{shown}");

    // The friend rewrites the line the patch removes (and touches the other file too).
    r.write("packages/shell/rc", &RC.replace("EDITOR=vim", "EDITOR=hx"));
    r.write("packages/shell/profile", "export LANG=C.UTF-8\n");
    r.commit("hx");
    let (code, doc) = pull(&s, &["--yes"]);
    assert_ne!(code, 0, "{doc:#}");
    let all = doc["errors"].to_string();
    assert!(all.contains("patch-does-not-apply"), "{all}");
    assert!(
        all.contains(".zshrc.patch") && all.contains("hunk 1"),
        "{all}"
    );
    assert_eq!(s.read("dots.lock"), lock);
    assert_eq!(s.home_read(".zshrc"), shown);
    assert_eq!(s.home_read(".zprofile"), PROFILE);

    // Re-making the patch against the new text lets the pull through.
    s.write(
        PATCH_REL,
        &EDITOR_PATCH.replace("-export EDITOR=vim", "-export EDITOR=hx"),
    );
    let (code, doc) = pull(&s, &["--yes"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(s.run(&["apply", "--yes"]).code, 0);
    assert!(s.home_read(".zshrc").contains("EDITOR=nvim"));
    assert_eq!(s.home_read(".zprofile"), "export LANG=C.UTF-8\n");
}

#[test]
fn a_pull_that_leaves_the_patched_lines_alone_goes_through() {
    let s = sandbox();
    let r = followed(&s);
    s.write(PATCH_REL, EDITOR_PATCH);
    assert_eq!(s.run(&["apply", "--yes"]).code, 0);
    r.write("packages/shell/rc", &format!("{RC}export NEW=1\n"));
    r.commit("append");
    let (code, doc) = pull(&s, &["--yes"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(s.run(&["apply", "--yes"]).code, 0);
    let rc = s.home_read(".zshrc");
    assert!(rc.contains("EDITOR=nvim") && rc.contains("export NEW=1"), "{rc}");
}
