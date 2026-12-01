//! `dots search <source> [<query>]`: the bundles and packages a source offers.
//!
//! Reads the source's `dots.toml`, `bundles/` and `packages/*/package.toml` at its resolved
//! commit from the local mirror (fetched on demand; `--offline` reads the cache). Nothing from
//! the source runs (design D10).

use dots_core::blocks::plural;
use dots_core::{Block, Cell, ExitCode, Lead, Report, Row, Section, Style, Table, Tone};
use dots_source::{SyncState, short};
use serde_json::{Value, json};

use crate::app::Context;
use crate::share::{open_store, parse_source};

struct Hit {
    kind: &'static str,
    name: String,
    description: Option<String>,
    matched: Option<&'static str>,
}

/// Case-insensitive; every word of the query must appear in the name or the description.
/// `Some(None)` is a match with no query; `Some(Some(where))` says where it matched.
fn matches(query: &[String], name: &str, desc: Option<&str>) -> Option<Option<&'static str>> {
    if query.is_empty() {
        return Some(None);
    }
    let name = name.to_lowercase();
    let desc = desc.unwrap_or("").to_lowercase();
    if !query
        .iter()
        .all(|w| name.contains(w.as_str()) || desc.contains(w.as_str()))
    {
        return None;
    }
    let in_name = query.iter().any(|w| name.contains(w.as_str()));
    Some(Some(if in_name { "name" } else { "description" }))
}

pub fn run(ctx: &Context, source: &str, query: Option<&str>) -> Report {
    let fail = |errors| Report::failure("search", ExitCode::Error, errors);
    let named = match parse_source(ctx, source) {
        Ok(n) => n,
        Err(d) => return fail(vec![d]),
    };
    let store = match open_store(ctx) {
        Ok(s) => s,
        Err(d) => return fail(vec![d]),
    };
    let resolved = match store.resolve(&named.source, None) {
        Ok(r) => r,
        Err(d) => return fail(vec![d]),
    };
    let read = match store.read_repo(&resolved) {
        Ok(r) => r,
        Err(errors) => return fail(errors),
    };

    let words: Vec<String> = query
        .unwrap_or("")
        .split_whitespace()
        .map(str::to_lowercase)
        .collect();
    let mut hits: Vec<Hit> = Vec::new();
    for b in read.repo.bundles.values() {
        if let Some(matched) = matches(&words, &b.name, b.description.as_deref()) {
            hits.push(Hit {
                kind: "bundle",
                name: b.name.clone(),
                description: b.description.clone(),
                matched,
            });
        }
    }
    for p in read.repo.packages.values() {
        if let Some(matched) = matches(&words, &p.name, p.description.as_deref()) {
            hits.push(Hit {
                kind: "package",
                name: p.name.clone(),
                description: p.description.clone(),
                matched,
            });
        }
    }
    // Bundles before packages; name matches before description matches; then by name.
    hits.sort_by(|a, b| {
        (a.kind != "bundle", a.matched != Some("name"), &a.name).cmp(&(
            b.kind != "bundle",
            b.matched != Some("name"),
            &b.name,
        ))
    });

    // What `dots add` takes: the alias when one was used, else the source as typed.
    let prefix = named.alias.clone().unwrap_or_else(|| source.to_string());
    let results: Vec<Value> = hits
        .iter()
        .map(|h| {
            json!({
                "kind": h.kind,
                "name": h.name,
                "description": h.description,
                "address": format!("{prefix}:{}", h.name),
                "matched": h.matched,
            })
        })
        .collect();
    let bundles = hits.iter().filter(|h| h.kind == "bundle").count();
    let packages = hits.len() - bundles;
    let sync = match resolved.sync {
        SyncState::Cloned => "cloned",
        SyncState::Fetched => "fetched",
        SyncState::Offline => "offline",
        SyncState::Stale => "stale",
        SyncState::Present => "present",
    };
    let data = json!({
        "source": {
            "input": source,
            "url": named.source.canonical(),
            "kind": named.source.kind_name(),
            "ref": named.source.git_ref,
            "alias": named.alias,
        },
        "commit": resolved.commit,
        "sync": sync,
        "query": query,
        "results": results,
        "counts": { "bundles": bundles, "packages": packages },
    });

    let mut report = Report::ok("search", data);
    report.warnings = read.warnings.clone();
    let at = format!("{} @ {}", named.source, short(&resolved.commit));
    if hits.is_empty() {
        let what = query.map_or_else(
            || format!("{at} has no bundles or packages"),
            |q| format!("nothing in {at} matches \"{q}\""),
        );
        return report.with_headline(Tone::Muted, what);
    }
    let found = format!(
        "{} and {}",
        plural(bundles, "bundle", "bundles"),
        plural(packages, "package", "packages")
    );
    report = report.with_headline(
        Tone::Info,
        match query {
            Some(q) => format!("{found} in {at} match \"{q}\""),
            None => format!("{found} in {at}"),
        },
    );
    for (kind, title) in [("bundle", "Bundles"), ("package", "Packages")] {
        let mut table = Table::new().styled_column("description", 3, Style::Muted);
        let mut n = 0;
        for h in hits.iter().filter(|h| h.kind == kind) {
            n += 1;
            table.push(
                Row::new(Lead::None, h.name.clone())
                    .cell(Cell::muted(h.description.clone().unwrap_or_default())),
            );
        }
        if n > 0 {
            report.push(Block::Section(
                Section::new(title).block(Block::Table(table)),
            ));
        }
    }
    let first = &hits[0];
    report.push(Block::Hint(format!(
        "dots add {} {prefix}:{}",
        if first.kind == "bundle" {
            "bundle"
        } else {
            "pkg"
        },
        first.name
    )));
    report
}
