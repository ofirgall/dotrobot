//! What this machine has reviewed of one upstream: the revision and a hash per piece of code.
//!
//! The next `pull` compares against it, so it shows only what is new or changed since. It is a
//! per-machine file (`Dirs::review_record`): a machine that has never seen the code reviews all
//! of it, whatever the lock says.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::Path;

use serde_json::{Value, json};

pub const RECORD_SCHEMA: u64 = 1;

/// One reviewed piece of code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedItem {
    pub package: Option<String>,
    pub kind: String,
    pub path: String,
    pub lines: usize,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReviewRecord {
    /// The canonical source address (`Source::canonical`).
    pub source: String,
    /// The commit the code was last reviewed at.
    pub rev: String,
    pub items: BTreeMap<String, RecordedItem>,
}

impl ReviewRecord {
    /// Read the record at `path`. A missing file is `Ok(None)`; an unreadable or malformed one
    /// is an error message (the caller treats the code as unreviewed and says why).
    pub fn load(path: &Path) -> Result<Option<ReviewRecord>, String> {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
        };
        let bad = |what: &str| format!("{} is not a review record ({what})", path.display());
        let v: Value = serde_json::from_str(&text).map_err(|e| bad(&e.to_string()))?;
        if v["schema"].as_u64() != Some(RECORD_SCHEMA) {
            return Err(bad("unknown schema"));
        }
        let source = v["source"]
            .as_str()
            .ok_or_else(|| bad("no source"))?
            .to_string();
        let rev = v["rev"].as_str().ok_or_else(|| bad("no rev"))?.to_string();
        let mut items = BTreeMap::new();
        for (key, it) in v["items"].as_object().ok_or_else(|| bad("no items"))? {
            items.insert(
                key.clone(),
                RecordedItem {
                    package: it["package"].as_str().map(String::from),
                    kind: it["kind"].as_str().unwrap_or("").to_string(),
                    path: it["path"].as_str().unwrap_or("").to_string(),
                    lines: it["lines"].as_u64().unwrap_or(0) as usize,
                    sha256: it["sha256"]
                        .as_str()
                        .ok_or_else(|| bad("an item has no sha256"))?
                        .to_string(),
                },
            );
        }
        Ok(Some(ReviewRecord { source, rev, items }))
    }

    pub fn to_json(&self) -> Value {
        let items: serde_json::Map<String, Value> = self
            .items
            .iter()
            .map(|(k, i)| {
                (
                    k.clone(),
                    json!({
                        "package": i.package,
                        "kind": i.kind,
                        "path": i.path,
                        "lines": i.lines,
                        "sha256": i.sha256,
                    }),
                )
            })
            .collect();
        json!({ "schema": RECORD_SCHEMA, "source": self.source, "rev": self.rev, "items": items })
    }

    /// Write the record atomically (a temporary file, then a rename). Creates the directory.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let fail = |e: std::io::Error| format!("cannot write {}: {e}", path.display());
        let dir = path.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(dir).map_err(fail)?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(fail)?;
        let mut text = serde_json::to_string_pretty(&self.to_json()).map_err(|e| e.to_string())?;
        text.push('\n');
        tmp.write_all(text.as_bytes()).map_err(fail)?;
        tmp.persist(path).map_err(|e| fail(e.error))?;
        Ok(())
    }

    /// The record after the user accepted a review: the entries of `packages` are replaced by
    /// `accepted`, those of other packages are kept, and the revision moves to `rev`.
    pub fn accepted(
        previous: Option<&ReviewRecord>,
        source: &str,
        rev: &str,
        packages: &BTreeSet<String>,
        accepted: BTreeMap<String, RecordedItem>,
    ) -> ReviewRecord {
        let mut items: BTreeMap<String, RecordedItem> = previous
            .map(|p| {
                p.items
                    .iter()
                    .filter(|(_, i)| i.package.as_ref().is_none_or(|n| !packages.contains(n)))
                    .map(|(k, i)| (k.clone(), i.clone()))
                    .collect()
            })
            .unwrap_or_default();
        // Shared provider definitions are re-recorded with whoever uses them now.
        items.extend(accepted);
        ReviewRecord {
            source: source.to_string(),
            rev: rev.to_string(),
            items,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(pkg: &str, sha: &str) -> RecordedItem {
        RecordedItem {
            package: Some(pkg.into()),
            kind: "hook".into(),
            path: format!("packages/{pkg}/package.toml"),
            lines: 2,
            sha256: sha.into(),
        }
    }

    #[test]
    fn a_record_round_trips_through_its_file() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("reviews/friend.json");
        assert_eq!(ReviewRecord::load(&p).unwrap(), None);
        let r = ReviewRecord {
            source: "github:o/r".into(),
            rev: "a".repeat(40),
            items: BTreeMap::from([(
                "pkg:fd/hooks.post_install".to_string(),
                item("fd", "sha256:1"),
            )]),
        };
        r.save(&p).unwrap();
        assert_eq!(ReviewRecord::load(&p).unwrap(), Some(r));
    }

    #[test]
    fn a_malformed_record_is_an_error_not_a_pass() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("r.json");
        std::fs::write(&p, "{\"schema\": 9}").unwrap();
        assert!(
            ReviewRecord::load(&p)
                .unwrap_err()
                .contains("not a review record")
        );
        std::fs::write(&p, "nonsense").unwrap();
        assert!(ReviewRecord::load(&p).is_err());
    }

    #[test]
    fn accepting_replaces_the_packages_reviewed_and_keeps_the_others() {
        let prev = ReviewRecord {
            source: "s".into(),
            rev: "old".into(),
            items: BTreeMap::from([
                ("pkg:a/x".to_string(), item("a", "sha256:a")),
                ("pkg:b/x".to_string(), item("b", "sha256:b")),
            ]),
        };
        let now = ReviewRecord::accepted(
            Some(&prev),
            "s",
            "new",
            &BTreeSet::from(["a".to_string()]),
            BTreeMap::from([("pkg:a/y".to_string(), item("a", "sha256:a2"))]),
        );
        assert_eq!(now.rev, "new");
        assert_eq!(
            now.items.keys().cloned().collect::<Vec<_>>(),
            ["pkg:a/y", "pkg:b/x"]
        );
    }
}
