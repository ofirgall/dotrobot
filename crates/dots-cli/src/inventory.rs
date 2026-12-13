//! The repo seen from one machine: which bundles and packages apply here and why not, what a
//! package depends on and what needs it, and the bundle inventory of `status --all`
//! (spec `status-inventory`). Reads the repo and the condition verdicts of [`crate::cond_words`];
//! package states are handed in by the caller, so nothing here runs a provider.

use std::collections::{BTreeMap, BTreeSet};

use dots_core::State;
use dots_model::{Bundle, Requirement};
use serde_json::{Value, json};

use crate::cond_words::verdict;
use crate::context::RepoCtx;

/// The bundles this machine uses: its own list plus everything they `include`.
pub fn active_bundles(rc: &RepoCtx) -> BTreeSet<String> {
    let mut seen = BTreeSet::new();
    let mut stack: Vec<&str> = rc.m.machine.bundles.iter().map(String::as_str).collect();
    while let Some(b) = stack.pop() {
        if !seen.insert(b.to_string()) {
            continue;
        }
        if let Some(bundle) = rc.repo.bundles.get(b) {
            stack.extend(bundle.include.iter().map(String::as_str));
        }
    }
    seen
}

fn applies(v: &Value) -> bool {
    v["applies"].as_bool().unwrap_or(true)
}

fn text(v: &Value) -> String {
    v["text"].as_str().unwrap_or_default().to_string()
}

/// The first reason a package listed by `bundle` does not apply: the member's `when`, then the
/// package's own. `None` when both hold.
fn member_reason(rc: &RepoCtx, bundle: &Bundle, name: &str) -> Option<String> {
    let member = bundle.packages.iter().find(|m| m.name() == name)?;
    let own = rc.repo.packages.get(name).and_then(|p| p.when.as_deref());
    [member.when(), own]
        .into_iter()
        .flatten()
        .map(|w| verdict(rc, w))
        .find(|v| !applies(v))
        .map(|v| text(&v))
}

/// The bundles and packages the repo defines that do not apply on this machine, each
/// `{ "kind", "name", "reason" }`.
///
/// A bundle is skipped when this machine neither lists it nor reaches it through `include`.
/// A package is skipped when its own `when` is false, or when every active bundle that lists it
/// has a false `when` for it and nothing requires it.
pub fn skipped(rc: &RepoCtx) -> Vec<Value> {
    let active = active_bundles(rc);
    let mut out = Vec::new();
    for name in rc.repo.bundles.keys() {
        if !active.contains(name) {
            out.push(json!({
                "kind": "bundle",
                "name": name,
                "reason": "not used on this machine (its bundles list does not reach it)",
            }));
        }
    }
    let required: BTreeSet<&str> = rc
        .repo
        .packages
        .values()
        .flat_map(|p| p.requires.iter().map(Requirement::name))
        .collect();
    for (name, pkg) in &rc.repo.packages {
        let own = pkg.when.as_deref().map(|w| verdict(rc, w));
        if let Some(v) = own.filter(|v| !applies(v)) {
            out.push(json!({ "kind": "package", "name": name, "reason": text(&v) }));
            continue;
        }
        if required.contains(name.as_str()) {
            continue;
        }
        let listed: Vec<Option<String>> = rc
            .repo
            .bundles
            .values()
            .filter(|b| active.contains(&b.name) && b.packages.iter().any(|m| m.name() == name))
            .map(|b| member_reason(rc, b, name))
            .collect();
        if let Some(Some(reason)) = listed.first()
            && listed.iter().all(Option::is_some)
        {
            out.push(json!({ "kind": "package", "name": name, "reason": reason }));
        }
    }
    out
}

/// `depends_on`: the package's own requirements with their constraint and current state.
pub fn depends_on(rc: &RepoCtx, name: &str, state_of: &dyn Fn(&str) -> State) -> Vec<Value> {
    let Some(pkg) = rc.repo.packages.get(name) else {
        return vec![];
    };
    pkg.requires
        .iter()
        .map(|r| {
            let (constraint, when) = match r {
                Requirement::Name(_) => (None, None),
                Requirement::Detailed { version, when, .. } => (version.clone(), when.clone()),
            };
            let mut v = json!({
                "name": r.name(),
                "constraint": constraint,
                "state": state_of(r.name()).word(),
            });
            if let Some(w) = when {
                v["condition"] = verdict(rc, &w);
            }
            v
        })
        .collect()
}

/// `needed_by`: the packages that require this one (with their constraint) and the bundles that
/// list it.
pub fn needed_by(rc: &RepoCtx, name: &str) -> Value {
    let packages: Vec<Value> = rc
        .repo
        .packages
        .values()
        .flat_map(|p| {
            p.requires
                .iter()
                .filter(|r| r.name() == name)
                .map(|r| {
                    let constraint = match r {
                        Requirement::Detailed { version, .. } => version.clone(),
                        Requirement::Name(_) => None,
                    };
                    json!({ "name": p.name, "constraint": constraint })
                })
                .collect::<Vec<_>>()
        })
        .collect();
    let bundles: Vec<Value> = rc
        .repo
        .bundles
        .values()
        .filter(|b| b.packages.iter().any(|m| m.name() == name))
        .map(|b| json!({ "name": b.name }))
        .collect();
    json!({ "packages": packages, "bundles": bundles })
}

/// `conditions`: the verdicts of the package's own `when` and of the `when` of every bundle
/// member that lists it, each with where it comes from.
pub fn conditions(rc: &RepoCtx, name: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let mut push = |from: String, when: &str| {
        let mut v = verdict(rc, when);
        v["from"] = json!(from);
        out.push(v);
    };
    if let Some(w) = rc.repo.packages.get(name).and_then(|p| p.when.as_deref()) {
        push("package".into(), w);
    }
    for b in rc.repo.bundles.values() {
        for m in b.packages.iter().filter(|m| m.name() == name) {
            if let Some(w) = m.when() {
                push(format!("bundle {}", b.name), w);
            }
        }
    }
    out
}

/// `bundles` of `status --all --json`.
pub fn bundles(rc: &RepoCtx, state_of: &dyn Fn(&str) -> State) -> Vec<Value> {
    let active = active_bundles(rc);
    let mut included_by: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for b in rc.repo.bundles.values() {
        for inc in &b.include {
            included_by.entry(inc).or_default().push(&b.name);
        }
    }
    rc.repo
        .bundles
        .values()
        .map(|b| {
            let mut by: Vec<&str> = included_by
                .get(b.name.as_str())
                .cloned()
                .unwrap_or_default();
            if rc.m.machine.bundles.contains(&b.name) {
                by.insert(0, "machine");
            }
            let reason = (!active.contains(&b.name))
                .then_some("not used on this machine (its bundles list does not reach it)");
            let packages: Vec<Value> = b
                .packages
                .iter()
                .map(|m| {
                    let reason = member_reason(rc, b, m.name());
                    json!({
                        "name": m.name(),
                        "applies": reason.is_none(),
                        "reason": reason,
                        "state": state_of(m.name()).word(),
                    })
                })
                .collect();
            json!({
                "name": b.name,
                "path": b.path,
                "description": b.description,
                "applies": reason.is_none(),
                "reason": reason,
                "included_by": by,
                "includes": b.include,
                "packages": packages,
            })
        })
        .collect()
}
