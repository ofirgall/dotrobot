//! Category folders under `packages/` and `bundles/`: discovery, identity, real paths.

use std::fs;
use std::path::{Path, PathBuf};

use dots_model::{OverrideLocation, Repo};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

fn pkg(name: &str) -> String {
    format!("schema = 1\nname = \"{name}\"\n")
}

fn effective_of(root: &Path) -> Result<Repo, dots_model::LoadErrors> {
    let base = Repo::load(root)
        .unwrap_or_else(|e| panic!("{:#?}", e.errors))
        .value;
    let locs = OverrideLocation::standard(
        root,
        None,
        root.join("nonexistent"),
        "~/.config/dots/overrides".to_string(),
    );
    base.effective(&|_| vec!["any".to_string()], &locs)
        .map(|l| l.value)
}

#[test]
fn categorized_fixture_loads_with_real_paths() {
    let repo = Repo::load(&fixture("categorized")).expect("loads").value;
    assert_eq!(repo.packages.len(), 3);
    assert_eq!(repo.packages["ghostty"].rel, "packages/term/ghostty");
    assert_eq!(repo.packages["fd"].rel, "packages/dev/fd");
    assert_eq!(repo.packages["ripgrep"].rel, "packages/ripgrep");
    assert_eq!(repo.bundles["mac"].path, "bundles/desktop/mac.toml");
    assert_eq!(repo.bundles["base"].path, "bundles/base.toml");
    assert_eq!(
        repo.package_file("ghostty"),
        "packages/term/ghostty/package.toml"
    );
    assert_eq!(repo.bundle_file("mac"), "bundles/desktop/mac.toml");
    assert_eq!(repo.package_file("nope"), "packages/nope/package.toml");
    assert_eq!(repo.bundle_file("nope"), "bundles/nope.toml");
}

#[test]
fn effective_provenance_names_the_nested_file() {
    let r = effective_of(&fixture("categorized")).expect("no stale override");
    let info = r.effective.as_ref().unwrap();
    let obj = &info.objects["pkg:ghostty"];
    assert_eq!(obj.file, "packages/term/ghostty/package.toml");
    assert_eq!(r.packages["ghostty"].rel, "packages/term/ghostty");
    assert_eq!(r.bundles["mac"].path, "bundles/desktop/mac.toml");
    let rendered = info
        .render(&dots_model::Address::parse("pkg:fd").unwrap(), true)
        .expect("renders");
    let files: Vec<_> = rendered
        .lines
        .iter()
        .filter_map(|l| l.origin.as_ref().and_then(|o| o.file.clone()))
        .collect();
    assert!(
        files.iter().all(|f| f == "packages/dev/fd/package.toml"),
        "{files:?}"
    );
    assert!(!files.is_empty());
}

#[test]
fn override_keyed_by_name_applies_to_a_nested_package() {
    let r = effective_of(&fixture("categorized")).expect("no stale-override finding");
    assert_eq!(r.packages["ghostty"].version.as_deref(), Some("2.0"));
    let obj = &r.effective.as_ref().unwrap().objects["pkg:ghostty"];
    assert_eq!(
        obj.prov.get("version").unwrap().source.describe(),
        "repo override (overrides/packages/ghostty/override.toml)"
    );
}

#[test]
fn empty_directory_warns_and_a_category_does_not() {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), "dots.toml", "schema = 1\n");
    fs::create_dir_all(d.path().join("packages/old")).unwrap();
    write(d.path(), "packages/cli/fd/package.toml", &pkg("fd"));
    let loaded = Repo::load(d.path()).expect("loads");
    assert!(loaded.value.packages.contains_key("fd"));
    let w: Vec<_> = loaded
        .warnings
        .iter()
        .filter(|d| d.code == "package-missing-manifest")
        .collect();
    assert_eq!(w.len(), 1, "{:?}", loaded.warnings);
    assert!(w[0].message.contains("packages/old"));
}

#[test]
fn name_mismatch_names_the_nested_file() {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), "dots.toml", "schema = 1\n");
    write(d.path(), "packages/cli/fd/package.toml", &pkg("fdx"));
    let e = Repo::load(d.path()).unwrap_err();
    assert_eq!(e.codes(), ["schema-name-mismatch"]);
    assert!(e.errors[0].message.contains("packages/cli/fd/package.toml"));
}

#[test]
fn duplicate_package_names_both_paths_and_drops_both() {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), "dots.toml", "schema = 1\n");
    write(d.path(), "packages/cli/fd/package.toml", &pkg("fd"));
    write(d.path(), "packages/work/fd/package.toml", &pkg("fd"));
    write(d.path(), "packages/ok/package.toml", &pkg("ok"));
    let e = Repo::load(d.path()).unwrap_err();
    assert_eq!(e.codes(), ["duplicate-name"]);
    let m = &e.errors[0].message;
    assert!(m.contains("packages/cli/fd/package.toml"), "{m}");
    assert!(m.contains("packages/work/fd/package.toml"), "{m}");
}

#[test]
fn duplicate_bundle_names_both_paths() {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), "dots.toml", "schema = 1\n");
    write(d.path(), "bundles/base.toml", "schema = 1\n");
    write(d.path(), "bundles/linux/base.toml", "schema = 1\n");
    let e = Repo::load(d.path()).unwrap_err();
    assert_eq!(e.codes(), ["duplicate-name"]);
    let m = &e.errors[0].message;
    assert!(
        m.contains("bundles/base.toml") && m.contains("bundles/linux/base.toml"),
        "{m}"
    );
}
