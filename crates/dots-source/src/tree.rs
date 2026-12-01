//! Reading a source's files at a commit, without running any of its code (design D10).
//!
//! Files are unpacked from the object database (`ls-tree` + `cat-file --batch`), not checked
//! out: no `.gitattributes` filter, no `export-subst`, no hook, no submodule fetch can run, and
//! the bytes written are exactly the blobs the tree hash covers. Each path is validated
//! (no `..`, no `.git`, nothing absolute) and a symlink is only recreated when it points inside
//! the target directory; anything else is skipped with a `source-entry-skipped` warning.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Component, Path};
use std::process::Stdio;

use dots_core::Diagnostic;
use dots_model::Repo;
use tempfile::TempDir;

use crate::store::{Resolved, Store};

/// One entry of a commit's tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Git file mode: `100644`, `100755`, `120000` (symlink) or `160000` (submodule).
    pub mode: String,
    pub sha: String,
    pub path: String,
}

/// Which files [`Store::materialize`] unpacks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    /// Everything (what a followed upstream's `<data>/upstreams/<alias>/<rev>/` holds).
    All,
    /// Only what loading the repo model reads: `dots.toml`, `bundles/*.toml`,
    /// `packages/*/package.toml` and `packages/*/manual/*.md`. Enough for `search`.
    Model,
}

impl Filter {
    fn keeps(self, path: &str) -> bool {
        match self {
            Filter::All => true,
            Filter::Model => {
                let parts: Vec<&str> = path.split('/').collect();
                match parts.as_slice() {
                    ["dots.toml"] => true,
                    ["bundles", f] => f.ends_with(".toml"),
                    ["packages", _, "package.toml"] => true,
                    ["packages", _, "manual", f] => f.ends_with(".md"),
                    _ => false,
                }
            }
        }
    }
}

/// A source's repo model at one commit. The unpacked files live in a temporary directory that
/// goes away with this value.
pub struct SourceRepo {
    pub resolved: Resolved,
    pub repo: Repo,
    /// Lint warnings from loading, and the resolve/unpack warnings.
    pub warnings: Vec<Diagnostic>,
    dir: TempDir,
}

impl SourceRepo {
    /// The unpacked root (`Repo::root`).
    pub fn root(&self) -> &Path {
        self.dir.path()
    }
}

fn path_is_safe(path: &str) -> Result<(), &'static str> {
    if path.is_empty() || path.contains('\0') || (cfg!(windows) && path.contains('\\')) {
        return Err("the path is not usable here");
    }
    for c in Path::new(path).components() {
        match c {
            Component::Normal(n) => {
                let s = n.to_string_lossy();
                if s.eq_ignore_ascii_case(".git") {
                    return Err("it is inside a .git directory");
                }
            }
            _ => return Err("the path is absolute or climbs out of the checkout"),
        }
    }
    Ok(())
}

/// Does a symlink at `at` (a path inside the root) with `target` stay inside the root?
fn link_is_safe(at: &str, target: &str) -> bool {
    if target.is_empty() || Path::new(target).is_absolute() || target.starts_with('/') {
        return false;
    }
    let mut depth = Path::new(at).components().count() as i64 - 1;
    for c in Path::new(target).components() {
        match c {
            Component::Normal(_) => depth += 1,
            Component::CurDir => {}
            Component::ParentDir => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => return false,
        }
    }
    true
}

impl Store {
    /// Every entry of the tree at `r.commit` (recursive, files only).
    pub fn list_tree(&self, r: &Resolved) -> Result<Vec<Entry>, Diagnostic> {
        let out = self
            .git()
            .run_bytes(
                Some(&r.mirror),
                &["ls-tree", "-r", "-z", "--full-tree", &r.commit],
            )
            .map_err(|detail| git_failed(r, &detail))?;
        let mut v = Vec::new();
        for rec in out.split(|b| *b == 0).filter(|s| !s.is_empty()) {
            // `<mode> SP <type> SP <sha> TAB <path>`
            let text = String::from_utf8_lossy(rec);
            let Some((meta, path)) = text.split_once('\t') else {
                continue;
            };
            let mut f = meta.split(' ');
            let (Some(mode), Some(kind), Some(sha)) = (f.next(), f.next(), f.next()) else {
                continue;
            };
            if kind != "blob" && mode != "160000" {
                continue;
            }
            v.push(Entry {
                mode: mode.into(),
                sha: sha.into(),
                path: path.into(),
            });
        }
        Ok(v)
    }

    /// Does the tree at `r.commit` have this file?
    pub fn has_file(&self, r: &Resolved, path: &str) -> bool {
        self.git().succeeds(
            Some(&r.mirror),
            &["cat-file", "-e", &format!("{}:{path}", r.commit)],
        )
    }

