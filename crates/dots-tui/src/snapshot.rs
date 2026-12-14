//! The launch snapshot (design D4): the last report of each startup query, kept in
//! `<cache>/tui/` so the next `dots ui` draws real data at once (muted, with its age) while the
//! same queries run again in the background.
//!
//! One file per query, under a directory named for the repo, machine and home it was taken
//! for. Each file repeats those, the dots version and the argv; a file that does not match all
//! of them, or does not parse, is ignored (and removed). The data is the command's JSON report
//! (`data`, `headline`, `warnings`, `errors`, exit code): the same thing `--json` prints, so the
//! view never shows anything the CLI would not.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use dots_core::{Diagnostic, ExitCode, Report};
use serde_json::{Value, json};

/// The format of a snapshot file; older formats are ignored.
const FORMAT: u64 = 1;
/// Files kept per repo, machine and home (the startup queries plus recently viewed rows).
pub const KEEP: usize = 48;

/// What a snapshot must have been taken for to be shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotKey {
    /// `<cache>/tui`.
    pub dir: PathBuf,
    /// The repo root the queries read.
    pub repo: String,
    /// This machine (hostname and machine config).
    pub machine: String,
    /// The home directory (`--home` when given).
    pub home: String,
    /// The dots version that wrote it.
    pub version: String,
}

/// A snapshot store for one key.
#[derive(Debug, Clone)]
pub struct Snapshots {
    key: SnapshotKey,
    dir: PathBuf,
}

/// A query's report as it was last fetched.
#[derive(Debug, Clone)]
pub struct Saved {
    pub argv: Vec<String>,
    pub report: Report,
    pub fetched: SystemTime,
}

impl SnapshotKey {
    /// Names what the key stands for (repo, machine and home), for file names.
    pub fn scope(&self) -> u64 {
        fnv(&[&self.repo, &self.machine, &self.home])
    }
}

impl Snapshots {
    pub fn new(key: SnapshotKey) -> Snapshots {
        let scope = key.scope();
        let dir = key.dir.join(format!("{scope:016x}"));
        Snapshots { key, dir }
    }

    fn file(&self, argv: &[String]) -> PathBuf {
        let words: Vec<&str> = argv.iter().map(String::as_str).collect();
        self.dir.join(format!("{:016x}.json", fnv(&words)))
    }

    /// Every valid snapshot for this key. Files that do not match it are removed, and only the
    /// newest [`KEEP`] are kept.
    pub fn load_all(&self) -> Vec<Saved> {
        let Ok(rd) = std::fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for ent in rd.flatten() {
            let path = ent.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                // A temporary file a crash left behind.
                let _ = std::fs::remove_file(&path);
                continue;
            }
            match self.read(&path) {
                Some(s) => out.push((path, s)),
                None => {
                    let _ = std::fs::remove_file(&path);
                }
            }
        }
        out.sort_by_key(|(_, s)| std::cmp::Reverse(s.fetched));
        for (path, _) in out.iter().skip(KEEP) {
            let _ = std::fs::remove_file(path);
        }
        out.into_iter().take(KEEP).map(|(_, s)| s).collect()
    }

    fn read(&self, path: &Path) -> Option<Saved> {
        let text = std::fs::read_to_string(path).ok()?;
        let v: Value = serde_json::from_str(&text).ok()?;
        let k = &self.key;
        let same = |field: &str, want: &str| v.get(field).and_then(Value::as_str) == Some(want);
        if v.get("format").and_then(Value::as_u64) != Some(FORMAT)
            || !same("version", &k.version)
            || !same("repo", &k.repo)
            || !same("machine", &k.machine)
            || !same("home", &k.home)
        {
            return None;
        }
        let argv: Vec<String> = serde_json::from_value(v.get("argv")?.clone()).ok()?;
        if self.file(&argv) != path {
            return None;
        }
        let fetched = SystemTime::UNIX_EPOCH
            + Duration::from_millis(v.get("fetched_ms").and_then(Value::as_u64)?);
        let diags = |field: &str| -> Option<Vec<Diagnostic>> {
            serde_json::from_value(v.get(field)?.clone()).ok()
        };
        let report = Report {
            command: v.get("command")?.as_str()?.to_string(),
            data: v.get("data")?.clone(),
            headline: v
                .get("headline")
                .and_then(Value::as_str)
                .map(str::to_string),
            blocks: Vec::new(),
            warnings: diags("warnings")?,
            errors: diags("errors")?,
            exit: exit_from(v.get("exit").and_then(Value::as_i64)?)?,
        };
        Some(Saved {
            argv,
            report,
            fetched,
        })
    }

    /// Keep `report` as `argv`'s last result. Written to a temporary file and renamed, so a
    /// reader never sees half a file. Failures are ignored: the snapshot is only a head start.
    pub fn save(&self, argv: &[String], report: &Report, fetched: SystemTime) {
        if !worth_keeping(report) {
            return;
        }
        let k = &self.key;
        let ms = fetched
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        let v = json!({
            "format": FORMAT,
            "version": k.version,
            "repo": k.repo,
            "machine": k.machine,
            "home": k.home,
            "argv": argv,
            "fetched_ms": ms,
            "command": report.command,
            "exit": report.exit.code(),
            "headline": report.headline,
            "warnings": report.warnings,
            "errors": report.errors,
            "data": report.data,
        });
        let Ok(bytes) = serde_json::to_vec(&v) else {
            return;
        };
        if std::fs::create_dir_all(&self.dir).is_err() {
            return;
        }
        let path = self.file(argv);
        let tmp = path.with_extension(format!("tmp{}", std::process::id()));
        if std::fs::write(&tmp, bytes).is_err() || std::fs::rename(&tmp, &path).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }

    /// Where this key's files live (tests).
    pub fn dir(&self) -> &Path {
        &self.dir
    }
}

