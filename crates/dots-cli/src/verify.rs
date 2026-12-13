//! `dots verify [<item>]`: recompute every hash dots keeps (sources, deployed files, downloads)
//! and list each mismatch with the expected hash, the actual one and where the expectation came
//! from. Exit 2 when anything mismatches (specs/integrity, "Verify command").

use std::path::Path;

use dots_core::{Block, Diagnostic, ExitCode, Report, Tone};
use dots_files::{Ledger, Mode, Policy, StatCache, deployed_hash, record_policy};
use dots_lock::Lock;
use dots_model::{ProviderConfig, Repo};
use dots_providers::script::fetch_cache_path;
use dots_providers::verify::{hex_sha256, normalize_hash};
use serde_json::{Value, json};

use crate::app::Context;
use crate::integrity::{self, SourceStatus};

struct Check {
    kind: &'static str,
    item: String,
    subject: String,
    /// `ok`, `mismatch`, `changed` (a `warn` file edited by its app), `missing`, `unverified`.
    status: &'static str,
    expected: Option<String>,
    actual: Option<String>,
    source: String,
    detail: Option<String>,
}

impl Check {
    fn from_finding(f: integrity::Finding) -> Check {
        Check {
            kind: f.kind,
            item: f.item,
            subject: f.subject,
            status: f.status,
            expected: f.expected,
            actual: f.actual,
            source: f.source,
            detail: f.detail,
        }
    }

