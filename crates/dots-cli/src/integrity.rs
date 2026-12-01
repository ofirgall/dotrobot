//! Source content hashes (specs/integrity, "Source content hashes").
//!
//! For each of the repo's own packages `dots.lock` keeps a `[[content]]` row with
//! `item = "pkg:<name>"`, `tree` = the hash of the package's tracked files as git stores them
//! (mode and blob id per path, so it is the same on every platform and line-ending setting) and
//! `rev` = the commit where that tree was first seen. `apply` writes a row only when the tree
//! differs from the locked one, so a commit that does not touch a package leaves the lock alone.
//! `verify` compares the committed tree with the row while the package is clean; a difference
//! means the package changed since it was locked, which the next full `apply` records. A hard
//! `integrity-mismatch` on a source is reserved for upstreams (v1.1).

use std::path::Path;
use std::process::Command;

use dots_core::{Diagnostic, Provenance};
use dots_files::sha256_hex;
use dots_lock::{ContentRow, Lock};
use dots_model::Repo;

/// The `[[content]]` item of a package's source tree.
pub fn item(pkg: &str) -> String {
    format!("pkg:{pkg}")
}

fn git(dir: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .ok()?;
    out.status.success().then_some(out.stdout)
}

/// The full commit the repo is at.
pub fn head(root: &Path) -> Option<String> {
    let out = git(root, &["rev-parse", "HEAD"])?;
    let s = String::from_utf8_lossy(&out).trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// Is every tracked file under `dir` identical to the commit?
fn clean(dir: &Path) -> bool {
    git(
        dir,
        &["status", "--porcelain", "--untracked-files=no", "--", "."],
    )
    .is_some_and(|o| o.is_empty())
}

/// `sha256:` of the tracked files under `dir` as git stores them: the sorted
/// `<mode> <blob id> <path>` lines of `git ls-files -s`. No file is read, so the hash does not
/// depend on line-ending conversion or exec bits of the checkout. Meaningful for a clean
/// package, where the blob ids are the content. `None` outside git or with nothing tracked.
pub fn tree_hash(dir: &Path) -> Option<String> {
    let listing = git(dir, &["ls-files", "-s", "-z", "--", "."])?;
    let mut lines: Vec<String> = Vec::new();
    for entry in listing.split(|b| *b == 0).filter(|p| !p.is_empty()) {
        let entry = String::from_utf8_lossy(entry);
        // `<mode> <oid> <stage>\t<path>`
        let (meta, path) = entry.split_once('\t')?;
        let mut f = meta.split(' ');
        let (mode, oid) = (f.next()?, f.next()?);
        lines.push(format!("{mode} {oid} {path}\n"));
    }
    if lines.is_empty() {
        return None;
    }
    lines.sort();
    Some(format!("sha256:{}", sha256_hex(lines.concat().as_bytes())))
}

/// The rows to record: every committed, unmodified package whose tree differs from its locked
/// row (or has none), at the current commit. Unchanged packages keep their row as it is.
pub fn source_rows(root: &Path, repo: &Repo, lock: &Lock) -> Vec<ContentRow> {
    let Some(rev) = head(root) else {
        return Vec::new();
    };
    repo.packages
        .iter()
        // A followed package is checked against its upstream's tree, not against this repo.
        .filter(|(_, p)| p.followed.is_none() && clean(&p.dir))
        .filter_map(|(name, p)| {
            let tree = tree_hash(&p.dir)?;
            let item = item(name);
            if lock.content_for(&item).and_then(|r| r.tree.as_ref()) == Some(&tree) {
                return None;
            }
            let mut row = ContentRow::new(&item);
            row.rev = Some(rev.clone());
            row.tree = Some(tree);
            Some(row)
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceStatus {
    Ok,
    /// Not comparable or out of date: uncommitted changes, or changed since it was locked.
    Unverified(String),
}

#[derive(Debug, Clone)]
pub struct SourceCheck {
    pub package: String,
    pub item: String,
    pub status: SourceStatus,
}

/// Compare the committed tree of every locked package with its row (only `only`, when given).
pub fn check_sources(
    _root: &Path,
    repo: &Repo,
    lock: &Lock,
    only: Option<&str>,
) -> Vec<SourceCheck> {
    let mut out = Vec::new();
    for (name, p) in &repo.packages {
        if only.is_some_and(|o| o != name) || p.followed.is_some() {
            continue;
        }
        let item = item(name);
        let Some(row) = lock.content_for(&item) else {
            continue;
        };
        let (Some(rev), Some(expected)) = (&row.rev, &row.tree) else {
            continue;
        };
        let status = if !clean(&p.dir) {
            SourceStatus::Unverified("uncommitted changes in the package".into())
        } else {
            match tree_hash(&p.dir) {
                Some(actual) if actual == *expected => SourceStatus::Ok,
                Some(_) => {
                    SourceStatus::Unverified(format!("changed since locked at {}", short(rev)))
                }
                None => SourceStatus::Unverified("the package has no tracked files".into()),
            }
        };
        out.push(SourceCheck {
            package: name.clone(),
            item,
            status,
        });
    }
    out
}

fn short(rev: &str) -> &str {
    rev.get(..8).unwrap_or(rev)
}

/// `integrity-mismatch` for a source whose content hashes differently from the lock.
pub fn mismatch_diag(item: &str, expected: &str, actual: &str, source: &str) -> Diagnostic {
    Diagnostic::from_code(
        "integrity-mismatch",
        &[("item", item), ("expected", expected), ("actual", actual)],
    )
    .with_provenance(Provenance {
        source: source.into(),
        file: Some(dots_lock::FILE.into()),
        line: None,
        col: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git_in(dir: &Path, args: &[&str]) {
        let o = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(
            o.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
    }

    #[test]
    fn the_tree_hash_ignores_line_ending_conversion_of_the_checkout() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("a");
        std::fs::create_dir_all(a.join("pkg")).unwrap();
        git_in(&a, &["init", "-q", "-b", "main"]);
        git_in(&a, &["config", "core.autocrlf", "false"]);
        std::fs::write(a.join("pkg/conf.txt"), "one\ntwo\n").unwrap();
        std::fs::write(a.join("pkg/run.sh"), "echo\n").unwrap();
        git_in(&a, &["add", "-A"]);
        git_in(&a, &["commit", "-q", "-m", "c"]);

        // The same commit checked out the way Git for Windows does by default.
        let b = tmp.path().join("b");
        git_in(
            tmp.path(),
            &[
                "clone",
                "-q",
                "-c",
                "core.autocrlf=true",
                a.to_str().unwrap(),
                b.to_str().unwrap(),
            ],
        );
        let crlf = std::fs::read(b.join("pkg/conf.txt")).unwrap();
        assert!(crlf.windows(2).any(|w| w == b"\r\n"), "the clone is CRLF");
        assert!(clean(&b.join("pkg")), "a CRLF checkout is clean");

        let (ha, hb) = (tree_hash(&a.join("pkg")), tree_hash(&b.join("pkg")));
        assert!(ha.is_some());
        assert_eq!(ha, hb);

        // A real content change does change it.
        std::fs::write(a.join("pkg/conf.txt"), "one\nthree\n").unwrap();
        git_in(&a, &["commit", "-qam", "edit"]);
        assert_ne!(tree_hash(&a.join("pkg")), ha);
    }
}
