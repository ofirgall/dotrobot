//! Category folders, shared by Packages and Bundles: from items that know where they live,
//! the folders directly below the one being viewed and the items directly in it.
//!
//! A category is an item's repo-relative path without its root (`packages/` or `bundles/`) and
//! without the item's own last segment (a package's directory, a bundle's file name):
//! `packages/desktop/linux/alacritty` is in `desktop/linux`, `packages/git` in the top level
//! (`""`). An item without a path (installed but not in the repo) has no category either.

/// One item and where it lives.
#[derive(Debug, Clone)]
pub struct Entry<T> {
    pub item: T,
    /// `/`-separated folder path; `""` for the top level.
    pub category: String,
    /// The item needs someone to act (counted on its folders).
    pub attention: bool,
}

impl<T> Entry<T> {
    pub fn new(item: T, path: Option<&str>, root: &str, attention: bool) -> Entry<T> {
        Entry {
            item,
            category: category(path, root),
            attention,
        }
    }
}

/// A folder below the one being viewed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    /// The whole path (`desktop/linux`): what a [`crate::nav::Node::Folder`] holds.
    pub path: String,
    /// The path relative to the viewed folder (`linux` inside `desktop`).
    pub name: String,
    /// Items in it and in every folder below it.
    pub count: usize,
    /// How many of those need attention.
    pub attention: usize,
}

/// The category of an item with repo-relative `path` (`packages/cli/ripgrep`) under `root`
/// (`packages`): the folders between the two.
pub fn category(path: Option<&str>, root: &str) -> String {
    let Some(path) = path else {
        return String::new();
    };
    let rest = path
        .trim_start_matches("./")
        .strip_prefix(root)
        .map_or(path, |r| r.trim_start_matches('/'));
    let mut segs: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
    segs.pop();
    segs.join("/")
}

/// Whether anything lives in a folder.
pub fn has_folders<T>(entries: &[Entry<T>]) -> bool {
    entries.iter().any(|e| !e.category.is_empty())
}

/// `category` is `folder` or below it (everything is below the top level, `""`).
fn within(category: &str, folder: &str) -> bool {
    folder.is_empty()
        || category == folder
        || category
            .strip_prefix(folder)
            .is_some_and(|r| r.starts_with('/'))
}

/// The items in `folder` and below it.
pub fn subtree<'a, T>(entries: &'a [Entry<T>], folder: &str) -> Vec<&'a Entry<T>> {
    entries
        .iter()
        .filter(|e| within(&e.category, folder))
        .collect()
}

/// The items directly in `folder`.
pub fn direct<'a, T>(entries: &'a [Entry<T>], folder: &str) -> Vec<&'a Entry<T>> {
    entries.iter().filter(|e| e.category == folder).collect()
}

/// Every folder below `folder`, at any depth, by path.
pub fn descendants<T>(entries: &[Entry<T>], folder: &str) -> Vec<Folder> {
    let mut found: std::collections::BTreeMap<String, (usize, usize)> = Default::default();
    for e in subtree(entries, folder) {
        let rest = if folder.is_empty() {
            e.category.as_str()
        } else {
            e.category
                .strip_prefix(folder)
                .map_or("", |r| r.trim_start_matches('/'))
        };
        let mut path = folder.to_string();
        for seg in rest.split('/').filter(|s| !s.is_empty()) {
            if !path.is_empty() {
                path.push('/');
            }
            path.push_str(seg);
            let n = found.entry(path.clone()).or_default();
            n.0 += 1;
            n.1 += usize::from(e.attention);
        }
    }
    found
        .into_iter()
        .map(|(path, (count, attention))| Folder {
            name: if folder.is_empty() {
                path.clone()
            } else {
                path[folder.len() + 1..].to_string()
            },
            path,
            count,
            attention,
        })
        .collect()
}