    fn to_json(&self) -> Value {
        json!({
            "kind": self.kind,
            "item": self.item,
            "subject": self.subject,
            "status": self.status,
            "expected": self.expected,
            "actual": self.actual,
            "source": self.source,
            "detail": self.detail,
        })
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    (if n == 1 { one } else { many }).to_string()
}

fn tilde(p: &Path, home: &Path) -> String {
    match p.strip_prefix(home) {
        Ok(r) => format!("~/{}", dots_core::paths::slashed(r)),
        Err(_) => p.display().to_string(),
    }
}

pub fn run(ctx: &Context, item: Option<&str>) -> Report {
    let fail = |errors| Report::failure("verify", ExitCode::Error, errors);
    let m = match crate::context::load_machine(ctx, None) {
        Ok(m) => m,
        Err(errors) => return fail(errors),
    };
    let lock = match Lock::load(&crate::lock_cmd::path(&m.root)) {
        Ok(l) => l,
        Err(d) => return fail(vec![d]),
    };
    let mut warnings = m.warnings.clone();
    let repo = match Repo::load(&m.root) {
        Ok(l) => Some(l.value),
        Err(e) => {
            warnings.extend(e.errors.into_iter().take(1));
            None
        }
    };
    let dirs = &ctx.dirs;
    let want_path = item.map(|i| match i.strip_prefix("~/") {
        Some(rest) => dirs.home.join(rest),
        None => Path::new(i).to_path_buf(),
    });

    let mut checks: Vec<Check> = Vec::new();

    // Sources: the tree hash of each locked package.
    if let Some(repo) = &repo {
        for c in integrity::check_sources(&m.root, repo, &lock, item) {
            let row = lock.content_for(&c.item);
            let (status, expected, actual, detail) = match c.status {
                SourceStatus::Ok => ("ok", row.and_then(|r| r.tree.clone()), None, None),
                SourceStatus::Unverified(why) => (
                    "unverified",
                    row.and_then(|r| r.tree.clone()),
                    None,
                    Some(why),
                ),
            };
            let actual = if status == "ok" {
                expected.clone()
            } else {
                actual
            };
            checks.push(Check {
                kind: "source",
                item: c.package.clone(),
                subject: repo
                    .packages
                    .get(&c.package)
                    .map_or_else(|| format!("packages/{}", c.package), |p| p.rel.clone()),
                status,
                expected,
                actual,
                source: "dots.lock [[content]] (tree hash at the locked rev)".into(),
                detail,
            });
        }
    }

    // The repo as `apply` sees it: followed packages and overrides included, which is where a
    // follower's pin on an upstream's file lives.
    let resolved = crate::context::load_repo(ctx, None).ok().map(|rc| rc.repo);
    // Followed upstreams: the unpacked copy of each locked item, against the lock's tree id.
    for f in integrity::check_upstreams(dirs, &lock, item) {
        checks.push(Check::from_finding(f));
    }
    // Author pins: `[integrity]` hashes of a package's files or tree.
    if let Some(repo) = resolved.as_ref().or(repo.as_ref()) {
        for f in integrity::check_pins(repo, item) {
            checks.push(Check::from_finding(f));
        }
    }

    // Deployed files: what dots wrote, against what is on disk now.
    let ledger = Ledger::load(&dirs.state);
    let stats = StatCache::new(&dirs.state);
    for rec in ledger.owned.values() {
        let Some(expected) = rec.sha256.clone() else {
            continue;
        };
        if !matches!(rec.mode, Mode::Copy | Mode::Render | Mode::Inject) {
            continue;
        }
        if let Some(i) = item
            && rec.package != i
            && want_path.as_deref() != Some(rec.dst.as_path())
        {
            continue;
        }
        let actual = deployed_hash(rec, &stats);
        let policy = record_policy(rec);
        let (status, detail) = match &actual {
            None => (
                "missing",
                Some("not on disk (status shows it as missing)".to_string()),
            ),
            Some(a) if *a == expected => ("ok", None),
            Some(_) if policy == Policy::Enforce => ("mismatch", None),
            Some(_) => (
                "changed",
                Some("edited since dots wrote it; integrity is `warn` for this file".to_string()),
            ),
        };
        checks.push(Check {
            kind: "file",
            item: rec.package.clone(),
            subject: tilde(&rec.dst, &dirs.home),
            status,
            expected: Some(expected),
            actual,
            source: format!(
                "the files ledger, recorded when dots applied run {} (policy {})",
                rec.run_id,
                policy.as_str()
            ),
            detail,
        });
    }
    stats.flush();

    // Downloads: the cached copy of each fetched installer.
    for row in &lock.content {
        let Some(pkg) = row.item.strip_prefix("fetch:") else {
            continue;
        };
        if item.is_some_and(|i| i != pkg) {
            continue;
        }
        let pin = repo
            .as_ref()
            .and_then(|r| r.packages.get(pkg))
            .and_then(|p| match p.providers.get("script") {
                Some(ProviderConfig::Script(sc)) => sc.fetch.as_ref(),
                _ => None,
            })
            .and_then(|f| f.sha256.as_deref().and_then(normalize_hash));
        let Some(url) = row.url.clone() else { continue };
        let cached = fetch_cache_path(&dirs.cache, pkg, &url);
        let actual = std::fs::read(&cached).ok().map(|b| hex_sha256(&b));
        let expectations = [
            (pin, "the package's fetch.sha256"),
            (
                row.sha256.as_deref().and_then(normalize_hash),
                "dots.lock (recorded on first use)",
            ),
        ];
        for (expected, source) in expectations {
            let Some(expected) = expected else { continue };
            let (status, detail) = match &actual {
                None => (
                    "unverified",
                    Some("no cached copy of the download on this machine".to_string()),
                ),
                Some(a) if *a == expected => ("ok", None),
                Some(_) => ("mismatch", None),
            };
            checks.push(Check {
                kind: "download",
                item: pkg.to_string(),
                subject: url.clone(),
                status,
                expected: Some(format!("sha256:{expected}")),
                actual: actual.as_ref().map(|a| format!("sha256:{a}")),
                source: source.into(),
                detail,
            });
        }
    }

    // Archive downloads: the file an install keeps (a `.deb`, a `.vsix`); an extracted archive
    // is not kept, so there is nothing to rehash for it.
    for row in &lock.content {
        let Some(pkg) = row.item.strip_prefix("archive:") else {
            continue;
        };
        if item.is_some_and(|i| i != pkg) {
            continue;
        }
        let Some(url) = row.url.clone() else { continue };
        let pin = repo
            .as_ref()
            .and_then(|r| r.packages.get(pkg))
            .and_then(|p| match p.providers.get("archive") {
                Some(ProviderConfig::Archive(a) | ProviderConfig::GithubRelease(a)) => {
                    a.sha256.as_ref()
                }
                _ => None,
            })
            .and_then(|v| v.as_str().and_then(normalize_hash));
        let actual = dots_providers::archive::cached_download_paths(&dirs.cache, pkg, &url)
            .iter()
            .find_map(|p| std::fs::read(p).ok())
            .map(|b| hex_sha256(&b));
        let expectations = [
            (pin, "the package's sha256"),
            (
                row.sha256.as_deref().and_then(normalize_hash),
                "dots.lock (recorded on first use)",
            ),
        ];
        for (expected, source) in expectations {
            let Some(expected) = expected else { continue };
            let (status, detail) = match &actual {
                None => (
                    "unverified",
                    Some(
                        "no cached copy of the download on this machine (only a .deb or .vsix is kept)"
                            .to_string(),
                    ),
                ),
                Some(a) if *a == expected => ("ok", None),
                Some(_) => ("mismatch", None),
            };
            checks.push(Check {
                kind: "download",
                item: pkg.to_string(),
                subject: url.clone(),
                status,
                expected: Some(format!("sha256:{expected}")),
                actual: actual.as_ref().map(|a| format!("sha256:{a}")),
                source: source.into(),
                detail,
            });
        }
    }

    report(checks, item, warnings)
}

fn report(checks: Vec<Check>, item: Option<&str>, warnings: Vec<Diagnostic>) -> Report {
    let count = |s: &str| checks.iter().filter(|c| c.status == s).count();
    let (ok, bad) = (count("ok"), count("mismatch"));
    let (changed, missing, unverified) = (count("changed"), count("missing"), count("unverified"));
    let data = json!({
        "item": item,
        "total": checks.len(),
        "verified": ok,
        "mismatched": bad,
        "changed": changed,
        "missing": missing,
        "unverified": unverified,
        "checks": checks.iter().map(Check::to_json).collect::<Vec<_>>(),
    });
    let mut r = Report::ok("verify", data);
    r.warnings = warnings;

    let mut errors = Vec::new();
    for c in checks.iter().filter(|c| c.status == "mismatch") {
        let (e, a) = (
            c.expected.clone().unwrap_or_default(),
            c.actual.clone().unwrap_or_default(),
        );
        errors.push(integrity::mismatch_diag(&c.item, &e, &a, &c.source));
    }
    if bad > 0 {
        r = r.with_headline(
            Tone::Err,
            format!(
                "{bad} of {} {} failed verification",
                checks.len(),
                plural(checks.len(), "item", "items")
            ),
        );
        for c in checks.iter().filter(|c| c.status == "mismatch") {
            r.push(Block::text(format!(
                "{} {} ({})\n  expected {}  (from {})\n  actual   {}{}",
                c.kind,
                c.item,
                c.subject,
                c.expected.as_deref().unwrap_or("-"),
                c.source,
                c.actual.as_deref().unwrap_or("-"),
                c.detail
                    .as_deref()
                    .map(|d| format!("\n  {d}"))
                    .unwrap_or_default(),
            )));
        }
        r.errors = errors;
        r.exit = ExitCode::Drift;
    } else if ok == 0 {
        r = r.with_headline(
            Tone::Muted,
            match item {
                Some(i) => format!("Nothing recorded to verify for `{i}` yet."),
                None => "Nothing to verify yet; `dots apply` records the hashes.".to_string(),
            },
        );
    } else {
        r = r.with_headline(
            Tone::Ok,
            format!("All {ok} {} verified", plural(ok, "item", "items")),
        );
    }
    if changed > 0 {
        r.push(Block::text(format!(
            "{changed} {} changed since dots wrote {} (integrity `warn`): run `dots status`",
            plural(changed, "file", "files"),
            if changed == 1 { "it" } else { "them" }
        )));
    }
    if missing > 0 {
        r.push(Block::text(format!(
            "{missing} deployed {} missing: run `dots apply`",
            plural(missing, "file is", "files are")
        )));
    }
    if unverified > 0 {
        r.push(Block::text(format!(
            "{unverified} {} could not be checked here (the repo moved on since the lock, or nothing is cached)",
            plural(unverified, "item", "items")
        )));
    }
    r
}
