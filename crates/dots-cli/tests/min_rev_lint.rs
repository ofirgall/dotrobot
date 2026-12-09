//! `dots lint` on the `min_rev` / `pin_on_commit` keys (spec `config-dependency-pins`: "Lint of
//! minimum commits"), through the real binary: the dotfiles examples pass, bad ones fail.
#![cfg(unix)]

use std::path::Path;
use std::process::{Command, Stdio};

fn write(p: &Path, text: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

/// Lint a repo with the given `(package, package.toml body)` pairs; returns (exit code, output).
fn lint(packages: &[(&str, &str)]) -> (i32, String) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("repo");
    write(&root.join("dots.toml"), "schema = 1\nname = \"t\"\n");
    for (name, body) in packages {
        write(
            &root.join(format!("packages/{name}/package.toml")),
            &format!("schema = 1\nname = \"{name}\"\n{body}"),
        );
    }
    let names: Vec<String> = packages.iter().map(|(n, _)| format!("{n:?}")).collect();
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
            "schema = 1\nroot = {:?}\nbundles = [\"all\"]\n",
            root.display().to_string()
        ),
    );
    let o = Command::new(env!("CARGO_BIN_EXE_dots"))
        .env_clear()
        .envs(dots_testkit::system_env())
        .env("PATH", dots_testkit::system_path())
        .env("HOME", tmp.path().join("sentinel"))
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .current_dir(tmp.path())
        .arg("--home")
        .arg(&home)
        .arg("--machine-config")
        .arg(&machine)
        .arg("lint")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    (o.status.code().unwrap_or(-1), text)
}

#[test]
fn dotfiles_examples_lint_clean() {
    let (code, out) = lint(&[
        (
            "herdr-app",
            "[providers.git]\nurl = \"git@github.com:ofirgall/herdr-app.git\"\n\
             dst = \"~/workspace/personal/herdr-app\"\nbranch = \"master\"\nbuild = \"make install\"\n\
             min_rev = \"4b58117\"\npin_on_commit = true\n",
        ),
        (
            "kv",
            "[providers.cargo]\ngit = \"https://github.com/ofirgall/kv\"\nbranch = \"master\"\n\
             min_rev = \"c615c7a\"\npin_on_commit = true\n",
        ),
        (
            "kv-env",
            "[providers.script]\ncheck = \"true\"\nversion = \"echo 1\"\ninstall = \"true\"\n\
             repo = \"~/.local/share/kvim-envs/main/lazy/KoalaVim\"\n\
             min_rev = \"c615c7a\"\npin_on_commit = true\n",
        ),
    ]);
    assert_eq!(code, 0, "{out}");
}

#[test]
fn min_rev_with_rev_fails_lint() {
    let (code, out) = lint(&[(
        "kv",
        "[providers.cargo]\ngit = \"u\"\nbranch = \"master\"\nrev = \"c615c7a\"\nmin_rev = \"c615c7a\"\n",
    )]);
    assert_ne!(code, 0, "{out}");
    assert!(out.contains("min_rev") && out.contains("`rev`"), "{out}");
}

#[test]
fn min_rev_without_a_branch_names_the_package_and_keys() {
    let (code, out) = lint(&[(
        "herdr-app",
        "[providers.git]\nurl = \"u\"\nbuild = \"make\"\nmin_rev = \"4b58117\"\n",
    )]);
    assert_ne!(code, 0, "{out}");
    assert!(
        out.contains("herdr-app") && out.contains("min_rev") && out.contains("branch"),
        "{out}"
    );
}

const MODS: &str = "[providers.claude-plugin]\nmarketplace = \"ofir-mods\"\n";

#[test]
fn claude_plugin_minimum_on_a_directory_source_fails_lint() {
    let (code, out) = lint(&[(
        "question-frame",
        &format!("{MODS}source = {{ directory = \"~/.claude/mods\" }}\nmin_rev = \"206f930\"\n"),
    )]);
    assert_ne!(code, 0, "{out}");
    assert!(
        out.contains("question-frame")
            && out.contains("min_rev")
            && out.contains("owns that directory"),
        "{out}"
    );
}

#[test]
fn claude_plugin_conflicting_marketplace_sources_fail_lint() {
    let (code, out) = lint(&[
        (
            "mods-gh",
            &format!("{MODS}source = {{ github = \"ofirgall/mods\" }}\n"),
        ),
        (
            "mods-dir",
            &format!("{MODS}source = {{ directory = \"~/.claude/mods\" }}\n"),
        ),
    ]);
    assert_ne!(code, 0, "{out}");
    assert!(
        out.contains("mods-gh") && out.contains("mods-dir") && out.contains("ofir-mods"),
        "{out}"
    );
}

#[test]
fn claude_plugin_github_with_a_minimum_lints_clean() {
    let (code, out) = lint(&[(
        "markdown-preview",
        "[providers.claude-plugin]\nmarketplace = \"claude-markdown-viewer\"\n\
         source = { github = \"ofirgall/claude-markdown-viewer\" }\n\
         min_rev = \"206f930\"\npin_on_commit = true\n",
    )]);
    assert_eq!(code, 0, "{out}");
}
