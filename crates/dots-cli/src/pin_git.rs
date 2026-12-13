//! The git side of `dots pin --from-build --staged`: the index copy of a `package.toml`, written
//! from the index blob so a partial commit gets the new `min_rev` and nothing else.

use std::path::Path;

use crate::pin_rev::{git_out, git_raw, min_rev_of};

/// `Some("merge")`, ... when the repo at `root` is in the middle of one; the hook must not run
/// then.
pub(crate) fn in_progress(root: &Path) -> Option<&'static str> {
    [
        ("MERGE_HEAD", "merge"),
        ("CHERRY_PICK_HEAD", "cherry-pick"),
        ("REVERT_HEAD", "revert"),
        ("rebase-merge", "rebase"),
        ("rebase-apply", "rebase"),
    ]
    .into_iter()
    .find_map(|(name, what)| {
        let p = git_out(root, &["rev-parse", "--git-path", name]).ok()?;
        let p = Path::new(&p);
        let full = if p.is_absolute() {
            p.to_path_buf()
        } else {
            root.join(p)
        };
        full.exists().then_some(what)
    })
}

/// A tracked `package.toml` as the index has it.
pub(crate) struct StagedFile {
    /// The index blob's text.
    pub(crate) text: String,
    mode: String,
    /// The path from the repository top (what `update-index` takes).
    path: String,
    /// The staged `min_rev` differs from `HEAD`'s (a file new in the index counts when it has
    /// one): somebody edited it for this commit.
    pub(crate) hand_edit: bool,
}

impl StagedFile {
    /// `Ok(None)`: the file is not in the index (or not under `root`).
    pub(crate) fn read(root: &Path, file: &Path, id: &str) -> Result<Option<StagedFile>, String> {
        let Ok(rel) = file.strip_prefix(root) else {
            return Ok(None);
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        let prefix = git_out(root, &["rev-parse", "--show-prefix"])?;
        let listed = git_out(root, &["ls-files", "--stage", "--", &rel])?;
        let mut rows = listed.lines();
        let Some(row) = rows.next() else {
            return Ok(None);
        };
        if rows.next().is_some() {
            return Err("the file has unresolved conflicts".into());
        }
        let (meta, _) = row.split_once('\t').ok_or("unexpected `ls-files` output")?;
        let mut f = meta.split_whitespace();
        let (mode, sha, stage) = (
            f.next().unwrap_or(""),
            f.next().unwrap_or(""),
            f.next().unwrap_or(""),
        );
        if stage != "0" || mode.is_empty() || sha.is_empty() {
            return Err("the file has unresolved conflicts".into());
        }
        let text = git_raw(root, &["cat-file", "blob", sha], None)?;
        let head = head_copy(root, &rel);
        let head_min = head.and_then(|t| min_rev_of(&t, id));
        Ok(Some(StagedFile {
            hand_edit: min_rev_of(&text, id) != head_min,
            text,
            mode: mode.to_string(),
            path: format!("{prefix}{rel}"),
        }))
    }

    /// Store `new_text` as the index copy.
    pub(crate) fn write_index(&self, root: &Path, new_text: &str) -> Result<(), String> {
        let sha = git_raw(root, &["hash-object", "-w", "--stdin"], Some(new_text))?;
        let cache = format!("{},{},{}", self.mode, sha.trim(), self.path);
        git_raw(root, &["update-index", "--cacheinfo", &cache], None).map(|_| ())
    }
}

/// `HEAD`'s copy of the package file at `rel` (a path from `root`). A package moved to another
/// category since `HEAD` has no file at `rel` there: its copy is the one at the package's old
/// path, found by name (the package directory's name), when exactly one `HEAD` package has it.
fn head_copy(root: &Path, rel: &str) -> Option<String> {
    if let Ok(t) = git_raw(root, &["cat-file", "blob", &format!("HEAD:./{rel}")], None) {
        return Some(t);
    }
    let name = Path::new(rel).parent()?.file_name()?.to_str()?;
    let listed = git_out(
        root,
        &["ls-tree", "-r", "--name-only", "HEAD", "--", "packages"],
    )
    .ok()?;
    let tail = format!("/{name}/package.toml");
    let mut found = listed.lines().filter(|p| p.ends_with(&tail));
    let old = found.next()?;
    if found.next().is_some() {
        return None;
    }
    git_raw(root, &["cat-file", "blob", &format!("HEAD:./{old}")], None).ok()
}
