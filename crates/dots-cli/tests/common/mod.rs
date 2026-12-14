#![allow(dead_code)]

use std::path::PathBuf;

use serde_json::Value;

use dots_testkit::Golden;

pub fn golden() -> Golden {
    Golden::new(
        env!("CARGO_BIN_EXE_dots"),
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden"),
    )
}

/// A minimal valid invocation of each top-level command.
pub const VALID_INVOCATIONS: &[&[&str]] = &[
    &["init", "--defaults"],
    &["apply", "--dry-run"],
    &["plan", "--check"],
    &["status", "--all"],
    &["outdated"],
    &["why", "fd"],
    &["which", "fd"],
    &["bins", "--managed"],
    &["doctor"],
    &["facts"],
    &["ui", "--no-mouse"],
    &["web", "--no-open"],
    &["upgrade", "--all"],
    &["pin", "fd", "1.0"],
    &["unpin", "fd"],
    &["remove", "pkg", "fd"],
    &["migrate", "fd", "--to", "cargo"],
    &["add", "pkg", "src:fd", "--copy"],
    &["search", "src", "fd"],
    &["sources"],
    &["pull", "--dry-run"],
    &["eject", "pkg:fd"],
    &["uneject", "pkg:fd"],
    &["todo", "done", "1", "--note", "x"],
    &["adopt", "~/.zshrc", "--machine"],
    &["try", "fd", "--from", "main"],
    &["use", "-"],
    &["roots"],
    &["diff", "a..b"],
    &["log", "fd", "--since", "30d"],
    &["verify"],
    &["watch", "--list"],
    &["restore", "r-1"],
    &["config", "set", "fd.x", "1", "--repo", "--commit"],
    &["questions"],
    &["show", "pkg:fd", "--effective"],
    &["override", "edit", "pkg:fd", "--machine"],
    &["edit", "pkg:fd", "--machine"],
    &["skill", "install", "--agent", "claude"],
    &["lint"],
    &["lock", "--fix"],
    &["completions", "zsh"],
];

/// Commands that are implemented; the stub-contract tests skip them.
pub const IMPLEMENTED: &[&str] = &[
    "facts",
    "why",
    "lint",
    "watch",
    "restore",
    "log",
    "plan",
    "apply",
    "init",
    "status",
    "outdated",
    "bins",
    "which",
    "doctor",
    "config",
    "questions",
    "upgrade",
    "pin",
    "unpin",
    "lock",
    "show",
    "override",
    "edit",
    "migrate",
    "adopt",
    "todo",
    "verify",
    "skill",
    "try",
    "use",
    "roots",
    "diff",
    "completions",
    "ui",
    "web",
    "search",
    "add",
    "sources",
    "pull",
    "eject",
    "uneject",
];

/// Valid invocations of the commands that are still stubs.
pub fn stub_invocations() -> impl Iterator<Item = &'static &'static [&'static str]> {
    VALID_INVOCATIONS
        .iter()
        .filter(|i| !IMPLEMENTED.contains(&i[0]))
}

/// Resolves `$ref`s to the other schema files from `schemas/`.
struct SchemaDir;

impl jsonschema::Retrieve for SchemaDir {
    fn retrieve(
        &self,
        uri: &jsonschema::Uri<String>,
    ) -> Result<Value, Box<dyn std::error::Error + Send + Sync>> {
        let name = uri.path().as_str().rsplit('/').next().unwrap_or_default();
        let path = schemas_dir().join(name);
        Ok(serde_json::from_str(&std::fs::read_to_string(path)?)?)
    }
}

fn schemas_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../schemas")
}

pub fn events_validator() -> jsonschema::Validator {
    let text = std::fs::read_to_string(schemas_dir().join("dots-events.schema.json")).unwrap();
    let schema: Value = serde_json::from_str(&text).unwrap();
    jsonschema::options()
        .with_retriever(SchemaDir)
        .build(&schema)
        .unwrap()
}

/// Every line of `text` must be valid against `schemas/dots-events.schema.json`.
pub fn validate_lines(text: &str) {
    let v = events_validator();
    for l in text.lines() {
        let doc: Value = serde_json::from_str(l).unwrap_or_else(|e| panic!("{e}: {l}"));
        if let Err(e) = v.validate(&doc) {
            panic!("{e}: {l}");
        }
    }
}
