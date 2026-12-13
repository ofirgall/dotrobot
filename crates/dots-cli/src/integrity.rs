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

// ------------------------------------------------------------------ upstream content hashes

/// One recomputed hash of a followed upstream's content or of an author pin, with where the
/// expectation came from. `status` is `ok`, `mismatch` or `unverified`.
#[derive(Debug, Clone)]
pub struct Finding {
    /// `upstream` (a `[[content]]` row of a followed item) or `pin` (an `[integrity]` pin).
    pub kind: &'static str,
    pub item: String,
    pub subject: String,
    pub status: &'static str,
    pub expected: Option<String>,
    pub actual: Option<String>,
    pub source: String,
    pub detail: Option<String>,
}

impl Finding {
    pub fn is_mismatch(&self) -> bool {
        self.status == "mismatch"
    }

    /// The `integrity-mismatch` error of a mismatching finding.
    pub fn diagnostic(&self) -> Diagnostic {
        mismatch_diag(
            &self.item,
            self.expected.as_deref().unwrap_or("-"),
            self.actual.as_deref().unwrap_or("-"),
            &self.source,
        )
    }
}

const UPSTREAM_SOURCE: &str = "dots.lock [[content]] (the upstream's git tree at the locked rev)";

/// Does `only` (a `verify <item>` argument) name this followed item: its `[[content]]` id, its
/// alias or its name in the upstream?
fn names_item(only: Option<&str>, alias: &str, id: &str, name: &str) -> bool {
    only.is_none_or(|o| o == id || o == alias || o == name)
}

/// Recompute the git tree (or blob, for a bundle) of every followed item that `rows` records
/// for `alias`, from the checkout dots unpacked at `<data>/upstreams/<alias>/<rev>/`. A checkout
/// whose bytes were changed after it was unpacked, or a row that does not describe the pinned
/// rev's content (a rewritten or hand-edited lock), is a `mismatch`. A missing checkout is
/// `unverified`: the next load unpacks it again from the mirror.
pub fn check_rows(
    dirs: &dots_core::Dirs,
    alias: &str,
    rev: &str,
    rows: &[&ContentRow],
    only: Option<&str>,
) -> Vec<Finding> {
    let checkout = dirs.upstream(alias, rev);
    let git = dots_source::Git::find().ok();
    let mut out = Vec::new();
    // Built on first use: the checkout may be absent, and categories put items anywhere in it.
    let mut index: Option<crate::sources::SourceIndex> = None;
    for row in rows {
        let Some((kind, name, _)) = crate::sources::content_item(&row.item, alias) else {
            continue;
        };
        if !names_item(only, alias, &row.item, &name) {
            continue;
        }
        let mut f = Finding {
            kind: "upstream",
            item: row.item.clone(),
            subject: format!("{alias} @ {}", short(rev)),
            status: "unverified",
            expected: row.tree.clone(),
            actual: None,
            source: UPSTREAM_SOURCE.into(),
            detail: None,
        };
        let Some(expected) = row.tree.clone() else {
            continue;
        };
        if row.rev.as_deref() != Some(rev) {
            f.detail = Some(format!(
                "the row was recorded at {}, not at the pinned rev",
                row.rev.as_deref().map_or("-", short)
            ));
            out.push(f);
            continue;
        }
        if !checkout.is_dir() {
            f.detail = Some("the checkout is not on this machine yet (apply unpacks it)".into());
            out.push(f);
            continue;
        }
        let Some(git) = &git else {
            f.detail = Some("git is not available".into());
            out.push(f);
            continue;
        };
        let index = index.get_or_insert_with(|| crate::sources::SourceIndex::from_tree(&checkout));
        let path = index.path(kind, &name);
        let at = checkout.join(&path);
        let actual = match kind {
            dots_model::ItemKind::Package => git.tree_id_of_dir(&at),
            dots_model::ItemKind::Bundle => git.blob_id_of_file(&at),
        };
        match actual {
            Ok(a) if a == expected => {
                f.status = "ok";
                f.actual = Some(a);
            }
            Ok(a) => {
                f.status = "mismatch";
                f.actual = Some(a);
                f.detail = Some(format!(
                    "the unpacked copy of {alias} at {} differs from what the lock recorded",
                    short(rev)
                ));
            }
            Err(e) if !at.exists() => {
                f.status = "mismatch";
                f.actual = Some("missing".into());
                f.detail = Some(format!("{} is gone from the checkout ({e})", path));
            }
            Err(e) => f.detail = Some(format!("could not hash it: {e}")),
        }
        out.push(f);
    }
    out
}

