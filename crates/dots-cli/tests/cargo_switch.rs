//! A package moving from the `cargo` provider to `git` with a build step, through the real
//! binary, a fake `cargo` and a real local git remote. Removing the old cargo copy is skipped
//! when the build reinstalled the same crate from a path (cargo then records the path install
//! under the same name, so `cargo uninstall` would remove the freshly built binary).
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use dots_testkit::GitRepo;

struct Sb {
    tmp: tempfile::TempDir,
    home: PathBuf,
    root: PathBuf,
    machine: PathBuf,
    url: String,
}

fn write(p: &Path, text: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

const PKG: &str = "ez-workspaces";

fn cargo_pkg(url: &str) -> String {
    format!("schema = 1\nname = \"{PKG}\"\n[providers.cargo]\ngit = {url:?}\n")
}

fn git_pkg(url: &str, build: &str) -> String {
    format!(
        "schema = 1\nname = \"{PKG}\"\n[providers.git]\nurl = {url:?}\ndst = \"~/workspace/ez\"\nbranch = \"main\"\nbuild = {build:?}\nshell = \"sh\"\n"
    )
}

/// The fake cargo logs its argv. `install --git` records a git-source install and creates the
/// `ez` binary; `install --path` records a path install of the same crate (replacing the git
/// record) and creates the binary; `uninstall` removes the record and the binary.
fn sandbox() -> Sb {
    let tmp = tempfile::tempdir().unwrap();
    let remote = GitRepo::init(&tmp.path().join("remote"));
    remote.write("f", "1");
    remote.commit("one");
    let url = remote.dir.display().to_string();
    let root = tmp.path().join("repo");
    write(&root.join("dots.toml"), "schema = 1\nname = \"t\"\n");
    write(
        &root.join(format!("packages/{PKG}/package.toml")),
        &cargo_pkg(&url),
    );
    write(
        &root.join("bundles/all.toml"),
        &format!("schema = 1\npackages = [\"{PKG}\"]\n"),
    );
    let home = tmp.path().join("home");
    let cargo = home.join(".cargo/bin/cargo");
    let h = home.display();
    write(
        &cargo,
        &format!(
            r#"#!/bin/sh
echo "$@" >> "{h}/argv.log"
rec="{h}/.cargo/.crates2.json"
bin="{h}/.cargo/bin/ez"
case "$1" in
  install)
    case "$*" in
      *--path*) src="path+file://$PWD" ;;
      *) src="git+{url}#abc1234abc1234abc1234abc1234abc1234abc12" ;;
    esac
    printf '{{"installs":{{"{PKG} 0.1.0 (%s)":{{"bins":["ez"]}}}}}}' "$src" > "$rec"
    echo bin > "$bin" ;;
  uninstall)
    printf '{{"installs":{{}}}}' > "$rec"
    rm -f "$bin" ;;
esac
exit 0
"#,
        ),
    );
    std::fs::set_permissions(&cargo, std::fs::Permissions::from_mode(0o755)).unwrap();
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
        url,
    }
}

fn run(b: &Sb, args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_dots"))
        .env_clear()
        .envs(dots_testkit::system_env())
        .env("PATH", dots_testkit::system_path())
        .env("DOTS_PROVIDERS", "cargo,git")
        .env("CARGO_HOME", b.home.join(".cargo"))
        .env("HOME", b.tmp.path().join("sentinel"))
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .current_dir(b.tmp.path())
        .arg("--home")
        .arg(&b.home)
        .arg("--machine-config")
        .arg(&b.machine)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    (
        o.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&o.stdout).into_owned(),
        String::from_utf8_lossy(&o.stderr).into_owned(),
    )
}

fn argv(b: &Sb) -> Vec<String> {
    std::fs::read_to_string(b.home.join("argv.log"))
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect()
}

fn lock_text(b: &Sb) -> String {
    std::fs::read_to_string(b.root.join("dots.lock")).unwrap_or_default()
}

/// Install with cargo, then move the package to git with `build`.
fn switched(build: &str) -> (Sb, (i32, String, String)) {
    let b = sandbox();
    let (code, out, err) = run(&b, &["apply", "--yes"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(b.home.join(".cargo/bin/ez").exists());
    assert!(lock_text(&b).contains("cargo"), "{}", lock_text(&b));
    write(
        &b.root.join(format!("packages/{PKG}/package.toml")),
        &git_pkg(&b.url, build),
    );
    let res = run(&b, &["apply", "--yes"]);
    (b, res)
}

#[test]
fn a_build_that_reinstalls_the_crate_from_a_path_is_not_uninstalled() {
    // Run from the clone, with the fake cargo by its absolute path.
    let (b, (code, out, err)) = switched("$HOME/.cargo/bin/cargo install --locked --path .");
    assert_eq!(code, 0, "{out}{err}");
    let log = argv(&b);
    assert!(
        log.iter().any(|l| l.starts_with("install --locked --path")),
        "{log:?}"
    );
    assert!(
        !log.iter().any(|l| l.starts_with("uninstall")),
        "no cargo uninstall: {log:?}"
    );
    assert!(
        b.home.join(".cargo/bin/ez").exists(),
        "the freshly built binary survives"
    );
    let text = format!("{out}{err}");
    assert!(
        text.contains("the cargo copy was taken over by the new install; not removed"),
        "{text}"
    );
    // The old provider's lock row is gone; the git one is there.
    let lock = lock_text(&b);
    assert!(
        !lock.contains("provider = \"cargo\"") && lock.contains("git"),
        "{lock}"
    );
    // The run is settled: nothing left to do.
    let (code, out, err) = run(&b, &["todo"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(!out.contains("remove the old"), "{out}");
}

#[test]
fn a_normal_switch_still_uninstalls_the_old_cargo_copy() {
    let (b, (code, out, err)) = switched("echo built >> $HOME/marker");
    assert_eq!(code, 0, "{out}{err}");
    let log = argv(&b);
    assert!(
        log.iter().any(|l| l == &format!("uninstall {PKG}")),
        "{log:?}"
    );
    assert!(!b.home.join(".cargo/bin/ez").exists());
    assert!(!lock_text(&b).contains("provider = \"cargo\""));
    assert!(!format!("{out}{err}").contains("taken over"), "{out}{err}");
}
