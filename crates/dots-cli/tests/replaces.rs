//! package-resolution "Binary collisions" (v1.0.1): a package that another selected package
//! `replaces` is uninstalled when dots installed it, and left (and reported) when it did not.
//! Through the real binary in a `--home` sandbox with script packages; no package manager is
//! touched.
#![cfg_attr(not(unix), allow(dead_code, unused_imports))]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

struct Sb {
    tmp: tempfile::TempDir,
    home: PathBuf,
    root: PathBuf,
    machine: PathBuf,
}

fn write(p: &Path, text: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, dots_testkit::bash_on_windows(text)).unwrap();
}

/// A script package: installed while `$HOME/<name>.installed` exists.
fn script(name: &str, extra: &str) -> String {
    format!(
        "schema = 1\nname = \"{name}\"\n{extra}\n[providers.script]\ncheck = \"test -f $HOME/{name}.installed\"\nversion = \"echo 1.0.0\"\ninstall = \"touch $HOME/{name}.installed\"\nuninstall = \"rm -f $HOME/{name}.installed\"\n"
    )
}

fn set_repo(b: &Sb, pkgs: &[(&str, &str)]) {
    let mut names = Vec::new();
    for (n, extra) in pkgs {
        names.push(format!("\"{n}\""));
        write(
            &b.root.join(format!("packages/{n}/package.toml")),
            &script(n, extra),
        );
    }
    write(
        &b.root.join("bundles/all.toml"),
        &format!("schema = 1\npackages = [{}]\n", names.join(", ")),
    );
}

fn sandbox() -> Sb {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("repo");
    write(&root.join("dots.toml"), "schema = 1\nname = \"t\"\n");
    let home = tmp.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let machine = tmp.path().join("machine.toml");
    write(
        &machine,
        &format!(
            "schema = 1\nroot = {:?}\nbundles = [\"all\"]\n",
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

struct Out {
    stdout: String,
    stderr: String,
    code: i32,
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

fn json(o: &Out) -> Value {
    serde_json::from_str(&o.stdout).unwrap_or_else(|e| panic!("{e}: {} {}", o.stdout, o.stderr))
}

fn has(b: &Sb, name: &str) -> bool {
    b.home.join(format!("{name}.installed")).exists()
}

fn state_dir(b: &Sb) -> PathBuf {
    b.home.join(".local/state/dots")
}

fn state(b: &Sb) -> Value {
    serde_json::from_str(&std::fs::read_to_string(state_dir(b).join("state.json")).unwrap())
        .unwrap()
}

fn journal(b: &Sb) -> Vec<Value> {
    std::fs::read_to_string(state_dir(b).join("journal.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

/// dots installs `vim`; then the repo gains `neovim`, which replaces it.
fn dots_installed_vim() -> Sb {
    let b = sandbox();
    set_repo(&b, &[("vim", "")]);
    let o = run(&b, &["apply", "--yes"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    assert!(has(&b, "vim"));
    set_repo(&b, &[("vim", ""), ("neovim", "replaces = [\"vim\"]")]);
    b
}

#[test]
#[cfg(unix)]
fn plan_and_dry_run_show_the_removal_with_its_reason_and_change_nothing() {
    let b = dots_installed_vim();
    let o = run(&b, &["plan"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    assert!(
        o.stdout.contains("vim") && o.stdout.contains("replaced by neovim"),
        "{}",
        o.stdout
    );
    let o = run(&b, &["apply", "--dry-run", "--json"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let plan = &json(&o)["data"]["plan"];
    assert_eq!(plan["replaced"][0]["package"], "vim", "{plan}");
    assert_eq!(plan["replaced"][0]["reason"], "replaced by neovim");
    assert!(
        has(&b, "vim") && !has(&b, "neovim"),
        "a dry run changes nothing"
    );
}

#[test]
#[cfg(unix)]
fn apply_installs_the_replacement_then_uninstalls_what_dots_installed() {
    let b = dots_installed_vim();
    // Without --yes there is nothing to confirm on: it asks, and declines on no terminal.
    let o = run(&b, &["apply"]);
    assert_ne!(o.code, 0, "{}{}", o.stdout, o.stderr);
    assert!(has(&b, "vim") && !has(&b, "neovim"));

    let o = run(&b, &["apply", "--yes"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    assert!(has(&b, "neovim"));
    assert!(!has(&b, "vim"), "vim was uninstalled");
    // Ledger and journal.
    assert!(state(&b)["packages"].get("vim").is_none());
    assert!(state(&b)["packages"].get("neovim").is_some());
    let j = journal(&b);
    let install = j
        .iter()
        .position(|e| e["pkg"] == "neovim" && e["op"] == "install")
        .expect("neovim install");
    let remove = j
        .iter()
        .position(|e| e["pkg"] == "vim" && e["op"] == "remove")
        .expect("vim remove");
    assert!(install < remove, "install first, then remove");
    assert_eq!(j[remove]["reason"], "replaced by neovim");
    // Settled: nothing left to do.
    let o = run(&b, &["apply", "--yes", "--json"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    assert!(json(&o)["data"]["plan"]["replaced"].is_null());
}

#[test]
#[cfg(unix)]
fn a_replaced_package_dots_did_not_install_stays_and_is_reported() {
    let b = sandbox();
    // Already on the machine, with no record that dots put it there.
    write(&b.home.join("vim.installed"), "");
    set_repo(&b, &[("vim", ""), ("neovim", "replaces = [\"vim\"]")]);
    let o = run(&b, &["plan"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    assert!(o.stdout.contains("vim"), "{}", o.stdout);
    let o = run(&b, &["plan", "--json"]);
    let d = json(&o);
    let r = &d["data"]["replaced"][0];
    assert_eq!(r["package"], "vim", "{d}");
    assert_eq!(r["removes"], false);
    assert!(r["keep"].is_string(), "{r}");
    let o = run(&b, &["apply", "--yes"]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    assert!(has(&b, "neovim"));
    assert!(has(&b, "vim"), "left alone");
    assert!(
        journal(&b)
            .iter()
            .all(|e| !(e["pkg"] == "vim" && e["op"] == "remove"))
    );
}
