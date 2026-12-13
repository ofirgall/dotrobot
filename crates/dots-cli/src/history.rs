//! `dots log [<pkg>] [--since <duration>] [--host <name>]`: the repo's git history (commits
//! of the package's directory and lock rows, plus every commit carrying dots trailers) merged
//! with the machine journal into one timeline, newest first.

use std::path::Path;
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use dots_core::{
    Block, Cell, Diagnostic, ExitCode, Lead, Report, Row, Section, Style, Table, Tone,
};
use dots_engine::{parse_rfc3339, read_journal, rfc3339};
use serde_json::{Value, json};

use crate::app::Context;

/// One row of the timeline, from either source.
#[derive(Debug, Clone)]
pub struct Entry {
    pub epoch: i64,
    pub journal: bool,
    pub op: String,
    pub pkg: Option<String>,
    pub provider: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub root: Option<String>,
    pub rev: Option<String>,
    pub dirty: bool,
    pub machine: String,
    pub run: Option<String>,
    pub cmd: Option<String>,
    pub exit: Option<i64>,
    pub commit: Option<String>,
    pub subject: Option<String>,
    pub author: Option<String>,
    pub t_op: Option<String>,
    pub t_packages: Vec<String>,
    pub t_origin: Option<String>,
}

impl Entry {
    fn blank(epoch: i64, journal: bool, op: String, machine: String) -> Entry {
        Entry {
            epoch,
            journal,
            op,
            pkg: None,
            provider: None,
            from: None,
            to: None,
            root: None,
            rev: None,
            dirty: false,
            machine,
            run: None,
            cmd: None,
            exit: None,
            commit: None,
            subject: None,
            author: None,
            t_op: None,
            t_packages: Vec::new(),
            t_origin: None,
        }
    }

    fn to_json(&self) -> Value {
        let mut v = json!({
            "kind": if self.journal { "journal" } else { "commit" },
            "ts": rfc3339(UNIX_EPOCH + Duration::from_secs(self.epoch.max(0) as u64)),
            "op": self.op,
            "pkg": self.pkg,
            "provider": self.provider,
            "from": self.from,
            "to": self.to,
            "root": self.root,
            "rev": self.rev,
            "machine": self.machine,
            "run": self.run,
            "exit": self.exit,
            "commit": self.commit,
            "subject": self.subject,
            "author": self.author,
        });
        if !self.journal {
            v["trailers"] = json!({
                "op": self.t_op,
                "packages": self.t_packages,
                "origin": self.t_origin,
            });
        }
        v
    }
}

/// `90m`, `12h`, `30d`, `2w` in seconds.
pub fn parse_duration(s: &str) -> Option<i64> {
    let s = s.trim();
    let unit = s.chars().last()?;
    let n: i64 = s[..s.len() - unit.len_utf8()].parse().ok()?;
    let secs = match unit {
        's' => 1,
        'm' => 60,
        'h' => 3600,
        'd' => 86_400,
        'w' => 604_800,
        _ => return None,
    };
    (n >= 0).then(|| n.checked_mul(secs)).flatten()
}

fn now_epoch() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Journal lines of one package (or all), as timeline entries.
pub fn journal_entries(journal: &Path, pkg: Option<&str>) -> Vec<Entry> {
    let text = |v: &Value, k: &str| v[k].as_str().map(str::to_string);
    read_journal(journal)
        .iter()
        .filter(|v| pkg.is_none_or(|p| v["pkg"] == p))
        .filter_map(|v| {
            let epoch = parse_rfc3339(v["ts"].as_str()?)?;
            let mut e = Entry::blank(
                epoch,
                true,
                text(v, "op")?,
                text(v, "host").unwrap_or_default(),
            );
            e.pkg = text(v, "pkg").filter(|s| !s.is_empty());
            e.provider = text(v, "provider");
            e.from = text(v, "from");
            e.to = text(v, "to");
            e.root = text(v, "root");
            e.rev = text(v, "repo_rev");
            e.dirty = v["repo_dirty"].as_bool().unwrap_or(false);
            e.run = text(v, "run");
            e.cmd = text(v, "cmd");
            e.exit = v["exit"].as_i64();
            Some(e)
        })
        .collect()
}

fn git(root: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn regex_escape(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        if "\\.^$*+?()[]{}|".contains(c) {
            o.push('\\');
        }
        o.push(c);
    }
    o
}

const FORMAT: &str = "--format=%x1e%H%x1f%ct%x1f%an%x1f%s%x1f%(trailers:key=Dots-Op,valueonly,unfold)%x1f%(trailers:key=Dots-Package,valueonly,unfold,separator=%x2C)%x1f%(trailers:key=Dots-Origin,valueonly,unfold)";

