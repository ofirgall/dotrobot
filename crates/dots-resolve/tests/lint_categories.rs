//! Lint names the real, nested file of a package or bundle.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use dots_facts::{Chain, Facts};
use dots_model::Repo;
use dots_resolve::{LintInputs, lint};

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

fn run(files: &[(&str, &str)]) -> Vec<dots_core::report::Diagnostic> {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "dots.toml", "schema = 1\n");
    for (rel, text) in files {
        write(dir.path(), rel, text);
    }
    let repo = Repo::load(dir.path())
        .unwrap_or_else(|e| panic!("{:#?}", e.errors))
        .value;
    let chain = Chain::build(&Facts::default(), &BTreeMap::new(), &[]);
    lint(&LintInputs {
        repo: &repo,
        machine: None,
        chain: &chain,
    })
    .errors
}

fn files_of(d: &dots_core::report::Diagnostic) -> Vec<String> {
    d.provenance.iter().filter_map(|p| p.file.clone()).collect()
}

#[test]
fn unknown_reference_in_nested_package_names_nested_file() {
    let errs = run(&[(
        "packages/dev/fd/package.toml",
        "schema = 1\nname = \"fd\"\nrequires = [\"nope\"]\n",
    )]);
    let d = errs.iter().find(|d| d.code == "unknown-package").unwrap();
    assert_eq!(files_of(d), ["packages/dev/fd/package.toml"], "{d:#?}");
}

#[test]
fn unknown_member_in_nested_bundle_names_nested_file() {
    let errs = run(&[(
        "bundles/desktop/mac.toml",
        "schema = 1\npackages = [\"nope\"]\n",
    )]);
    let d = errs.iter().find(|d| d.code == "unknown-package").unwrap();
    assert_eq!(files_of(d), ["bundles/desktop/mac.toml"], "{d:#?}");
}

#[test]
fn requires_cycle_names_nested_files() {
    let errs = run(&[
        (
            "packages/a/x/package.toml",
            "schema = 1\nname = \"x\"\nrequires = [\"y\"]\n",
        ),
        (
            "packages/b/y/package.toml",
            "schema = 1\nname = \"y\"\nrequires = [\"x\"]\n",
        ),
    ]);
    let d = errs.iter().find(|d| d.code == "dependency-cycle").unwrap();
    assert!(
        files_of(d).iter().any(|f| f.starts_with("packages/a/x/")),
        "{d:#?}"
    );
}
