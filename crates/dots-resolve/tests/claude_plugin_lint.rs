//! `dots lint` on `claude-plugin` declarations: one test per rule.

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

/// Lint a repo of `(package, providers body)` pairs; returns the error messages.
fn errors(packages: &[(&str, &str)]) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "dots.toml", "schema = 1\n");
    for (n, body) in packages {
        write(
            dir.path(),
            &format!("packages/{n}/package.toml"),
            &format!("schema = 1\nname = \"{n}\"\n[providers.claude-plugin]\n{body}"),
        );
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
    .into_iter()
    .map(|d| d.message)
    .collect()
}

const GH: &str = "marketplace = \"m\"\nsource = { github = \"o/r\" }\n";
const DIR: &str = "marketplace = \"m\"\nsource = { directory = \"~/.claude/mods\" }\n";

#[test]
fn valid_declarations_are_clean() {
    let e = errors(&[
        (
            "a",
            &format!("{GH}min_rev = \"206f930\"\npin_on_commit = true\n"),
        ),
        (
            "b",
            "marketplace = \"n\"\nsource = { github = \"o/r\", ref = \"main\" }\n",
        ),
        (
            "c",
            "marketplace = \"o\"\nsource = { directory = \"~/x\" }\n",
        ),
    ]);
    assert!(e.is_empty(), "{e:?}");
}

#[test]
fn source_with_both_kinds_is_an_error() {
    let e = errors(&[(
        "a",
        "marketplace = \"m\"\nsource = { github = \"o/r\", directory = \"~/x\" }\n",
    )]);
    assert!(
        e.iter().any(|m| m.contains("`a`") && m.contains("both")),
        "{e:?}"
    );
}

#[test]
fn source_with_neither_kind_or_missing_is_an_error() {
    for body in [
        "marketplace = \"m\"\nsource = { ref = \"x\" }\n",
        "marketplace = \"m\"\n",
    ] {
        let e = errors(&[("a", body)]);
        assert!(
            e.iter()
                .any(|m| m.contains("`a`") && m.contains("`github` or `directory`")),
            "{e:?}"
        );
    }
}

#[test]
fn marketplace_is_required() {
    let e = errors(&[("a", "source = { github = \"o/r\" }\n")]);
    assert!(e.iter().any(|m| m.contains("`marketplace`")), "{e:?}");
}

#[test]
fn min_rev_on_a_directory_source_names_the_package() {
    let e = errors(&[("question-frame", &format!("{DIR}min_rev = \"206f930\"\n"))]);
    assert!(
        e.iter().any(|m| m.contains("`question-frame`")
            && m.contains("`min_rev`")
            && m.contains("owns that directory")),
        "{e:?}"
    );
}

#[test]
fn one_marketplace_with_two_sources_names_both_packages() {
    let e = errors(&[("one", GH), ("two", DIR)]);
    assert!(
        e.iter()
            .any(|m| m.contains("`one`") && m.contains("`two`") && m.contains("`m`")),
        "{e:?}"
    );
}

#[test]
fn one_marketplace_with_the_same_source_is_fine() {
    let e = errors(&[("one", DIR), ("two", DIR)]);
    assert!(e.is_empty(), "{e:?}");
}