/// A report worth showing next time: one with data (a command that failed outright is asked
/// again rather than shown from an old failure).
pub fn worth_keeping(r: &Report) -> bool {
    let empty = match &r.data {
        Value::Null => true,
        Value::Object(m) => m.is_empty(),
        _ => false,
    };
    !empty && !r.errors.iter().any(|d| d.code == "not-implemented")
}

fn exit_from(code: i64) -> Option<ExitCode> {
    [
        ExitCode::Success,
        ExitCode::Error,
        ExitCode::Drift,
        ExitCode::PlanNonEmpty,
        ExitCode::Usage,
        ExitCode::LockBusy,
        ExitCode::Interrupted,
    ]
    .into_iter()
    .find(|e| i64::from(e.code()) == code)
}

/// FNV-1a over the words (with a separator), for stable file names.
fn fnv(words: &[&str]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for w in words {
        for b in w.bytes().chain([0u8]) {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(dir: &Path, repo: &str) -> SnapshotKey {
        SnapshotKey {
            dir: dir.to_path_buf(),
            repo: repo.into(),
            machine: "m".into(),
            home: "/h".into(),
            version: "1.0.0".into(),
        }
    }

    fn argv(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_report_round_trips() {
        let tmp = std::env::temp_dir().join(format!("dots-snap-{}", std::process::id()));
        let s = Snapshots::new(key(&tmp, "/r"));
        let mut r = Report::ok("status", json!({"attention": 3}));
        r.headline = Some("3 things".into());
        r.exit = ExitCode::Drift;
        r.warnings
            .push(Diagnostic::from_code("usage-error", &[("detail", "x")]));
        let t = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000);
        s.save(&argv(&["status", "--all"]), &r, t);
        let all = s.load_all();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].argv, argv(&["status", "--all"]));
        assert_eq!(all[0].report.data, r.data);
        assert_eq!(all[0].report.headline, r.headline);
        assert_eq!(all[0].report.exit, ExitCode::Drift);
        assert_eq!(all[0].report.warnings, r.warnings);
        assert_eq!(all[0].fetched, t);
        // Another version writes it off.
        let mut k = key(&tmp, "/r");
        k.version = "1.0.1".into();
        assert!(Snapshots::new(k).load_all().is_empty());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn failures_are_not_kept() {
        assert!(!worth_keeping(&Report::not_implemented("sources")));
        assert!(!worth_keeping(&Report::ok("x", Value::Null)));
        assert!(worth_keeping(&Report::ok("x", json!({"a": 1}))));
    }
}
