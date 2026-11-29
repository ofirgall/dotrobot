//! The `[env] vars` of active packages reach provider subprocesses, not only the shells
//! (environment spec: "Same env during runs"). A package that contributes only variables (an
//! `npm-prefix` package setting `NPM_CONFIG_PREFIX`) counts as much as one that adds to PATH.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

struct Sb {
    tmp: tempfile::TempDir,
    home: PathBuf,
    machine: PathBuf,
}

fn write(p: &Path, text: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, dots_testkit::bash_on_windows(text)).unwrap();
}

fn sandbox(env_table: &str) -> Sb {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("repo");
    write(&root.join("dots.toml"), "schema = 1\nname = \"t\"\n");
    // A meta package that only contributes variables.
    write(
        &root.join("packages/prefix/package.toml"),
        &format!("schema = 1\nname = \"prefix\"\n{env_table}"),
    );
    // `check` and `install` both look at the variable the package above sets.
    write(
        &root.join("packages/tool/package.toml"),
        r#"schema = 1
name = "tool"
[providers.script]
check = "test -f \"$PFX_DIR/tool.ok\""
version = "echo 1.0.0"
install = "echo \"$PFX_DIR\" > $HOME/install.saw; mkdir -p \"$PFX_DIR\"; touch \"$PFX_DIR/tool.ok\" $HOME/tool.ran"
"#,
    );
    write(
        &root.join("bundles/all.toml"),
        "schema = 1\npackages = [\"prefix\", \"tool\"]\n",
    );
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
    Sb { tmp, home, machine }
}

fn run(b: &Sb, real_env: &[(&str, &str)], args: &[&str]) -> (i32, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_dots"))
        .env_clear()
        .envs(dots_testkit::system_env())
        .env("PATH", dots_testkit::system_path())
        .env("DOTS_PROVIDERS", "script")
        .env("HOME", b.tmp.path().join("sentinel"))
        .envs(real_env.iter().copied())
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
        format!(
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        ),
    )
}

#[test]
fn a_vars_only_package_reaches_the_installed_query() {
    let b = sandbox("[env]\nvars = { PFX_DIR = \"~/pfx\" }\n");
    // What the package's variable points at already holds the tool: it is installed, so the
    // apply must not run its install.
    write(&b.home.join("pfx/tool.ok"), "");
    let (code, out) = run(&b, &[], &["apply", "--yes", "--packages-only"]);
    assert_eq!(code, 0, "{out}");
    assert!(!b.home.join("tool.ran").exists(), "{out}");
}

#[test]
fn the_package_value_wins_over_the_real_environment_like_env_sh_does() {
    let b = sandbox("[env]\nvars = { PFX_DIR = \"~/pfx\" }\n");
    write(&b.home.join("pfx/tool.ok"), "");
    // The shell would source env.sh over this value, so providers see the package's.
    let (code, out) = run(
        &b,
        &[("PFX_DIR", "/nonexistent")],
        &["apply", "--yes", "--packages-only"],
    );
    assert_eq!(code, 0, "{out}");
    assert!(!b.home.join("tool.ran").exists(), "{out}");
}

#[test]
fn installs_see_the_variable_too() {
    let b = sandbox("[env]\nvars = { PFX_DIR = \"~/pfx\" }\n");
    let (code, out) = run(&b, &[], &["apply", "--yes", "--packages-only"]);
    assert_eq!(code, 0, "{out}");
    assert!(b.home.join("tool.ran").exists(), "{out}");
    let saw = std::fs::read_to_string(b.home.join("install.saw")).unwrap();
    assert_eq!(saw.trim(), b.home.join("pfx").display().to_string());
}
