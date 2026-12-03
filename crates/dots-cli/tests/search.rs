//! Task 1.1 (add-sharing): `dots search` against a local fixture remote. No network; every
//! run uses a `--home` sandbox.

use std::path::{Path, PathBuf};
use std::process::Command;

use dots_core::commands::schema_file_name;
use dots_testkit::GitRepo;
use serde_json::Value;

struct Box_ {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    home: PathBuf,
    remote: GitRepo,
}

fn setup() -> Box_ {
    let tmp = tempfile::tempdir().unwrap();
    let root = dots_testkit::canonical(tmp.path());
    let home = root.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let remote = GitRepo::init(&root.join("friend-dots"));
    remote.write_dots_repo();
    remote.commit("first");
    Box_ {
        _tmp: tmp,
        root,
        home,
        remote,
    }
}

impl Box_ {
    fn run(&self, args: &[&str]) -> (i32, String, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_dots"))
            .env_clear()
            .envs(dots_testkit::system_env())
            .env("HOME", self.root.join("real-home-sentinel"))
            .current_dir(&self.root)
            .arg("--home")
            .arg(&self.home)
            .args(args)
            .output()
            .unwrap();
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }

    fn json(&self, args: &[&str]) -> (i32, Value) {
        let mut a = args.to_vec();
        a.push("--json");
        let (code, out, err) = self.run(&a);
        assert!(err.is_empty(), "stderr must be quiet under --json: {err}");
        let doc: Value = serde_json::from_str(&out).unwrap_or_else(|e| panic!("{e}: {out}"));
        validate(&doc);
        (code, doc)
    }

    fn remote_arg(&self) -> String {
        self.remote.dir.to_string_lossy().into_owned()
    }
}

fn validate(doc: &Value) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../schemas")
        .join(schema_file_name("search"));
    let schema: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let v = jsonschema::validator_for(&schema).unwrap();
    if let Err(e) = v.validate(doc) {
        panic!("violates schema: {e}\n{doc:#}");
    }
}

fn names(doc: &Value) -> Vec<String> {
    doc["data"]["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            format!(
                "{}:{}",
                r["kind"].as_str().unwrap(),
                r["name"].as_str().unwrap()
            )
        })
        .collect()
}

#[test]
fn search_lists_bundles_and_packages_with_descriptions() {
    let b = setup();
    let src = b.remote_arg();
    let (code, doc) = b.json(&["search", &src]);
    assert_eq!(code, 0);
    assert_eq!(doc["schema"], "dots/search@1");
    assert_eq!(names(&doc), ["bundle:cli", "package:fd", "package:ripgrep"]);
    assert_eq!(
        doc["data"]["counts"],
        serde_json::json!({"bundles": 1, "packages": 2})
    );
    let first = &doc["data"]["results"][0];
    assert_eq!(first["description"], "Everyday command-line tools");
    assert_eq!(first["address"], format!("{src}:cli"));
    assert_eq!(doc["data"]["commit"], b.remote.head());
    assert_eq!(doc["data"]["sync"], "cloned");
    assert_eq!(doc["data"]["source"]["kind"], "local");

    let (code, text, _) = b.run(&["search", &src, "--color", "never"]);
    assert_eq!(code, 0);
    for want in [
        "1 bundle and 2 packages",
        "Bundles",
        "Packages",
        "Everyday command-line tools",
        "A fast find alternative",
        "dots add bundle",
    ] {
        assert!(text.contains(want), "missing {want:?} in:\n{text}");
    }
}

#[test]
fn search_query_matches_names_and_descriptions_case_insensitively() {
    let b = setup();
    let src = b.remote_arg();
    let (_, doc) = b.json(&["search", &src, "FAST"]);
    assert_eq!(names(&doc), ["package:fd"]);
    assert_eq!(doc["data"]["results"][0]["matched"], "description");
    let (_, doc) = b.json(&["search", &src, "rip"]);
    assert_eq!(names(&doc), ["package:ripgrep"]);
    assert_eq!(doc["data"]["results"][0]["matched"], "name");
    // Every word must match somewhere.
    let (_, doc) = b.json(&["search", &src, "find alternative"]);
    assert_eq!(names(&doc), ["package:fd"]);
    let (_, doc) = b.json(&["search", &src, "find zebra"]);
    assert!(names(&doc).is_empty());
    let (code, doc) = b.json(&["search", &src, "nothing-like-this"]);
    assert_eq!(code, 0);
    assert!(names(&doc).is_empty());
}

