//! Task 7.9, scenario "Font with a brew cask on macOS": a font package that declares both
//! `[providers.font]` and `[providers.brew] cask = true`, with `[priority]` preferring brew on
//! macOS, installs with brew there and with `font` on Linux.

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

fn chosen(facts: Facts) -> (String, String) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(
        root,
        "dots.toml",
        "schema = 1\n[priority]\nmacos = [\"brew\", \"font\"]\nany = [\"font\", \"brew\"]\n",
    );
    write(
        root,
        "packages/font-jetbrains-mono/package.toml",
        r#"schema = 1
name = "font-jetbrains-mono"
version = "3.4.0"

[providers.font]
src = "fonts"

[providers.brew]
name = "font-jetbrains-mono-nerd-font"
cask = true
"#,
    );
    write(
        root,
        "bundles/fonts.toml",
        "schema = 1\npackages = [\"font-jetbrains-mono\"]\n",
    );
    write(root, "packages/font-jetbrains-mono/fonts/A.ttf", "x");
    let repo = Repo::load(root)
        .unwrap_or_else(|e| panic!("{:#?}", e.errors))
        .value;
    let machine = MachineConfig {
        bundles: vec!["fonts".into()],
        ..Default::default()
    };
    let registry = Registry::new()
        .with(Box::new(FakeProvider::new("brew")))
        .with(Box::new(FakeProvider::new("font")));
    let chain = Chain::build(&facts, &BTreeMap::new(), &machine.platform_extra);
    let r = resolve(&Inputs {
        repo: &repo,
        machine: &machine,
        facts: &facts,
        chain: &chain,
        providers: &registry,
        installed: &BTreeMap::new(),
    });
    assert!(r.is_ok(), "{:#?}", r.errors);
    let sel = r
        .get("font-jetbrains-mono")
        .unwrap()
        .provider
        .as_ref()
        .unwrap()
        .chosen
        .as_ref()
        .unwrap()
        .clone();
    (sel.id, sel.native_name)
}

#[test]
fn macos_installs_the_font_with_its_brew_cask() {
    let f = Facts {
        os: "macos".into(),
        arch: "aarch64".into(),
        ..Default::default()
    };
    assert_eq!(
        chosen(f),
        (
            "brew".to_string(),
            "font-jetbrains-mono-nerd-font".to_string()
        )
    );
}

#[test]
fn linux_installs_the_font_with_the_font_provider() {
    let f = Facts {
        os: "linux".into(),
        arch: "x86_64".into(),
        distro: Some("ubuntu".into()),
        id_like: vec!["debian".into()],
        has_sudo: true,
        ..Default::default()
    };
    assert_eq!(
        chosen(f),
        ("font".to_string(), "font-jetbrains-mono".to_string())
    );
}
