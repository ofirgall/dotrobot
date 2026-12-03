//! Task 1.4 (add-sharing): the real-machine preview of `dots add`. Fixture remotes (`GitRepo`),
//! `--home` sandboxes, and a fake `brew` on PATH that answers only the read-only `info` query
//! and logs every call. Nothing here touches the real machine.
#![cfg_attr(not(unix), allow(dead_code, unused_imports))]

use std::path::{Path, PathBuf};
use std::process::Command;

use dots_testkit::GitRepo;
use serde_json::Value;

struct Sandbox {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    home: PathBuf,
    repo: PathBuf,
    brew_log: PathBuf,
    installed: PathBuf,
    prefix: PathBuf,
}

/// Answers `info --json=v2 --installed` from `$BREW_INSTALLED`; every call is logged.
const FAKE_BREW: &str = r#"#!/bin/sh
echo "$*" >> "$BREW_LOG"
case "$*" in
  *--installed*) cat "$BREW_INSTALLED"; exit 0 ;;
  info*) echo '{"formulae":[],"casks":[]}'; exit 0 ;;
esac
exit 0
"#;

#[cfg(unix)]
fn make_exe(path: &Path, text: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(not(unix))]
fn make_exe(_: &Path, _: &str) {}

fn sandbox() -> Sandbox {
    let tmp = tempfile::tempdir().unwrap();
    let root = dots_testkit::canonical(tmp.path());
    let home = root.join("home");
    let repo = home.join("dotfiles");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(repo.join("dots.toml"), "schema = 1\nname = \"mine\"\n").unwrap();
    let prefix = root.join("brew");
    make_exe(&prefix.join("bin/brew"), FAKE_BREW);
    let installed = root.join("installed.json");
    std::fs::write(&installed, "{\"formulae\":[],\"casks\":[]}").unwrap();
    Sandbox {
        brew_log: root.join("brew.log"),
        installed,
        prefix,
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
    /// Tell the fake brew which formulae are installed (`name version`).
    fn brew_has(&self, formulae: &[(&str, &str)]) {
        let list: Vec<String> = formulae
            .iter()
            .map(|(n, v)| {
                format!(
                    "{{\"name\":\"{n}\",\"tap\":\"homebrew/core\",\"versions\":{{\"stable\":\"{v}\"}},\"installed\":[{{\"version\":\"{v}\",\"installed_on_request\":true}}]}}"
                )
            })
            .collect();
        std::fs::write(
            &self.installed,
            format!("{{\"formulae\":[{}],\"casks\":[]}}", list.join(",")),
        )
        .unwrap();
    }

    /// PATH: the sandbox's `~/.local/bin`, brew's bin, then the system.
    fn path(&self) -> String {
        format!(
            "{}:{}:{}",
            self.home.join(".local/bin").display(),
            self.prefix.join("bin").display(),
            dots_testkit::system_path()
        )
    }

    fn run(&self, providers: &str, args: &[&str]) -> Out {
        let out = Command::new(env!("CARGO_BIN_EXE_dots"))
            .env_clear()
            .envs(dots_testkit::system_env())
            .env("PATH", self.path())
            .env("DOTS_PROVIDERS", providers)
            .env("HOME", &self.home)
            .env("HOMEBREW_PREFIX", &self.prefix)
            .env("BREW_LOG", &self.brew_log)
            .env("BREW_INSTALLED", &self.installed)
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

    fn json(&self, providers: &str, args: &[&str]) -> (i32, Value) {
        let mut a = args.to_vec();
        a.push("--json");
        let o = self.run(providers, &a);
        let doc: Value = serde_json::from_str(&o.stdout)
            .unwrap_or_else(|e| panic!("{e}: {}\n{}", o.stdout, o.stderr));
        (o.code, doc)
    }

    fn add_json(&self, providers: &str, args: &[&str]) -> (i32, Value) {
        let (code, doc) = self.json(providers, args);
        validate("add", &doc);
        (code, doc)
    }

    fn read(&self, rel: &str) -> String {
        std::fs::read_to_string(self.repo.join(rel)).unwrap_or_default()
    }

    fn brew_calls(&self) -> String {
        std::fs::read_to_string(&self.brew_log).unwrap_or_default()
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

fn pkg(name: &str, extra: &str) -> String {
    format!("schema = 1\nname = \"{name}\"\n{extra}\n[providers.brew]\n")
}

/// `friend/`: bundle `cli` (fd, ripgrep, fzf, yazi); yazi ships a config file.
fn friend(s: &Sandbox) -> GitRepo {
    let r = s.remote("friend");
    r.write("dots.toml", "schema = 1\nname = \"friend\"\n");
    r.write(
        "bundles/cli.toml",
        "schema = 1\ndescription = \"CLI\"\npackages = [\"fd\", \"ripgrep\", \"fzf\", \"yazi\"]\n",
    );
    r.write("packages/fd/package.toml", &pkg("fd", ""));
    r.write(
        "packages/ripgrep/package.toml",
        &pkg("ripgrep", "bins = [\"rg\"]"),
    );
    r.write("packages/fzf/package.toml", &pkg("fzf", "bins = [\"fzf\"]"));
    r.write(
        "packages/yazi/package.toml",
        &format!(
            "{}\n[[files]]\ndst = \"~/.config/yazi/yazi.toml\"\nsrc = \"yazi.toml\"\nmode = \"copy\"\n",
            pkg("yazi", "")
        ),
    );
    r.write("packages/yazi/yazi.toml", "[manager]\nratio = [1, 4, 3]\n");
    r.commit("first");
    r
}

fn path_of(r: &GitRepo) -> String {
    r.dir.to_string_lossy().into_owned()
}

fn find<'a>(doc: &'a Value, list: &str, key: &str, name: &str) -> &'a Value {
    doc["data"]["preview"][list]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e[key] == name)
        .unwrap_or_else(|| panic!("no {name} in {list}: {doc:#}"))
}

// ------------------------------------------------------------------- the scenarios

#[test]
#[cfg(unix)]
fn existing_unmanaged_install_is_adopted_and_nothing_is_reinstalled() {
    let s = sandbox();
    let r = friend(&s);
    s.brew_has(&[("ripgrep", "14.1.0")]);
    let src = format!("{}:cli", path_of(&r));
    let (code, doc) = s.add_json("brew", &["add", "bundle", &src, "--dry-run"]);
    assert_eq!(code, 0, "{doc:#}");
    let rg = find(&doc, "packages", "name", "ripgrep");
    assert_eq!(rg["verdict"], "adopt", "{rg:#}");
    assert_eq!(rg["have"], "14.1.0");
    assert_eq!(rg["managed"], false);
    assert!(
        rg["note"].as_str().unwrap().contains("outside dots"),
        "{rg:#}"
    );
    assert_eq!(find(&doc, "packages", "name", "fd")["verdict"], "new");
    let counts = &doc["data"]["preview"]["counts"]["packages"];
    assert_eq!(counts["adopt"], 1, "{counts:#}");
    assert_eq!(counts["new"], 3, "{counts:#}");
    assert_eq!(doc["data"]["preview"]["read_only"], true);

    // Read-only: only brew's `info` query ran, and the repo is untouched.
    let calls = s.brew_calls();
    assert!(!calls.is_empty());
    for l in calls.lines() {
        assert!(l.starts_with("info "), "{calls}");
    }
    assert_eq!(s.read("dots.toml"), "schema = 1\nname = \"mine\"\n");
    assert!(!s.repo.join("dots.lock").exists());

    // The text report reads the same.
    let t = s.run(
        "brew",
        &["add", "bundle", &src, "--dry-run", "--color", "never"],
    );
    assert_eq!(t.code, 0, "{}{}", t.stdout, t.stderr);
    assert!(t.stdout.contains("On this machine"), "{}", t.stdout);
    assert!(t.stdout.contains("1 adopt"), "{}", t.stdout);
    assert!(t.stdout.contains("3 new"), "{}", t.stdout);
}

#[test]
#[cfg(unix)]
fn existing_config_that_differs_is_replaced_with_a_diff_and_a_backup() {
    let s = sandbox();
    let r = friend(&s);
    s.brew_has(&[("yazi", "25.1.0")]);
    // Not owned by dots, and different from the bundle's version.
    let existing = s.home.join(".config/yazi/yazi.toml");
    std::fs::create_dir_all(existing.parent().unwrap()).unwrap();
    std::fs::write(&existing, "[manager]\nratio = [1, 2, 3]\n").unwrap();
    let src = format!("{}:cli", path_of(&r));
    let (code, doc) = s.add_json("brew", &["add", "bundle", &src, "--dry-run"]);
    assert_eq!(code, 0, "{doc:#}");
    let f = find(&doc, "files", "dst", "~/.config/yazi/yazi.toml");
    assert_eq!(f["verdict"], "replace", "{f:#}");
    assert!(f["backup"].as_str().unwrap().contains("backup/"), "{f:#}");
    let lines = f["diff"]["lines"].as_array().expect("a diff");
    assert!(
        lines
            .iter()
            .any(|l| l["tag"] == "-" && l["text"].as_str().unwrap().contains("1, 2, 3")),
        "{f:#}"
    );
    assert!(
        lines
            .iter()
            .any(|l| l["tag"] == "+" && l["text"].as_str().unwrap().contains("1, 4, 3")),
        "{f:#}"
    );
    assert_eq!(doc["data"]["preview"]["counts"]["files"]["replace"], 1);
    // The file on disk is untouched.
    assert!(
        std::fs::read_to_string(&existing)
            .unwrap()
            .contains("1, 2, 3")
    );

    let t = s.run(
        "brew",
        &["add", "bundle", &src, "--dry-run", "--color", "never"],
    );
    assert!(t.stdout.contains("replace"), "{}", t.stdout);
    assert!(t.stdout.contains("backed up first"), "{}", t.stdout);
    assert!(t.stdout.contains("1, 4, 3"), "{}", t.stdout);

    // A file that is already as the bundle wants it is `same`, a missing one `new`.
    std::fs::write(&existing, "[manager]\nratio = [1, 4, 3]\n").unwrap();
    let (_, doc) = s.add_json("brew", &["add", "bundle", &src, "--dry-run"]);
    assert_eq!(
        find(&doc, "files", "dst", "~/.config/yazi/yazi.toml")["verdict"],
        "same"
    );
    std::fs::remove_file(&existing).unwrap();
    let (_, doc) = s.add_json("brew", &["add", "bundle", &src, "--dry-run"]);
    assert_eq!(
        find(&doc, "files", "dst", "~/.config/yazi/yazi.toml")["verdict"],
        "new"
    );
}

#[test]
#[cfg(unix)]
fn unknown_copy_of_a_binary_on_path_is_a_shadow_and_exclude_persists() {
    let s = sandbox();
    let r = friend(&s);
    // `~/.local/bin/fzf` exists with no owner; brew would install fzf.
    make_exe(&s.home.join(".local/bin/fzf"), "#!/bin/sh\necho 0.1\n");
    let src = format!("{}:cli", path_of(&r));
    let (code, doc) = s.add_json("brew", &["add", "bundle", &src, "--dry-run"]);
    assert_eq!(code, 0, "{doc:#}");
    let fzf = find(&doc, "packages", "name", "fzf");
    assert_eq!(fzf["verdict"], "shadow", "{fzf:#}");
    assert_eq!(fzf["shadow"]["bin"], "fzf");
    assert_eq!(fzf["shadow"]["path"], "~/.local/bin/fzf");
    assert_eq!(fzf["shadow"]["owner"], Value::Null);
    // ~/.local/bin comes before brew's bin on PATH: the existing copy keeps winning.
    assert_eq!(fzf["shadow"]["wins"], "existing");
    assert_eq!(doc["data"]["preview"]["counts"]["packages"]["shadow"], 1);

    let t = s.run(
        "brew",
        &["add", "bundle", &src, "--dry-run", "--color", "never"],
    );
    assert!(t.stdout.contains("--exclude fzf"), "{}", t.stdout);
    assert!(t.stdout.contains("keeps winning"), "{}", t.stdout);

    // `--exclude` is validated, and persisted on the `[[upstream]]` entry.
    let (code, bad) = s.add_json(
        "brew",
        &["add", "bundle", &src, "--exclude", "nope", "--yes"],
    );
    assert_eq!(code, 1, "{bad:#}");
    assert_eq!(bad["errors"][0]["code"], "add-exclude-unknown");
    let (code, doc) = s.add_json(
        "brew",
        &["add", "bundle", &src, "--exclude", "fzf", "--yes"],
    );
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(doc["data"]["applied"], true);
    assert!(
        doc["data"]["preview"]["skipped"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["name"] == "fzf" && e["reason"] == "excluded"),
        "{doc:#}"
    );
    assert_eq!(doc["data"]["preview"]["counts"]["packages"]["shadow"], 0);
    let toml = s.read("dots.toml");
    assert!(toml.contains("exclude = [\"fzf\"]"), "{toml}");
    // fzf stays off this machine: it is not in the resolved set.
    let (_, plan) = s.json("brew", &["plan"]);
    let text = plan.to_string();
    assert!(
        text.contains("\"ripgrep\"") && !text.contains("\"fzf\""),
        "{text}"
    );
}

#[test]
#[cfg(unix)]
fn a_preview_never_runs_a_script_from_the_source() {
    let s = sandbox();
    let marker = s.root.join("ran");
    let r = s.remote("scripty");
    r.write("dots.toml", "schema = 1\nname = \"scripty\"\n");
    r.write(
        "packages/tool/package.toml",
        &format!(
            "schema = 1\nname = \"tool\"\nbins = [\"tool\"]\n[providers.script]\ncheck = \"touch {m}; false\"\ninstall = \"touch {m}\"\nversion = \"echo 1\"\n",
            m = marker.display()
        ),
    );
    r.commit("first");
    let src = format!("{}:tool", path_of(&r));
    let (code, doc) = s.add_json("brew,script", &["add", "pkg", &src, "--dry-run"]);
    assert_eq!(code, 0, "{doc:#}");
    assert!(!marker.exists(), "the source's check ran during a preview");
    let tool = find(&doc, "packages", "name", "tool");
    assert_eq!(tool["verdict"], "new", "{tool:#}");
    assert_eq!(tool["unchecked"], true, "{tool:#}");
    assert!(!marker.exists());
}

// ------------------------------------------------------- copy and your own bundles

#[test]
#[cfg(unix)]
fn a_copy_previews_the_same_way() {
    let s = sandbox();
    let r = friend(&s);
    s.brew_has(&[("ripgrep", "14.1.0")]);
    let src = format!("{}:cli", path_of(&r));
    let (code, doc) = s.add_json("brew", &["add", "bundle", &src, "--copy", "--dry-run"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(doc["data"]["mode"], "copy");
    assert_eq!(
        find(&doc, "packages", "name", "ripgrep")["verdict"],
        "adopt"
    );
    assert_eq!(find(&doc, "packages", "name", "fd")["verdict"], "new");
    assert!(
        doc["data"]["preview"]["files"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["dst"] == "~/.config/yazi/yazi.toml" && f["verdict"] == "new"),
        "{doc:#}"
    );
    // `--exclude` has no meaning for a copy.
    let (code, bad) = s.add_json(
        "brew",
        &["add", "bundle", &src, "--copy", "--exclude", "fd", "--yes"],
    );
    assert_eq!(code, 1, "{bad:#}");
    assert_eq!(bad["errors"][0]["code"], "add-option-unavailable");
    assert!(!s.repo.join("bundles").exists());
}

#[test]
#[cfg(unix)]
fn add_bundle_without_a_source_enables_your_own_bundle() {
    let s = sandbox();
    std::fs::create_dir_all(s.repo.join("bundles")).unwrap();
    std::fs::create_dir_all(s.repo.join("packages/bat")).unwrap();
    std::fs::write(
        s.repo.join("bundles/dev.toml"),
        "schema = 1\ndescription = \"Dev\"\npackages = [\"bat\"]\n",
    )
    .unwrap();
    std::fs::write(s.repo.join("packages/bat/package.toml"), pkg("bat", "")).unwrap();
    s.brew_has(&[("bat", "0.24.0")]);

    let (code, doc) = s.add_json("brew", &["add", "bundle", "dev", "--dry-run"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(doc["data"]["mode"], "enable");
    assert_eq!(find(&doc, "packages", "name", "bat")["verdict"], "adopt");
    assert!(!s.root.join("machine.toml").exists());

    let (code, doc) = s.add_json("brew", &["add", "bundle", "dev", "--yes"]);
    assert_eq!(code, 0, "{doc:#}");
    assert_eq!(doc["data"]["applied"], true);
    let machine = std::fs::read_to_string(s.root.join("machine.toml")).unwrap();
    assert!(machine.contains("bundles = [\"dev\"]"), "{machine}");
    // Already on: nothing to do.
    let (code, again) = s.add_json("brew", &["add", "bundle", "dev", "--yes"]);
    assert_eq!(code, 0);
    assert_eq!(again["data"]["applied"], false);

    // A name that is not a bundle of yours.
    let (code, bad) = s.add_json("brew", &["add", "bundle", "nope", "--yes"]);
    assert_eq!(code, 1);
    assert_eq!(bad["errors"][0]["code"], "add-item-not-found");
    let (code, bad) = s.add_json("brew", &["add", "bundle", "bat", "--yes"]);
    assert_eq!(code, 1);
    assert_eq!(bad["errors"][0]["code"], "add-wrong-kind");
}
