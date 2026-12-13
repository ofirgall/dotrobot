//! Discovery of packages and bundles under `packages/` and `bundles/`, with category folders
//! of any depth. Shared by [`Repo::load`](crate::Repo::load) and by readers of unpacked source
//! trees ([`index_tree`]).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::follow::ItemKind;

/// One name found at more than one place. `paths` are repo-relative (a package's directory, a
/// bundle's file), in walk order, never fewer than two.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Duplicate {
    pub kind: ItemKind,
    pub name: String,
    pub paths: Vec<String>,
}

/// What a walk of `packages/` found.
#[derive(Debug, Clone, Default)]
pub struct PackageWalk {
    /// `(name, dir)` for every directory that holds a `package.toml`, in sorted order.
    pub packages: Vec<(String, PathBuf)>,
    /// The topmost directories whose whole subtree holds no `package.toml`.
    pub empty: Vec<PathBuf>,
}

fn sorted_entries(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut v: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
    v.sort();
    v
}

fn is_hidden(p: &Path) -> bool {
    p.file_name()
        .and_then(|n| n.to_str())
        .is_none_or(|n| n.starts_with('.'))
}

/// Walk `packages_dir`: a directory with `package.toml` is a package (a leaf, never descended
/// into); any other directory is a category and is descended into. Dot-directories are skipped.
pub fn walk_packages(packages_dir: &Path) -> PackageWalk {
    let mut out = PackageWalk::default();
    for dir in sorted_entries(packages_dir) {
        walk_package_dir(&dir, &mut out);
    }
    out
}

/// Returns whether the subtree of `dir` holds a package.
fn walk_package_dir(dir: &Path, out: &mut PackageWalk) -> bool {
    if !dir.is_dir() || is_hidden(dir) {
        return true; // not a candidate: never reported as empty
    }
    if dir.join("package.toml").exists() {
        if let Some(name) = dir.file_name().and_then(|n| n.to_str()) {
            out.packages.push((name.to_string(), dir.to_path_buf()));
        }
        return true;
    }
    let (found_before, empty_before) = (out.packages.len(), out.empty.len());
    for child in sorted_entries(dir) {
        walk_package_dir(&child, out);
    }
    if out.packages.len() == found_before {
        out.empty.truncate(empty_before);
        out.empty.push(dir.to_path_buf());
        false
    } else {
        true
    }
}

/// Walk `bundles_dir`: every `*.toml` at any depth is a bundle named by its stem.
/// Dot-directories are skipped.
pub fn walk_bundles(bundles_dir: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    walk_bundle_dir(bundles_dir, &mut out);
    out
}

fn walk_bundle_dir(dir: &Path, out: &mut Vec<(String, PathBuf)>) {
    for p in sorted_entries(dir) {
        if is_hidden(&p) {
            continue;
        }
        if p.is_dir() {
            walk_bundle_dir(&p, out);
        } else if p.extension().and_then(|e| e.to_str()) == Some("toml")
            && let Some(stem) = p.file_stem().and_then(|s| s.to_str())
        {
            out.push((stem.to_string(), p));
        }
    }
}

/// Group `(name, path)` pairs: the first path of each name, and every name seen twice or more.
/// A duplicated name is dropped from the map.
pub(crate) fn group(
    kind: ItemKind,
    items: impl IntoIterator<Item = (String, String)>,
) -> (BTreeMap<String, String>, Vec<Duplicate>) {
    let mut all: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (name, path) in items {
        all.entry(name).or_default().push(path);
    }
    let mut map = BTreeMap::new();
    let mut dups = Vec::new();
    for (name, mut paths) in all {
        if paths.len() == 1 {
            map.insert(name, paths.remove(0));
        } else {
            dups.push(Duplicate { kind, name, paths });
        }
    }
    (map, dups)
}

fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// Index an unpacked tree (a source repo checkout or archive): package name to repo-relative
/// directory (`packages/term/ghostty`), bundle name to repo-relative file
/// (`bundles/desktop/mac.toml`), and every name found twice (dropped from the maps).
#[allow(clippy::type_complexity)]
pub fn index_tree(
    root: &Path,
) -> (
    BTreeMap<String, String>,
    BTreeMap<String, String>,
    Vec<Duplicate>,
) {
    let pk = walk_packages(&root.join("packages"))
        .packages
        .into_iter()
        .map(|(n, d)| (n, rel(root, &d)));
    let bd = walk_bundles(&root.join("bundles"))
        .into_iter()
        .map(|(n, p)| (n, rel(root, &p)));
    let (packages, mut dups) = group(ItemKind::Package, pk);
    let (bundles, bdups) = group(ItemKind::Bundle, bd);
    dups.extend(bdups);
    (packages, bundles, dups)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn touch(root: &Path, rel: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, "").unwrap();
    }

    #[test]
    fn nested_package_and_bundle() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        touch(r, "packages/dev/rust/nextest/package.toml");
        touch(r, "packages/ripgrep/package.toml");
        touch(r, "bundles/desktop/mac.toml");
        touch(r, "bundles/base.toml");
        let (p, b, dups) = index_tree(r);
        assert_eq!(p["nextest"], "packages/dev/rust/nextest");
        assert_eq!(p["ripgrep"], "packages/ripgrep");
        assert_eq!(b["mac"], "bundles/desktop/mac.toml");
        assert_eq!(b["base"], "bundles/base.toml");
        assert!(dups.is_empty());
    }

    #[test]
    fn package_dir_is_a_leaf() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        touch(r, "packages/ghostty/package.toml");
        touch(r, "packages/ghostty/themes/dark/package.toml");
        let (p, _, _) = index_tree(r);
        assert_eq!(p.keys().collect::<Vec<_>>(), ["ghostty"]);
    }

    #[test]
    fn dot_dirs_are_skipped() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        touch(r, "packages/.git/x/package.toml");
        touch(r, "packages/cli/.hidden/y/package.toml");
        touch(r, "packages/cli/fd/package.toml");
        touch(r, "bundles/.old/z.toml");
        let (p, b, _) = index_tree(r);
        assert_eq!(p.keys().collect::<Vec<_>>(), ["fd"]);
        assert!(b.is_empty());
    }

    #[test]
    fn empty_subtrees_are_reported_at_the_top() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        fs::create_dir_all(r.join("packages/old/deeper")).unwrap();
        touch(r, "packages/cli/fd/package.toml");
        fs::create_dir_all(r.join("packages/cli/gone")).unwrap();
        let w = walk_packages(&r.join("packages"));
        let empty: Vec<_> = w.empty.iter().map(|p| rel(r, p)).collect();
        assert_eq!(empty, ["packages/cli/gone", "packages/old"]);
    }

    #[test]
    fn duplicates_are_dropped_and_listed() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        touch(r, "packages/cli/fd/package.toml");
        touch(r, "packages/work/fd/package.toml");
        touch(r, "bundles/base.toml");
        touch(r, "bundles/linux/base.toml");
        let (p, b, dups) = index_tree(r);
        assert!(p.is_empty() && b.is_empty());
        assert_eq!(dups.len(), 2);
        assert_eq!(dups[0].paths, ["packages/cli/fd", "packages/work/fd"]);
    }
}
