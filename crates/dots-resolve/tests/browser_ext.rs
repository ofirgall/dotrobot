//! Task 7.2, `browser-extensions` scenarios decided at resolution: Firefox with `external` is
//! `method-unsupported`, and a pinned extension version is `version-unsupported`.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use dots_facts::{Chain, Facts};
use dots_model::{MachineConfig, Repo};
use dots_providers::Registry;
use dots_resolve::{Inputs, resolve};
use dots_testkit::FakeProvider;

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

/// The error codes of resolving one extension package with this `package.toml` body.
fn codes(version: &str, providers: &str) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "dots.toml", "schema = 1\n");
    write(
        root,
        "packages/vimium/package.toml",
        &format!(
            "schema = 1\nname = \"vimium\"\n{version}\n[providers.browser-ext]\n{providers}\n"
        ),
    );
    write(
        root,
        "bundles/web.toml",
        "schema = 1\npackages = [\"vimium\"]\n",
    );
    let repo = Repo::load(root)
        .unwrap_or_else(|e| panic!("{:#?}", e.errors))
        .value;
    let machine = MachineConfig {
        bundles: vec!["web".into()],
        ..Default::default()
    };
    let facts = Facts::default();
    let registry = Registry::new().with(Box::new(FakeProvider::new("browser-ext")));
    let chain = Chain::build(&facts, &BTreeMap::new(), &machine.platform_extra);
    let r = resolve(&Inputs {
        repo: &repo,
        machine: &machine,
        facts: &facts,
        chain: &chain,
        providers: &registry,
        installed: &BTreeMap::new(),
    });
    r.error_codes().into_iter().map(str::to_string).collect()
}

#[test]
fn firefox_with_external_fails_with_method_unsupported() {
    let c = codes(
        "",
        "firefox = \"{abc}\"\nbrowsers = [\"firefox\"]\nmethod = \"external\"",
    );
    assert_eq!(c, vec!["method-unsupported"]);
    // The default method is external.
    assert_eq!(
        codes("", "firefox = \"{abc}\"\nbrowsers = [\"firefox\"]"),
        vec!["method-unsupported"]
    );
}

#[test]
fn firefox_with_policy_and_chrome_with_external_resolve() {
    assert!(codes("", "firefox = \"{abc}\"\nmethod = \"policy\"").is_empty());
    assert!(codes("", "chrome = \"abc\"").is_empty());
    // A Chrome id next to a Firefox one: external simply skips Firefox.
    assert!(codes("", "chrome = \"abc\"\nfirefox = \"{abc}\"").is_empty());
}

#[test]
fn a_pinned_extension_fails_with_version_unsupported() {
    assert_eq!(
        codes("version = \"1.2\"", "chrome = \"abc\""),
        vec!["version-unsupported"]
    );
    assert!(codes("version = \"latest\"", "chrome = \"abc\"").is_empty());
}
