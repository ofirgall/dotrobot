//! Source content hashes (specs/integrity, "Source content hashes").
//!
//! For each of the repo's own packages `dots.lock` keeps a `[[content]]` row with
//! `item = "pkg:<name>"`, `rev` = the repo commit and `tree` = the hash of the package's
//! tracked files at that commit. A row is only written while the package is committed and
//! unmodified, so the hash really is "the content at `rev`". `apply` and `verify` recompute it
//! when the repo is still at `rev` and the package is still clean: a different hash then means
//! the lock or the checkout was changed behind git's back (`integrity-mismatch`). When the repo
//! has moved on the row is simply out of date, which is not an error.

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

/// `sha256:` of the tracked files under `dir`: every `<mode> <path>\0<file hash>` line, sorted.
/// `None` outside git or when nothing is tracked there.
pub fn tree_hash(dir: &Path) -> Option<String> {
    let listing = git(dir, &["ls-files", "-z", "--", "."])?;
    let mut lines: Vec<String> = Vec::new();
    for rel in listing.split(|b| *b == 0).filter(|p| !p.is_empty()) {
        let rel = String::from_utf8_lossy(rel).into_owned();
        let path = dir.join(&rel);
        let meta = std::fs::symlink_metadata(&path).ok()?;
        let (kind, bytes) = if meta.file_type().is_symlink() {
            let t = std::fs::read_link(&path).ok()?;
            ("l", t.to_string_lossy().into_owned().into_bytes())
        } else {
            #[cfg(unix)]
            let exec = std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o111 != 0;
            #[cfg(not(unix))]
            let exec = false;
            (if exec { "x" } else { "f" }, std::fs::read(&path).ok()?)
        };
        lines.push(format!("{kind} {rel}\0{}\n", sha256_hex(&bytes)));
    }
    if lines.is_empty() {
        return None;
    }
    lines.sort();
    Some(format!("sha256:{}", sha256_hex(lines.concat().as_bytes())))
}

/// The rows to record: every package whose source is committed and unmodified.
pub fn source_rows(root: &Path, repo: &Repo) -> Vec<ContentRow> {
    let Some(rev) = head(root) else {
        return Vec::new();
    };
    repo.packages
        .iter()
        .filter(|(_, p)| clean(&p.dir))
        .filter_map(|(name, p)| {
            let mut row = ContentRow::new(&item(name));
            row.rev = Some(rev.clone());
            row.tree = Some(tree_hash(&p.dir)?);
            Some(row)
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceStatus {
    Ok,
    Mismatch {
        expected: String,
        actual: String,
    },
    /// Not comparable: the repo moved on, or the package has uncommitted changes.
    Unverified(String),
}

#[derive(Debug, Clone)]
pub struct SourceCheck {
    pub package: String,
    pub item: String,
    pub status: SourceStatus,
}

/// Recompute the tree hash of every locked package (only `only`, when given).
pub fn check_sources(
    root: &Path,
    repo: &Repo,
    lock: &Lock,
    only: Option<&str>,
) -> Vec<SourceCheck> {
    let head = head(root);
    let mut out = Vec::new();
    for (name, p) in &repo.packages {
        if only.is_some_and(|o| o != name) {
            continue;
        }
        let item = item(name);
        let Some(row) = lock.content_for(&item) else {
            continue;
        };
        let (Some(rev), Some(expected)) = (&row.rev, &row.tree) else {
            continue;
        };
        let status = if head.as_deref() != Some(rev.as_str()) {
            SourceStatus::Unverified(format!(
                "locked at {}, the repo is at {}",
                short(rev),
                head.as_deref().map_or("an unknown commit", short)
            ))
        } else if !clean(&p.dir) {
            SourceStatus::Unverified("uncommitted changes in the package".into())
        } else {
            match tree_hash(&p.dir) {
                Some(actual) if actual == *expected => SourceStatus::Ok,
                Some(actual) => SourceStatus::Mismatch {
                    expected: expected.clone(),
                    actual,
                },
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

/// What `apply` refuses on: the mismatching sources.
pub fn source_errors(root: &Path, repo: &Repo, lock: &Lock) -> Vec<Diagnostic> {
    check_sources(root, repo, lock, None)
        .into_iter()
        .filter_map(|c| match c.status {
            SourceStatus::Mismatch { expected, actual } => Some(mismatch_diag(
                &c.item,
                &expected,
                &actual,
                "dots.lock [[content]] (tree hash at the locked rev)",
            )),
            _ => None,
        })
        .collect()
}