/// The folders directly below `folder`, by name.
pub fn subfolders<T>(entries: &[Entry<T>], folder: &str) -> Vec<Folder> {
    descendants(entries, folder)
        .into_iter()
        .filter(|f| !f.name.contains('/'))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(name: &'static str, path: Option<&str>, attention: bool) -> Entry<&'static str> {
        Entry::new(name, path, "packages", attention)
    }

    fn repo() -> Vec<Entry<&'static str>> {
        vec![
            e("ripgrep", Some("packages/cli/ripgrep"), true),
            e("fd", Some("packages/cli/fd"), false),
            e("alacritty", Some("packages/desktop/linux/alacritty"), false),
            e("sway", Some("packages/desktop/linux/sway"), true),
            e("firefox", Some("packages/desktop/firefox"), false),
            e("git", Some("packages/git"), false),
            e("htop", None, false),
        ]
    }

    fn names(v: &[&Entry<&'static str>]) -> Vec<&'static str> {
        v.iter().map(|e| e.item).collect()
    }

    #[test]
    fn the_category_is_the_path_between_the_root_and_the_item() {
        assert_eq!(category(Some("packages/cli/ripgrep"), "packages"), "cli");
        assert_eq!(
            category(Some("packages/desktop/linux/sway"), "packages"),
            "desktop/linux"
        );
        assert_eq!(category(Some("packages/git"), "packages"), "");
        assert_eq!(category(None, "packages"), "");
        // A bundle's last segment is its file.
        assert_eq!(
            category(Some("bundles/mac/mac-desktop.toml"), "bundles"),
            "mac"
        );
        assert_eq!(category(Some("bundles/base.toml"), "bundles"), "");
    }

    #[test]
    fn nested_categories_count_everything_below_them() {
        let r = repo();
        let top = subfolders(&r, "");
        let got: Vec<_> = top
            .iter()
            .map(|f| (f.name.as_str(), f.count, f.attention))
            .collect();
        assert_eq!(got, [("cli", 2, 1), ("desktop", 3, 1)]);
        let desktop = subfolders(&r, "desktop");
        let got: Vec<_> = desktop
            .iter()
            .map(|f| (f.name.as_str(), f.path.as_str(), f.count, f.attention))
            .collect();
        assert_eq!(got, [("linux", "desktop/linux", 2, 1)]);
        assert!(subfolders(&r, "desktop/linux").is_empty());
    }

    #[test]
    fn the_items_directly_in_a_folder_exclude_its_subfolders() {
        let r = repo();
        assert_eq!(names(&direct(&r, "desktop")), ["firefox"]);
        assert_eq!(names(&direct(&r, "desktop/linux")), ["alacritty", "sway"]);
        assert_eq!(
            names(&subtree(&r, "desktop")),
            ["alacritty", "sway", "firefox"]
        );
    }

    #[test]
    fn top_level_items_and_items_without_a_path_have_no_folder() {
        let r = repo();
        assert_eq!(names(&direct(&r, "")), ["git", "htop"]);
        assert_eq!(subtree(&r, "").len(), r.len());
    }

    #[test]
    fn a_folder_name_is_not_a_prefix_match() {
        let r = vec![
            e("a", Some("packages/cli/a"), false),
            e("b", Some("packages/cli2/b"), false),
        ];
        assert_eq!(names(&subtree(&r, "cli")), ["a"]);
    }

    #[test]
    fn a_flat_repo_has_no_folders() {
        let r = vec![
            e("git", Some("packages/git"), false),
            e("htop", None, false),
        ];
        assert!(!has_folders(&r));
        assert!(subfolders(&r, "").is_empty());
        assert!(descendants(&r, "").is_empty());
        assert!(has_folders(&repo()));
    }

    #[test]
    fn descendants_reach_every_depth() {
        let r = repo();
        let all: Vec<_> = descendants(&r, "").into_iter().map(|f| f.path).collect();
        assert_eq!(all, ["cli", "desktop", "desktop/linux"]);
    }
}
