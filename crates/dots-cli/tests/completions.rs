//! Task 7.7: shell completions. The candidate generation is unit-tested in the binary; here the
//! real binary and the real shells are driven in a sandbox (a temporary HOME, the repo through
//! `DOTS_ROOT`). A shell that is not installed skips its test.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::Command;

use tempfile::TempDir;

struct Sandbox {
    _tmp: TempDir,
    home: PathBuf,
    bin: PathBuf,
    repo: PathBuf,
}

fn sandbox() -> Sandbox {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let bin = tmp.path().join("bin");
    let repo = tmp.path().join("repo");
    for d in [
        &home,
        &bin,
        &repo.join("packages/ghostty"),
        &repo.join("bundles"),
    ] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(repo.join("dots.toml"), "").unwrap();
    std::fs::write(
        repo.join("packages/ghostty/package.toml"),
        "name = \"ghostty\"\n",
    )
    .unwrap();
    std::fs::write(repo.join("bundles/terminal.toml"), "").unwrap();
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_dots"), bin.join("dots")).unwrap();
    Sandbox {
        _tmp: tmp,
        home,
        bin,
        repo,
    }
}

impl Sandbox {
    fn command(&self, program: &Path) -> Command {
        let mut c = Command::new(program);
        c.env_clear()
            .env("HOME", &self.home)
            .env("DOTS_ROOT", &self.repo)
            .env("DOTS_PROVIDERS", "none")
            .env("PATH", format!("{}:/usr/bin:/bin", self.bin.display()))
            .current_dir(&self.home);
        c
    }

    fn dots(&self, args: &[&str]) -> (String, i32) {
        let out = self
            .command(Path::new(env!("CARGO_BIN_EXE_dots")))
            .args(args)
            .output()
            .unwrap();
        (
            String::from_utf8_lossy(&out.stdout).into_owned(),
            out.status.code().unwrap(),
        )
    }
}