fn parse_commits(text: &str, out: &mut Vec<Entry>) {
    for rec in text.split('\u{1e}').filter(|r| !r.trim().is_empty()) {
        let f: Vec<&str> = rec.split('\u{1f}').collect();
        if f.len() < 7 {
            continue;
        }
        let sha = f[0].trim().to_string();
        if out
            .iter()
            .any(|e| e.commit.as_deref() == Some(sha.as_str()))
        {
            continue;
        }
        let Ok(epoch) = f[1].trim().parse::<i64>() else {
            continue;
        };
        let t_op = Some(f[4].trim().to_string()).filter(|s| !s.is_empty());
        let mut e = Entry::blank(epoch, false, "commit".into(), "repo".into());
        e.rev = Some(sha.chars().take(8).collect());
        e.commit = Some(sha);
        e.author = Some(f[2].to_string());
        e.subject = Some(f[3].to_string());
        e.t_packages = f[5]
            .trim()
            .split(',')
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        e.t_origin = Some(f[6].trim().to_string()).filter(|s| !s.is_empty());
        e.pkg = e.t_packages.first().cloned();
        e.t_op = t_op;
        out.push(e);
    }
}

/// Commits that touch the package's directory or lock rows, or carry its `Dots-Package`
/// trailer; without a package, every commit touching repo content or carrying `Dots-Op`.
pub fn commit_entries(root: &Path, pkg: Option<&str>) -> Vec<Entry> {
    let mut out = Vec::new();
    let mut queries: Vec<Vec<String>> = Vec::new();
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    match pkg {
        Some(p) => {
            // The package's real directory, wherever its categories put it.
            let dir = dots_model::index_tree(root)
                .0
                .remove(p)
                .unwrap_or_else(|| format!("packages/{p}"));
            queries.push([s(&["--"]), vec![dir]].concat());
            queries.push(vec![
                "--extended-regexp".into(),
                format!("--grep=^Dots-Package: {}$", regex_escape(p)),
            ]);
            queries.push(vec![
                format!("-G\"?{}\"?", regex_escape(p)),
                "--".into(),
                "dots.lock".into(),
            ]);
        }
        None => {
            queries.push(s(&["--", "packages", "bundles", "dots.toml", "dots.lock"]));
            queries.push(s(&["--grep=^Dots-Op: "]));
        }
    }
    for q in queries {
        let mut args = vec!["log".to_string(), FORMAT.to_string()];
        args.extend(q);
        let a: Vec<&str> = args.iter().map(String::as_str).collect();
        if let Some(text) = git(root, &a) {
            parse_commits(&text, &mut out);
        }
    }
    if let Some(p) = pkg {
        for e in &mut out {
            // A path or lock match names the package even without a trailer.
            e.pkg.get_or_insert_with(|| p.to_string());
        }
    }
    out
}

/// `https://host/owner/repo/commit/` (a sha follows) from the `origin` remote, for GitHub and
/// GitLab style remotes.
fn commit_base(root: &Path) -> Option<String> {
    let url = git(root, &["remote", "get-url", "origin"])?;
    let url = url.trim().trim_end_matches(".git");
    let (host, path) = match url.strip_prefix("git@") {
        Some(r) => r.split_once(':')?,
        None => url
            .strip_prefix("https://")
            .or_else(|| url.strip_prefix("ssh://git@"))?
            .split_once('/')?,
    };
    Some(format!("https://{host}/{path}/commit/"))
}

/// The merged timeline, newest first.
pub fn timeline(
    ctx: &Context,
    root: Option<&Path>,
    pkg: Option<&str>,
    since: Option<i64>,
    host: Option<&str>,
) -> Vec<Entry> {
    let mut all = journal_entries(&ctx.dirs.journal(), pkg);
    if let Some(r) = root {
        all.extend(commit_entries(r, pkg));
    }
    let cutoff = since.map(|s| now_epoch() - s);
    all.retain(|e| cutoff.is_none_or(|c| e.epoch >= c));
    // The host filter narrows the journal; commits belong to the repo, not to a machine.
    all.retain(|e| !e.journal || host.is_none_or(|h| e.machine == h));
    all.sort_by_key(|e| std::cmp::Reverse(e.epoch));
    all
}

/// One summary per journal run among `entries` (already filtered), newest first.
pub fn run_summaries(entries: &[Entry]) -> Vec<Value> {
    let mut runs: Vec<(String, Vec<&Entry>)> = Vec::new();
    for e in entries.iter().filter(|e| e.journal) {
        let Some(id) = &e.run else { continue };
        match runs.iter_mut().find(|(r, _)| r == id) {
            Some((_, v)) => v.push(e),
            None => runs.push((id.clone(), vec![e])),
        }
    }
    let mut out: Vec<(i64, Value)> = runs
        .into_iter()
        .map(|(id, v)| {
            let first = v.iter().min_by_key(|e| e.epoch).copied().unwrap_or(v[0]);
            let epoch = first.epoch;
            let cmd = v.iter().find_map(|e| e.cmd.clone());
            let rev = v.iter().find_map(|e| e.rev.clone());
            let failures = v.iter().filter(|e| e.exit.is_some_and(|x| x != 0)).count();
            (
                epoch,
                json!({
                    "run": id,
                    "ts": rfc3339(UNIX_EPOCH + Duration::from_secs(epoch.max(0) as u64)),
                    "command": cmd,
                    "changes": v.len(),
                    "failures": failures,
                    "machine": first.machine,
                    "rev": rev,
                }),
            )
        })
        .collect();
    out.sort_by_key(|(t, _)| std::cmp::Reverse(*t));
    out.into_iter().map(|(_, v)| v).collect()
}

