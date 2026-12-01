//! The git object ids of files and directories that are on disk, computed without a repository
//! to read from: a checkout that dots unpacked from a source can be compared with the tree id
//! `dots.lock` recorded for it. No filter, attribute or hook is applied (`--no-filters`, and
//! the objects are never written), so the id depends only on the bytes, the exec bit and the
//! names, exactly as for the commit it was unpacked from.

use std::io::Write;
use std::path::Path;
use std::process::Stdio;

use crate::Git;

/// A directory entry: slashed path from the root, git mode, and the link target of a symlink
/// (whose blob is the target text).
struct Item {
    rel: String,
    mode: &'static str,
    target: Option<String>,
}

fn walk(dir: &Path, rel: &str, out: &mut Vec<Item>) -> Result<(), String> {
    let mut names: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(Result::ok)
        .collect();
    names.sort_by_key(|e| e.file_name());
    for e in names {
        let name = e.file_name().to_string_lossy().into_owned();
        let path = if rel.is_empty() {
            name.clone()
        } else {
            format!("{rel}/{name}")
        };
        let ft = e.file_type().map_err(|e| e.to_string())?;
        if ft.is_dir() {
            walk(&e.path(), &path, out)?;
        } else if ft.is_symlink() {
            let t = std::fs::read_link(e.path()).map_err(|e| e.to_string())?;
            out.push(Item {
                rel: path,
                mode: "120000",
                target: Some(t.to_string_lossy().into_owned()),
            });
        } else {
            out.push(Item {
                rel: path,
                mode: file_mode(&e.metadata().map_err(|e| e.to_string())?)?,
                target: None,
            });
        }
    }
    Ok(())
}

#[cfg(unix)]
fn file_mode(m: &std::fs::Metadata) -> Result<&'static str, String> {
    use std::os::unix::fs::PermissionsExt;
    Ok(if m.permissions().mode() & 0o111 != 0 {
        "100755"
    } else {
        "100644"
    })
}

/// The exec bit is not on disk here, so the id would not match the commit's.
#[cfg(not(unix))]
fn file_mode(_: &std::fs::Metadata) -> Result<&'static str, String> {
    Err("file modes are not available on this OS".into())
}

impl Git {
    /// The id git gives the blob holding `bytes`.
    fn blob_id_of_bytes(&self, bytes: &[u8]) -> Result<String, String> {
        let mut child = self
            .command(None)
            .args(["hash-object", "--no-filters", "--stdin"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("could not run git: {e}"))?;
        child
            .stdin
            .take()
            .expect("piped stdin")
            .write_all(bytes)
            .map_err(|e| e.to_string())?;
        let out = child.wait_with_output().map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err("git hash-object failed".into());
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    /// The id git gives the blob of the file at `path` (no line-ending or attribute filter).
    pub fn blob_id_of_file(&self, path: &Path) -> Result<String, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        self.blob_id_of_bytes(&bytes)
    }

    /// The id of the git tree that holds every file under `dir` (symlinks as links, the exec
    /// bit as mode `100755`): what `git rev-parse <commit>:<path>` says for the commit `dir`
    /// was unpacked from. An error says why it cannot be computed (a file name with a newline,
    /// an OS without file modes).
    pub fn tree_id_of_dir(&self, dir: &Path) -> Result<String, String> {
        let mut items = Vec::new();
        walk(dir, "", &mut items)?;
        let mut paths = String::new();
        let mut files: Vec<usize> = Vec::new();
        for (i, it) in items.iter().enumerate() {
            if it.rel.contains('\n') {
                return Err(format!("`{}` has a newline in its name", it.rel));
            }
            if it.target.is_none() {
                files.push(i);
                paths.push_str(&dir.join(&it.rel).to_string_lossy());
                paths.push('\n');
            }
        }
        let mut ids: Vec<Option<String>> = vec![None; items.len()];
        if !files.is_empty() {
            let mut child = self
                .command(None)
                .args(["hash-object", "--no-filters", "--stdin-paths"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| format!("could not run git: {e}"))?;
            let mut stdin = child.stdin.take().expect("piped stdin");
            let writer = std::thread::spawn(move || stdin.write_all(paths.as_bytes()));
            let out = child.wait_with_output().map_err(|e| e.to_string())?;
            let _ = writer.join();
            if !out.status.success() {
                return Err("git hash-object failed".into());
            }
            let text = String::from_utf8_lossy(&out.stdout);
            let got: Vec<&str> = text.lines().collect();
            if got.len() != files.len() {
                return Err("git hash-object answered short".into());
            }
            for (slot, id) in files.iter().zip(got) {
                ids[*slot] = Some(id.to_string());
            }
        }
        for (i, it) in items.iter().enumerate() {
            if let Some(t) = &it.target {
                ids[i] = Some(self.blob_id_of_bytes(t.as_bytes())?);
            }
        }
        let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
        let gd = tmp.path().join("g");
        self.run(
            None,
            &["init", "-q", "--bare", "--template=", &gd.to_string_lossy()],
        )?;
        let index = tmp.path().join("index");
        let mut lines = String::new();
        for (it, id) in items.iter().zip(&ids) {
            lines.push_str(&format!(
                "{} {}\t{}\n",
                it.mode,
                id.as_deref().unwrap_or_default(),
                it.rel
            ));
        }
        let mut child = self
            .command(Some(&gd))
            .env("GIT_INDEX_FILE", &index)
            .args(["update-index", "--add", "--index-info"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("could not run git: {e}"))?;
        let mut stdin = child.stdin.take().expect("piped stdin");
        let writer = std::thread::spawn(move || stdin.write_all(lines.as_bytes()));
        let out = child.wait_with_output().map_err(|e| e.to_string())?;
        let _ = writer.join();
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        let out = self
            .command(Some(&gd))
            .env("GIT_INDEX_FILE", &index)
            .args(["write-tree", "--missing-ok"])
            .output()
            .map_err(|e| format!("could not run git: {e}"))?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }
}