    /// Unpack the commit's files into `dest` (created if needed). Returns the warnings for
    /// entries that were skipped.
    pub fn materialize(
        &self,
        r: &Resolved,
        dest: &Path,
        filter: Filter,
    ) -> Result<Vec<Diagnostic>, Diagnostic> {
        let name = r.source.to_string();
        let skip = |path: &str, detail: &str| {
            Diagnostic::from_code(
                "source-entry-skipped",
                &[("source", &name), ("path", path), ("detail", detail)],
            )
        };
        let entries: Vec<Entry> = self
            .list_tree(r)?
            .into_iter()
            .filter(|e| filter.keeps(&e.path))
            .collect();
        let mut warnings = Vec::new();
        let mut wanted: Vec<&Entry> = Vec::new();
        for e in &entries {
            if e.mode == "160000" {
                warnings.push(skip(&e.path, "submodules are not fetched"));
            } else if let Err(why) = path_is_safe(&e.path) {
                warnings.push(skip(&e.path, why));
            } else {
                wanted.push(e);
            }
        }
        std::fs::create_dir_all(dest).map_err(|e| io_failed(r, &e))?;

        // Blob contents through one `cat-file --batch`.
        let mut child = self
            .git()
            .command(Some(&r.mirror))
            .args(["cat-file", "--batch"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| io_failed(r, &e))?;
        let mut stdin = child.stdin.take().expect("piped stdin");
        let mut stdout = BufReader::new(child.stdout.take().expect("piped stdout"));
        let shas: Vec<String> = wanted.iter().map(|e| e.sha.clone()).collect();
        let writer = std::thread::spawn(move || {
            for s in shas {
                if writeln!(stdin, "{s}").is_err() {
                    break;
                }
            }
        });
        let mut links: Vec<(&Entry, String)> = Vec::new();
        let mut result: Result<(), Diagnostic> = Ok(());
        for e in &wanted {
            let mut header = String::new();
            let read = stdout.read_line(&mut header);
            let size = match read {
                Ok(n) if n > 0 => header
                    .split_whitespace()
                    .nth(2)
                    .and_then(|s| s.parse::<usize>().ok()),
                _ => None,
            };
            let Some(size) = size else {
                result = Err(git_failed(r, "cat-file ended early"));
                break;
            };
            let mut body = vec![0u8; size + 1]; // the blob and its trailing newline
            if let Err(err) = stdout.read_exact(&mut body) {
                result = Err(io_failed(r, &err));
                break;
            }
            body.truncate(size);
            let target = dest.join(&e.path);
            if e.mode == "120000" {
                links.push((e, String::from_utf8_lossy(&body).into_owned()));
                continue;
            }
            if let Some(parent) = target.parent()
                && let Err(err) = std::fs::create_dir_all(parent)
            {
                result = Err(io_failed(r, &err));
                break;
            }
            if let Err(err) = std::fs::write(&target, &body) {
                result = Err(io_failed(r, &err));
                break;
            }
            #[cfg(unix)]
            if e.mode == "100755" {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755));
            }
        }
        drop(stdout);
        let _ = child.kill();
        let _ = child.wait();
        let _ = writer.join();
        result?;

        // Symlinks last, so no file above was written through one.
        for (e, target) in links {
            if !link_is_safe(&e.path, &target) {
                warnings.push(skip(&e.path, "the symlink points outside the checkout"));
                continue;
            }
            #[cfg(unix)]
            {
                let at = dest.join(&e.path);
                if let Some(parent) = at.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                if let Err(err) = std::os::unix::fs::symlink(&target, &at) {
                    warnings.push(skip(&e.path, &format!("symlink failed: {err}")));
                }
            }
            #[cfg(not(unix))]
            warnings.push(skip(&e.path, "symlinks are not unpacked on this OS"));
        }
        Ok(warnings)
    }

    /// Read the dots repo model of a source at `r.commit`: unpack what loading needs into a
    /// temporary directory and parse it. The source's scripts and hooks are never executed.
    pub fn read_repo(&self, r: &Resolved) -> Result<SourceRepo, Vec<Diagnostic>> {
        let name = r.source.to_string();
        if !self.has_file(r, "dots.toml") {
            return Err(vec![Diagnostic::from_code(
                "source-not-dots-repo",
                &[("source", &name), ("rev", short(&r.commit))],
            )]);
        }
        let dir = tempfile::Builder::new()
            .prefix("dots-source-")
            .tempdir()
            .map_err(|e| vec![io_failed(r, &e)])?;
        let mut warnings = r.warnings.clone();
        warnings.extend(
            self.materialize(r, dir.path(), Filter::Model)
                .map_err(|d| vec![d])?,
        );
        match Repo::load(dir.path()) {
            Ok(l) => {
                warnings.extend(l.warnings);
                Ok(SourceRepo {
                    resolved: r.clone(),
                    repo: l.value,
                    warnings,
                    dir,
                })
            }
            Err(e) => Err(e.errors),
        }
    }
}

/// The 7-character abbreviation of a commit id.
pub fn short(commit: &str) -> &str {
    &commit[..commit.len().min(7)]
}

fn git_failed(r: &Resolved, detail: &str) -> Diagnostic {
    Diagnostic::from_code(
        "source-git-failed",
        &[
            ("source", &r.source.to_string()),
            ("detail", detail),
            ("mirror", &r.mirror.to_string_lossy()),
        ],
    )
}

fn io_failed(r: &Resolved, e: &std::io::Error) -> Diagnostic {
    git_failed(r, &e.to_string())
}
