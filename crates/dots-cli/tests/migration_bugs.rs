//! Regressions from a real migration (docs/bugs.md 48-56): the real binary in a `--home`
//! sandbox, temp dirs only.
#![cfg_attr(not(unix), allow(dead_code, unused_imports))]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

struct Sb {
    tmp: tempfile::TempDir,
    home: PathBuf,
    root: PathBuf,
    machine: PathBuf,
}

struct Out {
    stdout: String,
    stderr: String,
    code: i32,
}

fn write(p: &Path, text: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

/// Packages `(name, body after the header)` in bundle `all`; `machine_extra` is appended to
/// machine.toml.
fn sandbox(pkgs: &[(&str, &str)], machine_extra: &str) -> Sb {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("repo");
    write(&root.join("dots.toml"), "schema = 1\nname = \"t\"\n");
    let mut names = Vec::new();
    for (name, body) in pkgs {
        names.push(format!("\"{name}\""));
        write(
            &root.join(format!("packages/{name}/package.toml")),
            &format!("schema = 1\nname = \"{name}\"\n{body}"),
        );
    }
    write(
        &root.join("bundles/all.toml"),
        &format!("schema = 1\npackages = [{}]\n", names.join(", ")),
    );
    let home = tmp.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let machine = tmp.path().join("machine.toml");
    write(
        &machine,
        &format!(
            "schema = 1\nroot = {:?}\nbundles = [\"all\"]\n{machine_extra}",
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

const LINK: &str = "[[files]]\nsrc = \"files/aliases\"\ndst = \"{home}/.aliases\"\n";

/// Bug 48: lint and plan both refuse a `[[files]]` entry whose `src` is not in the package.
#[test]
fn lint_and_plan_reject_a_missing_source() {
    let b = sandbox(&[("shellcfg", LINK)], "");
    let o = run(&b, &["lint", "--color", "never"]);
    assert_eq!(o.code, 1, "{}{}", o.stdout, o.stderr);
    assert!(o.stderr.contains("file-source-missing"), "{}", o.stderr);
    assert!(o.stderr.contains("files/aliases"), "{}", o.stderr);

    let o = run(&b, &["plan", "--color", "never"]);
    assert!(o.stdout.contains("[FAIL]"), "{}{}", o.stdout, o.stderr);
    let o = run(&b, &["plan", "--json"]);
    let v: serde_json::Value = serde_json::from_str(&o.stdout).unwrap();
    let f = &v["data"]["files"][0];
    assert_eq!(f["action"], "failed", "{v}");
    assert!(
        f["detail"].as_str().unwrap().contains("files/aliases"),
        "{v}"
    );

    // With the source present both are clean.
    write(&b.root.join("packages/shellcfg/files/aliases"), "x\n");
    let o = run(&b, &["lint", "--color", "never"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let o = run(&b, &["plan", "--color", "never"]);
    assert!(o.stdout.contains(".aliases"), "{}{}", o.stdout, o.stderr);
}

/// Bug 49: declarative provider tables reject unknown keys like built-in ones do, listing the
/// valid keys (`repo` is a common slip for `source`), in packages and in `dots.toml`.
#[test]
fn declarative_provider_tables_reject_unknown_keys() {
    let b = sandbox(
        &[("dash", "[providers.gh-ext]\nrepo = \"dlvhdr/gh-dash\"\n")],
        "",
    );
    write(
        &b.root.join("dots.toml"),
        "schema = 1\nname = \"t\"\n[providers]\nuse = [\"gh-ext\"]\n",
    );
    let o = run(&b, &["lint", "--color", "never"]);
    assert_eq!(o.code, 1, "{}{}", o.stdout, o.stderr);
    assert!(o.stderr.contains("schema-unknown-key"), "{}", o.stderr);
    assert!(o.stderr.contains("`repo`"), "{}", o.stderr);
    assert!(
        o.stderr.contains("source"),
        "valid keys are listed: {}",
        o.stderr
    );
    assert!(o.stderr.contains("package.toml:"), "{}", o.stderr);

    // The right key passes.
    write(
        &b.root.join("packages/dash/package.toml"),
        "schema = 1\nname = \"dash\"\n[providers.gh-ext]\nsource = \"dlvhdr/gh-dash\"\n",
    );
    let o = run(&b, &["lint", "--color", "never"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);

    // An override table in dots.toml takes definition keys only.
    write(
        &b.root.join("dots.toml"),
        "schema = 1\nname = \"t\"\n[providers]\nuse = [\"gh-ext\"]\n[providers.gh-ext]\nbatch = false\nrepo = \"x\"\n",
    );
    let o = run(&b, &["lint", "--color", "never"]);
    assert_eq!(o.code, 1, "{}{}", o.stdout, o.stderr);
    assert!(o.stderr.contains("dots.toml:7"), "{}", o.stderr);
}

/// Bug 55: `show` and `why` take both spellings of a package, `zsh` and `pkg:zsh`; a bare name
/// that is both a package and a bundle is ambiguous and says how to choose.
#[test]
fn show_and_why_accept_bare_and_prefixed_package_names() {
    let b = sandbox(&[("zsh", "")], "");
    for args in [
        ["show", "zsh"],
        ["show", "pkg:zsh"],
        ["why", "zsh"],
        ["why", "pkg:zsh"],
    ] {
        let o = run(&b, &args);
        assert_eq!(o.code, 0, "{args:?}: {}{}", o.stdout, o.stderr);
        assert!(o.stdout.contains("zsh"), "{args:?}: {}", o.stdout);
    }
    let o = run(&b, &["show", "nope"]);
    assert_ne!(o.code, 0);
    assert!(o.stderr.contains("address-invalid"), "{}", o.stderr);
    // `all` is only a bundle: `show all` is the bundle.
    let o = run(&b, &["show", "all"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    // A name that is both.
    write(
        &b.root.join("packages/all/package.toml"),
        "schema = 1\nname = \"all\"\n",
    );
    let o = run(&b, &["show", "all"]);
    assert_ne!(o.code, 0);
    assert!(
        o.stderr.contains("pkg:all") && o.stderr.contains("bundle:all"),
        "{}",
        o.stderr
    );
}

/// Bug 54: `plan <pkg>` for a package the profile does not reach says so and how to include
/// it, instead of "Nothing to do".
#[test]
fn plan_for_a_package_outside_the_profile_says_so() {
    let b = sandbox(&[("a", "")], "");
    write(
        &b.root.join("packages/stray/package.toml"),
        "schema = 1\nname = \"stray\"\n",
    );
    let o = run(&b, &["plan", "stray", "--color", "never"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    assert!(!o.stdout.contains("Nothing to do"), "{}", o.stdout);
    assert!(
        o.stdout
            .contains("`stray` is not in this machine's profile"),
        "{}",
        o.stdout
    );
    assert!(o.stderr.contains("`bundles`"), "{}", o.stderr);
    // An unrestricted plan and a package that is in the profile are unchanged.
    let o = run(&b, &["plan", "a", "--color", "never"]);
    assert!(o.stdout.contains("Nothing to do"), "{}", o.stdout);
}

/// Bug 53: the spec lets `[facts]` override `sudo`, `gui` and `wsl` only; `os`, `distro` and
/// `arch` are not accepted silently any more.
#[test]
fn ignored_fact_overrides_warn() {
    let b = sandbox(
        &[("a", "")],
        "[facts]\nos = \"linux\"\ndistro = \"ubuntu\"\ngui = false\nwsl = \"yes\"\n",
    );
    let o = run(&b, &["lint", "--color", "never"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    for k in ["`[facts] os`", "`[facts] distro`", "`[facts] wsl`"] {
        assert!(o.stderr.contains(k), "{k}: {}", o.stderr);
    }
    assert!(o.stderr.contains("facts-override-ignored"), "{}", o.stderr);
    assert!(!o.stderr.contains("`[facts] gui`"), "{}", o.stderr);
    // `os` is the detected one with and without the ignored override.
    let plain = sandbox(&[("a", "")], "");
    let with = run(&b, &["facts", "--json"]);
    let without = run(&plain, &["facts", "--json"]);
    let os = |o: &Out| {
        let v: serde_json::Value = serde_json::from_str(&o.stdout).unwrap();
        v.to_string().matches("\"os\"").count()
    };
    assert_eq!(os(&with), os(&without));
}
