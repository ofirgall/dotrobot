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
    let o = s.run(&["add", "bundle", &format!("{}:all", r.dir.display()), "--yes"]);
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