pub fn run(ctx: &Context, pkg: Option<&str>, since: Option<&str>, host: Option<&str>) -> Report {
    let since_secs = match since {
        None => None,
        Some(s) => match parse_duration(s) {
            Some(n) => Some(n),
            None => {
                return Report::failure(
                    "log",
                    ExitCode::Usage,
                    vec![Diagnostic::from_code("bad-duration", &[("value", s)])],
                );
            }
        },
    };
    // The journal needs no repo; commits do. A missing repo only costs the commit rows.
    let machine = crate::context::load_machine(ctx, None).ok();
    let root = machine
        .as_ref()
        .map(|m| m.root.clone())
        .filter(|r| r.join(".git").exists());
    let this = machine
        .as_ref()
        .map(|m| m.facts.hostname.clone())
        .unwrap_or_default();
    let entries = timeline(ctx, root.as_deref(), pkg, since_secs, host);

    let mut report = Report::ok(
        "log",
        json!({
            "package": pkg,
            "since": since,
            "host": host,
            "entries": entries.iter().map(Entry::to_json).collect::<Vec<_>>(),
            "runs": run_summaries(&entries),
        }),
    );
    let title = pkg.map_or("History".to_string(), |p| format!("History · {p}"));
    if entries.is_empty() {
        return report.with_headline(Tone::Muted, format!("{title}: nothing recorded yet."));
    }
    report = report.with_headline(Tone::Info, title);
    let mut t = Table::new()
        .styled_column("when", 6, Style::Muted)
        .column("op", 6)
        .column("change", 5)
        .styled_column("provider", 3, Style::Muted)
        .styled_column("root", 4, Style::Muted)
        .styled_column("machine", 2, Style::Muted);
    // One lookup for the whole table, not one per commit row.
    let base = root
        .as_deref()
        .filter(|_| entries.iter().any(|e| e.commit.is_some()))
        .and_then(commit_base);
    for e in &entries {
        let when = rfc3339(UNIX_EPOCH + Duration::from_secs(e.epoch.max(0) as u64))
            .replace('T', " ")
            .trim_end_matches('Z')
            .chars()
            .take(16)
            .collect::<String>();
        let name = e.pkg.clone().unwrap_or_else(|| "-".into());
        let change = if e.journal {
            match (&e.from, &e.to) {
                (Some(f), Some(to)) => format!("{f} \u{2192} {to}"),
                (None, Some(to)) => to.clone(),
                _ => String::new(),
            }
        } else {
            format!("\"{}\"", e.subject.clone().unwrap_or_default())
        };
        let at = if e.journal {
            let r = e.rev.clone().unwrap_or_default();
            let dirty = if e.dirty { "+" } else { "" };
            format!("{}@{r}{dirty}", e.root.clone().unwrap_or_default())
        } else {
            let sha = e.rev.clone().unwrap_or_default();
            e.author
                .as_ref()
                .map_or(sha.clone(), |a| format!("{sha} {a}"))
        };
        let mut at_cell = Cell::muted(at);
        if let (Some(sha), Some(base)) = (&e.commit, &base) {
            at_cell = at_cell.link(format!("{base}{sha}"));
        }
        let machine = if !e.journal {
            "repo".to_string()
        } else if e.machine == this {
            "this machine".to_string()
        } else {
            e.machine.clone()
        };
        let op = if e.journal && e.exit.is_some_and(|x| x != 0) {
            format!("{} (failed)", e.op)
        } else {
            e.op.clone()
        };
        t.push(
            Row::named(Lead::None, Cell::accent(name))
                .cell(Cell::muted(when))
                .cell(op)
                .cell(change)
                .cell(Cell::muted(
                    e.provider.clone().unwrap_or_else(|| "-".into()),
                ))
                .cell(at_cell)
                .cell(Cell::muted(machine)),
        );
    }
    report.push(Block::Section(Section::new("TIMELINE").block(t)));
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations() {
        assert_eq!(parse_duration("30d"), Some(2_592_000));
        assert_eq!(parse_duration("12h"), Some(43_200));
        assert_eq!(parse_duration("2w"), Some(1_209_600));
        assert_eq!(parse_duration("90m"), Some(5400));
        assert_eq!(parse_duration("x"), None);
        assert_eq!(parse_duration("5"), None);
        assert_eq!(parse_duration(""), None);
    }
}