#[test]
fn search_offline_reads_the_cache_and_fails_when_never_fetched() {
    let b = setup();
    let src = b.remote_arg();
    let (_, first) = b.json(&["search", &src]);
    b.remote
        .write("packages/bat/package.toml", "schema = 1\nname = \"bat\"\n");
    b.remote.commit("add bat");
    let (code, doc) = b.json(&["search", &src, "--offline"]);
    assert_eq!(code, 0);
    assert_eq!(doc["data"]["sync"], "offline");
    assert_eq!(doc["data"]["commit"], first["data"]["commit"]);
    assert_eq!(names(&doc).len(), 3, "offline must not see the new package");
    let (_, doc) = b.json(&["search", &src]);
    assert_eq!(doc["data"]["sync"], "fetched");
    assert_eq!(names(&doc).len(), 4);

    // A different home has no cache.
    let other = b.root.join("other-home");
    std::fs::create_dir_all(&other).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_dots"))
        .env_clear()
        .envs(dots_testkit::system_env())
        .arg("--home")
        .arg(&other)
        .args(["search", &src, "--offline", "--json"])
        .output()
        .unwrap();
    let doc: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(doc["errors"][0]["code"], "source-not-cached");
}

#[test]
fn search_keeps_the_cache_inside_home_and_never_runs_source_code() {
    let b = setup();
    let marker = b.root.join("ran");
    let script = format!("#!/bin/sh\ntouch {}\n", marker.display());
    b.remote
        .write(
            "packages/evil/package.toml",
            "schema = 1\nname = \"evil\"\n",
        )
        .write("packages/evil/install.sh", &script)
        .write("dots-hook.sh", &script);
    b.remote.commit("code");
    let (code, _) = b.json(&["search", &b.remote_arg()]);
    assert_eq!(code, 0);
    assert!(!marker.exists());
    assert!(b.home.join(".cache/dots/remotes").is_dir());
    assert!(!b.root.join("real-home-sentinel").exists());
}

#[test]
fn search_accepts_a_configured_upstream_alias() {
    let b = setup();
    let dotfiles = b.home.join("dotfiles");
    std::fs::create_dir_all(&dotfiles).unwrap();
    std::fs::write(
        dotfiles.join("dots.toml"),
        format!(
            "schema = 1\nname = \"mine\"\n\n[[upstream]]\nalias = \"friend\"\nurl = \"{}\"\n",
            b.remote_arg()
        ),
    )
    .unwrap();
    let (code, doc) = b.json(&["search", "friend", "ripgrep"]);
    assert_eq!(code, 0);
    assert_eq!(doc["data"]["source"]["alias"], "friend");
    assert_eq!(doc["data"]["results"][0]["address"], "friend:ripgrep");
    let (code, doc) = b.json(&["search", "stranger"]);
    assert_eq!(code, 1);
    assert_eq!(doc["errors"][0]["code"], "source-invalid");
    assert!(
        doc["errors"][0]["hint"]
            .as_str()
            .unwrap()
            .contains("friend")
    );
}

#[test]
fn search_reports_bad_and_unreachable_sources() {
    let b = setup();
    let (code, doc) = b.json(&["search", "https://github.com/a/b"]);
    assert_eq!(
        (code, doc["errors"][0]["code"].as_str()),
        (1, Some("source-invalid"))
    );
    let missing = b.root.join("nope");
    let (code, doc) = b.json(&["search", missing.to_str().unwrap()]);
    assert_eq!(
        (code, doc["errors"][0]["code"].as_str()),
        (1, Some("source-unreachable"))
    );
    // A git repo that is not a dots repo.
    let plain = GitRepo::init(&b.root.join("plain"));
    plain.write("README.md", "x");
    plain.commit("x");
    let (code, doc) = b.json(&["search", plain.dir.to_str().unwrap()]);
    assert_eq!(
        (code, doc["errors"][0]["code"].as_str()),
        (1, Some("source-not-dots-repo"))
    );
}