/// [`check_rows`] for every pinned upstream of `lock`.
pub fn check_upstreams(dirs: &dots_core::Dirs, lock: &Lock, only: Option<&str>) -> Vec<Finding> {
    let mut out = Vec::new();
    for up in &lock.upstream {
        let rows = crate::sources::rows_of(lock, &up.alias);
        out.extend(check_rows(dirs, &up.alias, &up.rev, &rows, only));
    }
    out
}

// ------------------------------------------------------------------ author pins

/// The `tree` pin of a package: the SHA-256 of its `sha256sum` listing, that is one
/// `<hex>  <path>` line per file under the package directory (paths relative to it, `/`
/// separators, sorted bytewise), without the top-level `package.toml`, which can hold the pin
/// itself. `None` when the directory cannot be read.
pub fn pin_tree_hash(dir: &Path) -> Option<String> {
    fn walk(dir: &Path, rel: &str, out: &mut Vec<(String, String)>) -> Option<()> {
        for e in std::fs::read_dir(dir).ok()?.filter_map(Result::ok) {
            let name = e.file_name().to_string_lossy().into_owned();
            let path = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            if e.path().is_dir() {
                walk(&e.path(), &path, out)?;
            } else if !(rel.is_empty() && name == "package.toml") {
                out.push((path, sha256_hex(&std::fs::read(e.path()).ok()?)));
            }
        }
        Some(())
    }
    let mut files = Vec::new();
    walk(dir, "", &mut files)?;
    files.sort();
    let listing: String = files.iter().map(|(p, h)| format!("{h}  {p}\n")).collect();
    Some(format!("sha256:{}", sha256_hex(listing.as_bytes())))
}

const PIN_SOURCE: &str = "the package's [integrity] pin (package.toml or an override)";

/// Check every `[integrity]` author pin (`"<path>" = "sha256:..."` and `tree`) of the packages
/// of `repo` (only the package `only`, when given) against the files under the package
/// directory, which for a followed package is the pinned checkout. A pin that is not a SHA-256,
/// or whose file is gone, is a mismatch too.
pub fn check_pins(repo: &Repo, only: Option<&str>) -> Vec<Finding> {
    let mut out = Vec::new();
    for (name, p) in &repo.packages {
        let Some(dots_model::Integrity::Pins(pins)) = &p.integrity else {
            continue;
        };
        if only.is_some_and(|o| o != name) {
            continue;
        }
        for (key, want) in pins {
            let subject = if key == "tree" {
                format!("{} (tree)", p.rel)
            } else {
                format!("{}/{key}", p.rel)
            };
            let mut f = Finding {
                kind: "pin",
                item: name.clone(),
                subject,
                status: "mismatch",
                expected: Some(want.clone()),
                actual: None,
                source: PIN_SOURCE.into(),
                detail: None,
            };
            let Some(expected) = dots_providers::verify::normalize_hash(want) else {
                f.detail = Some("the pin is not a `sha256:` hash of 64 hex digits".into());
                out.push(f);
                continue;
            };
            f.expected = Some(format!("sha256:{expected}"));
            let actual = if key == "tree" {
                pin_tree_hash(&p.dir)
            } else if is_inside(key) {
                std::fs::read(p.dir.join(key))
                    .ok()
                    .map(|b| format!("sha256:{}", sha256_hex(&b)))
            } else {
                f.detail = Some("the pinned path is not inside the package".into());
                out.push(f);
                continue;
            };
            match actual {
                Some(a) if a == f.expected.clone().unwrap_or_default() => {
                    f.status = "ok";
                    f.actual = Some(a);
                }
                Some(a) => f.actual = Some(a),
                None => {
                    f.actual = Some("missing".into());
                    f.detail = Some("the pinned file is not in the package".into());
                }
            }
            out.push(f);
        }
    }
    out
}

/// What stops an `apply` before anything runs: a followed upstream whose unpacked content no
/// longer matches the lock, and an author pin of a package in the resolved set that its files
/// no longer meet (`integrity-mismatch` each, naming the item and both hashes).
pub fn refusals(
    dirs: &dots_core::Dirs,
    repo: &Repo,
    lock: &Lock,
    active: &std::collections::BTreeSet<String>,
) -> Vec<Diagnostic> {
    let mut out: Vec<Diagnostic> = check_upstreams(dirs, lock, None)
        .into_iter()
        .filter(Finding::is_mismatch)
        .map(|f| f.diagnostic())
        .collect();
    out.extend(
        check_pins(repo, None)
            .into_iter()
            .filter(|f| f.is_mismatch() && active.contains(&f.item))
            .map(|f| f.diagnostic()),
    );
    out
}

/// A relative path with no `..`, root or prefix component.
fn is_inside(p: &str) -> bool {
    use std::path::Component;
    !p.is_empty()
        && Path::new(p)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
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