fn find_shell(name: &str) -> Option<PathBuf> {
    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

#[test]
fn hidden_complete_offers_the_package() {
    let sb = sandbox();
    let (out, code) = sb.dots(&["__complete", "--", "why", "gh"]);
    assert_eq!(code, 0);
    assert_eq!(out, "ghostty\n");
    let (out, _) = sb.dots(&["__complete", "--", "apply", ""]);
    assert_eq!(out, "ghostty\nterminal\n");
}

#[test]
fn hidden_complete_knows_skill_accept_and_its_flags() {
    let sb = sandbox();
    let (out, _) = sb.dots(&["__complete", "--", "skill", ""]);
    assert!(out.lines().any(|l| l == "accept"), "{out}");
    let (out, _) = sb.dots(&["__complete", "--", "skill", "accept", "gh"]);
    assert_eq!(out, "ghostty\n");
    let (out, _) = sb.dots(&["__complete", "--", "skill", "accept", "--a"]);
    assert_eq!(out, "--accept-skills\n");
    // `--yes` is accepted but never offered: it does not accept a skill.
    let (out, _) = sb.dots(&["__complete", "--", "skill", "accept", "--y"]);
    assert_eq!(out, "");
    for cmd in ["add", "pull", "try"] {
        let (out, _) = sb.dots(&["__complete", "--", cmd, "--accept"]);
        assert_eq!(out, "--accept-skills\n", "{cmd}");
    }
}

#[test]
fn hidden_complete_is_silent_outside_a_repo() {
    let sb = sandbox();
    std::fs::remove_file(sb.repo.join("dots.toml")).unwrap();
    let (out, code) = sb.dots(&["__complete", "--", "why", ""]);
    assert_eq!((out.as_str(), code), ("", 0));
    // On a broken repo too: nothing printed, nothing failed.
    std::fs::write(sb.repo.join("dots.toml"), "= = =").unwrap();
    let (_, code) = sb.dots(&["__complete", "--", "todo", "show", ""]);
    assert_eq!(code, 0);
}

#[test]
fn completions_prints_a_script_per_shell() {
    let sb = sandbox();
    for (shell, marker) in [
        ("bash", "complete -F _dots dots"),
        ("zsh", "compdef _dots dots"),
        ("fish", "complete -c dots"),
        ("pwsh", "Register-ArgumentCompleter"),
    ] {
        let (out, code) = sb.dots(&["completions", shell]);
        assert_eq!(code, 0, "{shell}");
        assert!(out.contains(marker), "{shell}: {out}");
        assert!(out.contains("__complete"), "{shell}");
    }
    let (out, code) = sb.dots(&["completions", "tcsh"]);
    assert_eq!((out.as_str(), code), ("", 64));
}

/// Write the generated script, run the shell with `harness`, return its stdout. `None` when
/// the shell is not installed.
fn drive(sb: &Sandbox, shell: &str, harness: &str, line: &str) -> Option<String> {
    let shell_path = find_shell(shell)?;
    let (script, _) = sb.dots(&["completions", shell]);
    let dir = sb.home.join("sh");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join(format!("dots.{shell}"));
    std::fs::write(&file, script).unwrap();
    let nwords = line.split(' ').count();
    let mut cmd = sb.command(&shell_path);
    let out = match shell {
        "fish" => cmd
            .args(["--no-config", "-c"])
            .arg(format!("source {}; complete -C '{line}'", file.display()))
            .output(),
        "zsh" => cmd
            .args(["-f", "-c", harness, "harness"])
            .arg(&file)
            .arg(line)
            .arg(nwords.to_string())
            .output(),
        _ => cmd
            .args(["--norc", "-c", harness, "harness"])
            .arg(&file)
            .arg(line)
            .arg(nwords.to_string())
            .output(),
    }
    .unwrap();
    assert!(
        out.status.success(),
        "{shell}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

const BASH_HARNESS: &str = r#"
source "$1"
COMP_LINE="$2"; COMP_POINT=${#COMP_LINE}; COMP_CWORD=$3
_dots
printf '%s\n' "${COMPREPLY[@]}"
"#;

// zsh needs a completion widget to call compadd; stub the builtins the script uses.
const ZSH_HARNESS: &str = r#"
compdef() { :; }
compadd() { shift 2; print -rl -- "$@"; }
_files() { print FILES; }
source "$1"
words=(${(s: :)2}); CURRENT=$3
_dots
"#;

fn lines(out: &str) -> Vec<&str> {
    out.lines().collect()
}

#[test]
fn bash_completes_a_package_name() {
    let sb = sandbox();
    let Some(out) = drive(&sb, "bash", BASH_HARNESS, "dots why gh") else {
        eprintln!("skipped: bash is not installed");
        return;
    };
    assert_eq!(lines(&out), ["ghostty"], "{out}");
    // bash words break at `:`, so only the part after it is offered.
    let out = drive(&sb, "bash", BASH_HARNESS, "dots show pkg:g").unwrap();
    assert_eq!(lines(&out), ["ghostty"], "{out}");
    let out = drive(&sb, "bash", BASH_HARNESS, "dots apply ").unwrap();
    assert_eq!(lines(&out), ["ghostty", "terminal"], "{out}");
}

#[test]
fn zsh_completes_a_package_name() {
    let sb = sandbox();
    let Some(out) = drive(&sb, "zsh", ZSH_HARNESS, "dots why gh") else {
        eprintln!("skipped: zsh is not installed");
        return;
    };
    assert_eq!(lines(&out), ["ghostty"], "{out}");
    let out = drive(&sb, "zsh", ZSH_HARNESS, "dots show pkg:g").unwrap();
    assert_eq!(lines(&out), ["pkg:ghostty"], "{out}");
}

#[test]
fn fish_completes_a_package_name() {
    let sb = sandbox();
    let Some(out) = drive(&sb, "fish", "", "dots why gh") else {
        eprintln!("skipped: fish is not installed");
        return;
    };
    assert!(
        out.lines().any(|l| l.split('\t').next() == Some("ghostty")),
        "{out}"
    );
}
