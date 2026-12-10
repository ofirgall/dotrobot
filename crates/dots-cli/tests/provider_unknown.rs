//! A provider id this build does not know is an error that says to upgrade, not a silent skip;
//! a provider it knows but cannot use here keeps the `no-provider-satisfies` warning.

use std::path::Path;
use std::process::{Command, Stdio};

fn write(p: &Path, text: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

struct Out {
    code: i32,
    text: String,
}

/// Run `dots <args>` against a repo with `manifest` and one package `pkg` (`body`).
fn run(manifest: &str, body: &str, providers: Option<&str>, args: &[&str]) -> Out {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("repo");
    write(&root.join("dots.toml"), manifest);
    write(
        &root.join("packages/pkg/package.toml"),
        &format!("schema = 1\nname = \"pkg\"\n{body}"),
    );
    write(
        &root.join("bundles/all.toml"),
        "schema = 1\npackages = [\"pkg\"]\n",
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
    let mut c = Command::new(env!("CARGO_BIN_EXE_dots"));
    c.env_clear()
        .envs(dots_testkit::system_env())
        .env("PATH", dots_testkit::system_path())
        .env("HOME", &home)
        .env("GIT_CONFIG_GLOBAL", "/dev/null");
    if let Some(p) = providers {
        c.env("DOTS_PROVIDERS", p);
    }
    let o = c
        .current_dir(tmp.path())
        .arg("--home")
        .arg(&home)
        .arg("--machine-config")
        .arg(&machine)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    Out {
        code: o.status.code().unwrap_or(-1),
        text: format!(
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        ),
    }
}

const MANIFEST: &str = "schema = 1\nname = \"t\"\n";
const NEWER: &str = "[providers.from-the-future]\nname = \"x\"\n";

#[test]
fn an_unknown_provider_is_an_error_in_lint_and_plan() {
    for args in [&["lint"][..], &["plan"], &["apply", "--dry-run"]] {
        let o = run(MANIFEST, NEWER, None, args);
        assert_ne!(o.code, 0, "{args:?}: {}", o.text);
        assert!(o.text.contains("provider-unknown"), "{args:?}: {}", o.text);
        assert!(
            o.text.contains(
                "package `pkg` uses provider `from-the-future`, which this build of dots ("
            ),
            "{args:?}: {}",
            o.text
        );
        assert!(
            o.text
                .contains("Upgrade dots (the repo may need a newer version"),
            "{args:?}: {}",
            o.text
        );
        assert!(!o.text.contains("Nothing to do"), "{args:?}: {}", o.text);
    }
}

#[test]
fn a_provider_compiled_out_or_unavailable_keeps_the_warning() {
    // `brew` is built in, but `DOTS_PROVIDERS=none` leaves it out of this run.
    let o = run(MANIFEST, "[providers.brew]\n", Some("none"), &["plan"]);
    assert!(!o.text.contains("provider-unknown"), "{}", o.text);
    assert!(o.text.contains("no-provider-satisfies"), "{}", o.text);
    assert!(
        o.text.contains("not implemented in this build"),
        "{}",
        o.text
    );
    let o = run(MANIFEST, "[providers.brew]\n", Some("none"), &["lint"]);
    assert!(!o.text.contains("provider-unknown"), "{}", o.text);
}

#[test]
fn a_repo_declared_provider_is_not_unknown() {
    let manifest = "schema = 1\nname = \"t\"\n[providers.mytool]\navailable = \"true\"\n\
        installed = \"true\"\ninstall = \"true\"\nbatch = false\n";
    let body = "[providers.mytool]\nname = \"x\"\n";
    for args in [&["lint"][..], &["plan"]] {
        let o = run(manifest, body, None, args);
        assert!(!o.text.contains("provider-unknown"), "{args:?}: {}", o.text);
    }
    let o = run(manifest, body, Some("none"), &["plan"]);
    assert!(!o.text.contains("provider-unknown"), "{}", o.text);
}

#[test]
fn an_unknown_key_under_a_provider_table_hints_at_upgrading() {
    let o = run(
        MANIFEST,
        "[providers.cargo]\nfrom_the_future = true\n",
        None,
        &["lint"],
    );
    assert_ne!(o.code, 0, "{}", o.text);
    assert!(o.text.contains("schema-unknown-key"), "{}", o.text);
    assert!(
        o.text
            .contains("upgrade dots, if the repo uses a newer key"),
        "{}",
        o.text
    );
}
