//! `dots eject <address>` and `dots uneject <address>` (add-sharing 2.2, design D13).
//!
//! - **eject** turns a followed package or bundle into a local copy: the upstream's own file
//!   (with the upstream's committed overrides and `--as` renames applied) plus this repo's
//!   `overrides/` of the item folded in, written as `packages/<key>/` (or `bundles/<key>.toml`)
//!   with `[origin]` at the pinned rev. The `[[upstream]]` entry gets the item in `ejected`
//!   (so it stops supplying it), its `[[content]]` row leaves `dots.lock`, and the folded
//!   override file is deleted. Profile and machine overrides, and per-file layers, keep applying.
//! - **uneject** is the way back: the copy is compared with the source at its `[origin]` rev. A
//!   changed, added or removed file besides `package.toml` is a free-text edit and blocks it
//!   (`uneject-not-expressible`, listing the edits). Edits of the definition become one repo
//!   override. Nothing is written until the result is known to resolve to what the item did.
//!
//! Both check, after writing, that the item resolves to exactly what it did before and roll
//! everything back when it does not.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use dots_core::{Block, Cell, Diagnostic, ExitCode, Report, Section, Tone};
use dots_engine::{Journal, JournalEntry, RunLock, new_run_id};
use dots_lock::{ContentRow, Lock, UpstreamRow};
use dots_model::{
    EffectiveInfo, ItemKind, Scope, Upstream, express, merge_override, rewrite_followed, to_toml,
};
use dots_source::{Filter, short};
use serde_json::{Value, json};
use toml_edit::{Array, DocumentMut, Item};

use crate::add::{ManifestEdit, Origin, copy_dir, edit_manifest, write_origin};
use crate::app::Context;
use crate::context::{Candidate, RepoCtx, load_repo, load_repo_with};
use crate::pull::{read_dir_files, read_item, read_local};
use crate::share::open_store;
use crate::sources::{SourceIndex, alias_for, content_id, copies_of, copy_source, source_of};

pub struct Args<'a> {
    pub address: &'a str,
    pub dry_run: bool,
    pub commit: bool,
    /// `--category`: the folder under `packages/` or `bundles/` the item is written to
    /// (default `flat`).
    pub category: Option<&'a str>,
}

fn fail(cmd: &str, errors: Vec<Diagnostic>) -> Report {
    Report::failure(cmd, ExitCode::Error, errors)
}

fn write_err(path: &str, detail: &str) -> Diagnostic {
    Diagnostic::from_code("write-failed", &[("path", path), ("detail", detail)])
}

fn load(ctx: &Context, cmd: &str) -> Result<RepoCtx, Box<Report>> {
    load_repo(ctx, None).map_err(|(e, w)| {
        let mut r = fail(cmd, e);
        r.warnings = w;
        Box::new(r)
    })
}

/// `pkg:<name>` / `package:<name>` / `bundle:<name>`; anything else is left for the caller.
fn parse_item(address: &str) -> (Option<ItemKind>, &str) {
    match address.split_once(':') {
        Some(("pkg" | "package", n)) => (Some(ItemKind::Package), n),
        Some(("bundle", n)) => (Some(ItemKind::Bundle), n),
        _ => (None, address),
    }
}

fn known_hint(names: &[String]) -> String {
    if names.is_empty() {
        String::new()
    } else {
        format!(" (known: {})", names.join(", "))
    }
}

/// The key, the address word (`pkg:<key>`) and what the item is.
struct Item2 {
    kind: ItemKind,
    key: String,
}

impl Item2 {
    fn addr(&self) -> String {
        format!("{}:{}", self.kind.word(), self.key)
    }
    fn json(&self, name: &str) -> Value {
        json!({ "kind": self.kind.noun(), "key": self.key, "name": name, "address": self.addr() })
    }
}

// ------------------------------------------------------------------ shared helpers

/// A set of files to put back when something goes wrong.
struct Snapshot(Vec<(PathBuf, Option<Vec<u8>>)>);

impl Snapshot {
    fn take(paths: impl IntoIterator<Item = PathBuf>) -> Snapshot {
        Snapshot(
            paths
                .into_iter()
                .map(|p| {
                    let c = std::fs::read(&p).ok();
                    (p, c)
                })
                .collect(),
        )
    }

    fn restore(&self) {
        for (p, c) in &self.0 {
            match c {
                Some(b) => {
                    if let Some(d) = p.parent() {
                        let _ = std::fs::create_dir_all(d);
                    }
                    let _ = std::fs::write(p, b);
                }
                None => {
                    let _ = std::fs::remove_file(p);
                }
            }
        }
    }
}

/// What the item resolves to, without what differs by construction: `platform` tables (a
/// followed definition has them merged for the machine already), `schema`, `origin`, `name`.
fn resolved(info: &EffectiveInfo, addr: &str) -> Option<Value> {
    fn scrub(v: &mut Value) {
        match v {
            Value::Object(m) => {
                m.remove("platform");
                m.values_mut().for_each(scrub);
            }
            Value::Array(a) => a.iter_mut().for_each(scrub),
            _ => {}
        }
    }
    let mut v = info.objects.get(addr)?.effective.clone();
    if let Value::Object(m) = &mut v {
        for k in ["schema", "origin", "name"] {
            m.remove(k);
        }
    }
    scrub(&mut v);
    dots_model::strip_layers(&mut v);
    Some(v)
}

/// `None` when equal; else the top-level keys that differ.
fn differs(a: &Option<Value>, b: &Option<Value>) -> Option<String> {
    if a == b {
        return None;
    }
    let (x, y) = (
        a.as_ref()
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default(),
        b.as_ref()
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default(),
    );
    let mut keys: Vec<String> = x
        .keys()
        .chain(y.keys())
        .filter(|k| x.get(*k) != y.get(*k))
        .map(|k| format!("`{k}`"))
        .collect();
    keys.sort();
    keys.dedup();
    Some(if keys.is_empty() {
        "the item is missing".to_string()
    } else {
        format!("differs in {}", keys.join(", "))
    })
}

fn parse_toml(path: &Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    toml_edit::de::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// The upstream's definition of an item as it reads here: its own file, its committed override
/// (`overrides/` of the source), and the `--as` renames. Platform tables stay as written.
fn upstream_definition(
    tree: &Path,
    kind: ItemKind,
    name: &str,
    src_rel: &str,
    key: &str,
    pkgs: &BTreeMap<String, String>,
    bundles: &BTreeMap<String, String>,
) -> Result<Value, String> {
    let (file, ov) = match kind {
        ItemKind::Package => (
            tree.join(src_rel).join("package.toml"),
            tree.join("overrides/packages")
                .join(name)
                .join("override.toml"),
        ),
        ItemKind::Bundle => (
            tree.join(src_rel),
            tree.join("overrides/bundles").join(format!("{name}.toml")),
        ),
    };
    let raw = parse_toml(&file)?;
    let is_bundle = kind == ItemKind::Bundle;
    // Through the merge once, so it has the shape every layer has (no `schema`).
    let mut base = merge_override(is_bundle, &Value::Object(Default::default()), &raw);
    if ov.is_file() {
        base = merge_override(is_bundle, &base, &parse_toml(&ov)?);
    }
    rewrite_followed(kind, &mut base, key, pkgs, bundles);
    Ok(base)
}

fn tracked(root: &Path, rel: &str) -> bool {
    std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["ls-files", "--error-unmatch", "--", rel])
        .output()
        .is_ok_and(|o| o.status.success())
}

/// Journal the run, and commit `files` when `--commit` was passed.
#[allow(clippy::too_many_arguments)]
fn journal_and_commit(
    ctx: &Context,
    rc: &RepoCtx,
    a: &Args<'_>,
    op: &str,
    item: &Item2,
    (alias, url, rev): (&str, &str, &str),
    files: &[String],
) -> (Option<String>, Vec<Diagnostic>) {
    let root = &rc.m.root;
    let meta = dots_engine::JournalMeta {
        host: rc.m.facts.hostname.clone(),
        root: rc.m.ident.name.clone(),
        repo_rev: crate::lock_cmd::repo_rev(root),
        repo_dirty: true,
        upstream_rev: Some(short(rev).to_string()),
        dots_version: env!("CARGO_PKG_VERSION").into(),
    };
    let journal = Journal::new(&ctx.dirs.journal(), &new_run_id(), meta);
    let _ = journal.append(&JournalEntry {
        op: op.into(),
        pkg: item.key.clone(),
        provider: None,
        from: None,
        to: Some(format!("{alias} @ {}", short(rev))),
        exit: 0,
        dur_ms: 0,
        log: None,
        reason: None,
    });
    if !a.commit {
        return (None, Vec::new());
    }
    let message = format!(
        "dots: {op} {}\n\nDots-Op: {op}\nDots-Package: {}\nDots-Origin: {url}@{}\n",
        item.addr(),
        item.key,
        rev.get(..12).unwrap_or(rev)
    );
    let paths: Vec<&str> = files
        .iter()
        .filter(|f| rc.m.root.join(f).exists() || tracked(root, f))
        .map(String::as_str)
        .collect();
    match crate::lock_cmd::commit(root, &paths, &message) {
        Ok(sha) => (Some(sha), Vec::new()),
        Err(d) => (None, vec![d]),
    }
}

fn run_lock(ctx: &Context, cmd: &str) -> Result<RunLock, Box<Report>> {
    let _ = ctx.dirs.ensure_all();
    RunLock::acquire(&ctx.dirs.run_lock()).map_err(|d| {
        let exit = if d.code == "lock-busy" {
            ExitCode::LockBusy
        } else {
            ExitCode::Error
        };
        Box::new(Report::failure(cmd, exit, vec![d]))
    })
}

/// Add or remove `item` in the `ejected` list of the `[[upstream]]` that is `alias` / `url`.
fn edit_ejected(path: &Path, alias: &str, url: &str, item: &str, add: bool) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let mut doc: DocumentMut = text
        .parse()
        .map_err(|e: toml_edit::TomlError| e.to_string())?;
    let tables = doc
        .get_mut("upstream")
        .and_then(Item::as_array_of_tables_mut)
        .ok_or(
            "`upstream` in dots.toml is not written as `[[upstream]]` tables; edit it by hand",
        )?;
    let table = tables
        .iter_mut()
        .find(|t| {
            t.get("alias").and_then(Item::as_str) == Some(alias)
                || (t.get("alias").is_none() && t.get("url").and_then(Item::as_str) == Some(url))
        })
        .ok_or("the `[[upstream]]` entry is not in dots.toml (it comes from an included file?)")?;
    if add {
        if table.get("ejected").is_none() {
            table.insert("ejected", toml_edit::value(Array::new()));
        }
        let list = table
            .get_mut("ejected")
            .and_then(Item::as_array_mut)
            .ok_or("`ejected` in the `[[upstream]]` entry is not a list")?;
        if !list.iter().any(|v| v.as_str() == Some(item)) {
            list.push(item);
        }
    } else if let Some(list) = table.get_mut("ejected").and_then(Item::as_array_mut) {
        list.retain(|v| v.as_str() != Some(item));
        if list.is_empty() {
            table.remove("ejected");
        }
    }
    std::fs::write(path, doc.to_string()).map_err(|e| e.to_string())
}

fn files_rel(base_rel: &str, dir: &Path) -> Vec<String> {
    let mut m = crate::pull::Files::new();
    read_dir_files(dir, "", &mut m);
    m.keys().map(|k| format!("{base_rel}/{k}")).collect()
}

// ------------------------------------------------------------------ eject

fn find_followed(rc: &RepoCtx, address: &str) -> Result<Item2, Diagnostic> {
    let repo = &rc.repo;
    let (kind, name) = parse_item(address);
    let mut found: Vec<Item2> = Vec::new();
    match kind {
        Some(kind) => found.push(Item2 {
            kind,
            key: name.to_string(),
        }),
        None => {
            if let Some(k) = repo.followed_package(address) {
                found.push(Item2 {
                    kind: ItemKind::Package,
                    key: k.to_string(),
                });
            }
            if let Some(k) = repo.followed_bundle(address) {
                found.push(Item2 {
                    kind: ItemKind::Bundle,
                    key: k.to_string(),
                });
            }
            if found.is_empty() {
                if repo.packages.contains_key(name) {
                    found.push(Item2 {
                        kind: ItemKind::Package,
                        key: name.to_string(),
                    });
                }
                if repo.bundles.contains_key(name) && !name.starts_with("upstream:") {
                    found.push(Item2 {
                        kind: ItemKind::Bundle,
                        key: name.to_string(),
                    });
                }
            }
        }
    }
    let mut followed: Vec<String> = repo
        .packages
        .iter()
        .filter(|(_, p)| p.followed.is_some())
        .map(|(k, _)| format!("pkg:{k}"))
        .collect();
    followed.extend(
        repo.bundles
            .iter()
            .filter(|(k, b)| b.followed.is_some() && !k.starts_with("upstream:"))
            .map(|(k, _)| format!("bundle:{k}")),
    );
    if found.len() > 1 {
        return Err(Diagnostic::from_code(
            "usage-error",
            &[
                (
                    "detail",
                    &format!(
                        "`{address}` names a package and a bundle; write `pkg:{name}` or `bundle:{name}`"
                    ),
                ),
                ("help", "dots eject --help"),
            ],
        ));
    }
    let Some(item) = found.pop() else {
        return Err(Diagnostic::from_code(
            "eject-target-unknown",
            &[("target", address), ("known", &known_hint(&followed))],
        ));
    };
    let (is_followed, origin) = match item.kind {
        ItemKind::Package => match repo.packages.get(&item.key) {
            Some(p) => (p.followed.is_some(), p.origin.is_some()),
            None => (false, false),
        },
        ItemKind::Bundle => match repo.bundles.get(&item.key) {
            Some(b) if !item.key.starts_with("upstream:") => {
                (b.followed.is_some(), b.origin.is_some())
            }
            _ => (false, false),
        },
    };
    let exists = match item.kind {
        ItemKind::Package => repo.packages.contains_key(&item.key),
        ItemKind::Bundle => repo.bundles.contains_key(&item.key),
    };
    if !exists {
        return Err(Diagnostic::from_code(
            "eject-target-unknown",
            &[("target", address), ("known", &known_hint(&followed))],
        ));
    }
    if !is_followed {
        let detail = if origin {
            "it is already your own copy"
        } else {
            "it is your own item"
        };
        return Err(Diagnostic::from_code(
            "eject-not-followed",
            &[("item", &item.addr()), ("detail", detail)],
        ));
    }
    Ok(item)
}

/// `name in the upstream -> key here` for the items of `alias`, per kind.
fn rename_maps(
    repo: &dots_model::Repo,
    alias: &str,
) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
    let pick = |m: &BTreeMap<String, String>| {
        m.iter()
            .filter_map(|(addr, key)| {
                addr.strip_prefix(&format!("{alias}:"))
                    .map(|n| (n.to_string(), key.clone()))
            })
            .collect::<BTreeMap<_, _>>()
    };
    (pick(&repo.follows.packages), pick(&repo.follows.bundles))
}

pub fn eject(ctx: &Context, a: &Args<'_>) -> Report {
    let rc = match load(ctx, "eject") {
        Ok(rc) => rc,
        Err(r) => return *r,
    };
    let item = match find_followed(&rc, a.address) {
        Ok(i) => i,
        Err(d) => return fail("eject", vec![d]),
    };
    let f = match item.kind {
        ItemKind::Package => rc.repo.packages[&item.key].followed.clone(),
        ItemKind::Bundle => rc.repo.bundles[&item.key].followed.clone(),
    }
    .expect("checked followed");
    let root = rc.m.root.clone();
    let addr = item.addr();
    let chain = |detail: &str| {
        fail(
            "eject",
            vec![Diagnostic::from_code(
                "eject-through-chain",
                &[("item", &addr), ("alias", &f.alias), ("detail", detail)],
            )],
        )
    };
    let lock_path = crate::lock_cmd::path(&root);
    let lock = match Lock::load(&lock_path) {
        Ok(l) => l,
        Err(d) => return fail("eject", vec![d]),
    };
    let content = content_id(&f.alias, item.kind, &f.name);
    let Some(tree) = lock.content_for(&content).and_then(|r| r.tree.clone()) else {
        return chain("dots.lock has no content row for it");
    };
    let Some(entry) = rc
        .repo
        .manifest
        .upstream
        .iter()
        .find(|e| alias_for(ctx, e) == f.alias)
        .cloned()
    else {
        return chain("it is not in your dots.toml");
    };
    let checkout = ctx.dirs.upstream(&f.alias, &f.rev);
    let src_rel = SourceIndex::from_tree(&checkout).path(item.kind, &f.name);
    let src = checkout.join(&src_rel);
    if !src.exists() {
        return chain("the source does not hold it");
    }
    let Some(info) = rc.repo.effective.clone() else {
        return fail(
            "eject",
            vec![Diagnostic::from_code(
                "eject-changed-effective",
                &[
                    ("item", &addr),
                    ("detail", "the effective model is missing"),
                ],
            )],
        );
    };

    // A skill that is held would become the user's own with nobody having read it.
    if item.kind == ItemKind::Package {
        let resolution = crate::preview::offline_resolution(&rc);
        let units = crate::files_phase::RepoFiles {
            dirs: &ctx.dirs,
            rc: &rc,
            resolution: &resolution,
        }
        .skill_units(Some(std::slice::from_ref(&item.key)), false);
        if let Some(d) = crate::skill_ask::held_error(&units, &lock, "eject") {
            return fail("eject", vec![d]);
        }
    }

    // The definition to write: the upstream's file, then this repo's overrides of it.
    let (pkgs, bundles) = rename_maps(&rc.repo, &f.alias);
    let base = match upstream_definition(
        &checkout, item.kind, &f.name, &src_rel, &item.key, &pkgs, &bundles,
    ) {
        Ok(b) => b,
        Err(e) => return fail("eject", vec![write_err(&src_rel, &e)]),
    };
    let folded = info.fold_onto(&addr, &base, &[Scope::Repo]);
    let main_src = match item.kind {
        ItemKind::Package => src.join("package.toml"),
        ItemKind::Bundle => src.clone(),
    };
    let raw_text = std::fs::read_to_string(&main_src).unwrap_or_default();
    let verbatim = parse_toml(&main_src).is_ok_and(|mut raw| {
        if let Value::Object(m) = &mut raw {
            m.remove("schema");
        }
        raw == folded
    });
    let regenerated = !verbatim;
    let new_text = if regenerated {
        match folded.as_object().map(to_toml) {
            Some(Ok(t)) => t,
            Some(Err(e)) => return fail("eject", vec![write_err(&src_rel, &e)]),
            None => return fail("eject", vec![write_err(&src_rel, "not a table")]),
        }
    } else {
        raw_text
    };
    let folded_files: Vec<(String, PathBuf)> = info
        .overrides_of(&addr)
        .filter(|o| o.scope == Scope::Repo)
        .map(|o| (o.file.clone(), o.path.clone()))
        .collect();
    let kept: Vec<String> = info
        .overrides_of(&addr)
        .filter(|o| o.scope != Scope::Repo)
        .map(|o| o.file.clone())
        .collect();
    let dest_rel = crate::add::new_item_path(item.kind, &item.key, a.category);
    let dest = root.join(&dest_rel);
    if dest.exists() {
        return fail("eject", vec![write_err(&dest_rel, "it already exists")]);
    }
    let mut written = match item.kind {
        ItemKind::Package => files_rel(&dest_rel, &src),
        ItemKind::Bundle => vec![dest_rel.clone()],
    };
    written.sort();
    let origin = Origin {
        repo: f.url.clone(),
        path: src_rel.clone(),
        rev: f.rev.clone(),
        tree: tree.clone(),
    };
    let item_ref = format!("{}:{}", item.kind.word(), f.name);
    let mut changed = vec!["dots.toml".to_string(), dots_lock::FILE.to_string()];
    let removed: Vec<String> = folded_files.iter().map(|(f, _)| f.clone()).collect();
    changed.extend(removed.iter().cloned());
    changed.push(dest_rel.clone());

    let mut report_files = changed.clone();
    report_files.sort();
    let mut data = json!({
        "action": "eject",
        "dry_run": a.dry_run,
        "applied": false,
        "item": item.json(&f.name),
        "source": { "alias": f.alias, "url": f.url, "rev": f.rev, "path": src_rel, "tree": tree },
        "files": report_files,
        "written": written,
        "removed": removed,
        "regenerated": regenerated,
        "folded": folded_files.iter().map(|(file, _)| json!({ "file": file, "scope": "repo" })).collect::<Vec<_>>(),
        "kept": kept,
        "commit": null,
    });
    let mut warnings = rc.m.warnings.clone();

    if !a.dry_run {
        let _lock = match run_lock(ctx, "eject") {
            Ok(l) => l,
            Err(r) => return *r,
        };
        let mut snap_paths = vec![root.join("dots.toml"), lock_path.clone()];
        snap_paths.extend(folded_files.iter().map(|(_, p)| p.clone()));
        let snap = Snapshot::take(snap_paths);
        let rollback = |dest: &Path| {
            snap.restore();
            if dest.is_dir() {
                let _ = std::fs::remove_dir_all(dest);
            } else {
                let _ = std::fs::remove_file(dest);
            }
        };
        let write = || -> Result<(), Diagnostic> {
            let err = |e: &dyn std::fmt::Display| write_err(&dest_rel, &e.to_string());
            let main = match item.kind {
                ItemKind::Package => {
                    copy_dir(&src, &dest).map_err(|e| err(&e))?;
                    dest.join("package.toml")
                }
                ItemKind::Bundle => {
                    if let Some(p) = dest.parent() {
                        std::fs::create_dir_all(p).map_err(|e| err(&e))?;
                    }
                    dest.clone()
                }
            };
            std::fs::write(&main, &new_text).map_err(|e| err(&e))?;
            write_origin(&main, &origin, None).map_err(|e| write_err(&dest_rel, &e))?;
            edit_ejected(
                &root.join("dots.toml"),
                &f.alias,
                &entry.url,
                &item_ref,
                true,
            )
            .map_err(|e| write_err("dots.toml", &e))?;
            let mut lock = lock.clone();
            lock.content.retain(|c| c.item != content);
            // The copy is the user's own now: acceptances of the followed skills go with it.
            if item.kind == ItemKind::Package {
                lock.remove_skills_of_package(&f.alias, &f.name);
            }
            lock.normalize();
            lock.save(&lock_path)?;
            for (_, p) in &folded_files {
                let _ = std::fs::remove_file(p);
                if let Some(d) = p.parent() {
                    let _ = std::fs::remove_dir(d);
                }
            }
            Ok(())
        };
        if let Err(d) = write() {
            rollback(&dest);
            return fail("eject", vec![d]);
        }
        // The item must resolve to what it did.
        let after = match load_repo(ctx, None) {
            Ok(rc2) => rc2,
            Err((errors, _)) => {
                rollback(&dest);
                return fail("eject", errors);
            }
        };
        let local = match item.kind {
            ItemKind::Package => after
                .repo
                .packages
                .get(&item.key)
                .is_some_and(|p| p.followed.is_none() && p.origin.is_some()),
            ItemKind::Bundle => after
                .repo
                .bundles
                .get(&item.key)
                .is_some_and(|b| b.followed.is_none() && b.origin.is_some()),
        };
        let before = resolved(&info, &addr);
        let now = after
            .repo
            .effective
            .as_deref()
            .and_then(|i| resolved(i, &addr));
        let why = if local {
            differs(&before, &now)
        } else {
            Some("it is still supplied by the source".to_string())
        };
        if let Some(detail) = why {
            rollback(&dest);
            return fail(
                "eject",
                vec![Diagnostic::from_code(
                    "eject-changed-effective",
                    &[("item", &addr), ("detail", &detail)],
                )],
            );
        }
        data["applied"] = json!(true);
        let (sha, w) = journal_and_commit(
            ctx,
            &rc,
            a,
            "eject",
            &item,
            (&f.alias, &f.url, &f.rev),
            &changed,
        );
        data["commit"] = json!(sha);
        warnings.extend(w);
    }

    let mut report = Report::ok("eject", data);
    report.warnings = warnings;
    let text = if a.dry_run {
        format!(
            "Would eject {addr}: it becomes yours at {dest_rel} (from {} @ {})",
            f.alias,
            short(&f.rev)
        )
    } else {
        format!(
            "Ejected {addr}: it is yours now at {dest_rel} (from {} @ {})",
            f.alias,
            short(&f.rev)
        )
    };
    report = report.with_headline(if a.dry_run { Tone::Info } else { Tone::Ok }, text);
    let mut facts = vec![
        (
            "definition".to_string(),
            Cell::muted(if regenerated {
                "rewritten from the effective definition (comments are not kept)"
            } else {
                "copied as the source has it"
            }),
        ),
        (
            "origin".to_string(),
            Cell::muted(format!("{} @ {}", f.url, short(&f.rev))),
        ),
    ];
    if !folded_files.is_empty() {
        facts.push((
            "folded".to_string(),
            Cell::muted(
                folded_files
                    .iter()
                    .map(|(f, _)| f.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
        ));
    }
    if !kept.is_empty() {
        facts.push(("still applied".to_string(), Cell::muted(kept.join(", "))));
    }
    report.push(Block::Section(
        Section::new(&addr).block(Block::Facts(facts)),
    ));
    if a.dry_run {
        report.push(Block::Hint(
            "Dry run: nothing was changed. Run without --dry-run to eject.".to_string(),
        ));
    } else {
        report.push(Block::Hint(format!(
            "dots pull {}   merges the source's changes into your copy",
            item.key
        )));
        report.push(Block::Hint(format!(
            "dots uneject {addr}   follows the source again"
        )));
    }
    report
}

// ------------------------------------------------------------------ uneject

/// One local edit that overrides cannot express.
struct Edit {
    file: String,
    kind: &'static str,
    detail: String,
    diff: Vec<String>,
}

fn text_diff(old: &[u8], new: &[u8]) -> Vec<String> {
    match (std::str::from_utf8(old), std::str::from_utf8(new)) {
        (Ok(o), Ok(n)) => dots_review::render_diff(&dots_review::unified_diff(o, n))
            .lines()
            .map(str::to_string)
            .collect(),
        _ => vec!["binary file differs".to_string()],
    }
}

pub fn uneject(ctx: &Context, a: &Args<'_>) -> Report {
    let rc = match load(ctx, "uneject") {
        Ok(rc) => rc,
        Err(r) => return *r,
    };
    let root = rc.m.root.clone();
    let copies = copies_of(&root, &rc.repo);
    let (kind, name) = parse_item(a.address);
    let Some(c) = copies
        .iter()
        .find(|c| c.key == name && kind.is_none_or(|k| k == c.kind) || c.address() == a.address)
    else {
        let (kind2, n2) = parse_item(a.address);
        let exists = match kind2 {
            Some(ItemKind::Bundle) => rc.repo.bundles.contains_key(n2),
            Some(ItemKind::Package) => rc.repo.packages.contains_key(n2),
            None => rc.repo.packages.contains_key(n2) || rc.repo.bundles.contains_key(n2),
        };
        let d = if exists {
            Diagnostic::from_code(
                "uneject-not-a-copy",
                &[
                    ("item", a.address),
                    (
                        "detail",
                        "it has no complete `[origin]` (it is your own item, or still followed)",
                    ),
                ],
            )
        } else {
            let known: Vec<String> = copies.iter().map(|c| c.address()).collect();
            Diagnostic::from_code(
                "uneject-target-unknown",
                &[("target", a.address), ("known", &known_hint(&known))],
            )
        };
        return fail("uneject", vec![d]);
    };
    let c = c.clone();
    let item = Item2 {
        kind: c.kind,
        key: c.key.clone(),
    };
    let addr = item.addr();
    let src_name = c.name().to_string();
    let item_ref = format!("{}:{src_name}", c.kind.word());
    let Some(info) = rc.repo.effective.clone() else {
        return fail(
            "uneject",
            vec![Diagnostic::from_code(
                "uneject-changed-effective",
                &[
                    ("item", &addr),
                    ("detail", "the effective model is missing"),
                ],
            )],
        );
    };

    // The source: the entry that already follows it, or a new one.
    let entries = &rc.repo.manifest.upstream;
    let existing = entries
        .iter()
        .position(|e| source_of(ctx, e).is_ok_and(|s| s.canonical() == c.repo));
    let source = match existing {
        Some(i) => source_of(ctx, &entries[i]),
        None => copy_source(ctx, &c.repo),
    };
    let source = match source {
        Ok(s) => s,
        Err(d) => return fail("uneject", vec![d]),
    };
    let alias = match existing {
        Some(i) => alias_for(ctx, &entries[i]),
        None => {
            let base = crate::upstream::default_alias(&source);
            let taken: Vec<String> = entries.iter().map(|e| alias_for(ctx, e)).collect();
            let mut n = 1;
            let mut cand = base.clone();
            while taken.contains(&cand) {
                n += 1;
                cand = format!("{base}-{n}");
            }
            cand
        }
    };
    let was_ejected = existing.is_some_and(|i| entries[i].ejected.contains(&item_ref));
    let lock_path = crate::lock_cmd::path(&root);
    let lock = match Lock::load(&lock_path) {
        Ok(l) => l,
        Err(d) => return fail("uneject", vec![d]),
    };
    let pinned = lock
        .upstream
        .iter()
        .find(|r| r.alias == alias)
        .map(|r| r.rev.clone());
    let pin = pinned.clone().unwrap_or_else(|| c.rev.clone());
    let store = match open_store(ctx) {
        Ok(s) => s,
        Err(d) => return fail("uneject", vec![d]),
    };
    let origin_r = match store.resolve(&source, Some(&c.rev)) {
        Ok(r) => r,
        Err(_) => {
            return fail(
                "uneject",
                vec![Diagnostic::from_code(
                    "pull-base-missing",
                    &[
                        ("item", &c.address()),
                        ("rev", short(&c.rev)),
                        ("source", &c.repo),
                    ],
                )],
            );
        }
    };
    let tree_at_pin = if pin == c.rev {
        Some(c.tree.clone())
    } else {
        store
            .resolve(&source, Some(&pin))
            .ok()
            .and_then(|r| store.tree_id(&r, &r.commit, &c.origin_path))
    };
    let Some(tree_at_pin) = tree_at_pin else {
        return fail(
            "uneject",
            vec![Diagnostic::from_code(
                "upstream-item-missing",
                &[
                    ("alias", &alias),
                    ("kind", c.kind.noun()),
                    ("name", &src_name),
                    ("rev", short(&pin)),
                ],
            )],
        );
    };
    let tmp = match tempfile::Builder::new().prefix("dots-uneject-").tempdir() {
        Ok(t) => t,
        Err(e) => {
            return fail(
                "uneject",
                vec![write_err("a temporary directory", &e.to_string())],
            );
        }
    };
    if let Err(d) = store.materialize(&origin_r, tmp.path(), Filter::All) {
        return fail("uneject", vec![d]);
    }

    // Renames the entry carries, plus this item's own.
    let mut pkgs = BTreeMap::new();
    let mut bundles = BTreeMap::new();
    let mut rename = existing
        .map(|i| entries[i].rename.clone())
        .unwrap_or_default();
    if c.key != src_name {
        rename
            .entry(item_ref.clone())
            .or_insert_with(|| c.key.clone());
    }
    for (k, v) in &rename {
        if let Some(n) = k.strip_prefix("pkg:") {
            pkgs.insert(n.to_string(), v.clone());
        } else if let Some(n) = k.strip_prefix("bundle:") {
            bundles.insert(n.to_string(), v.clone());
        }
    }
    let base = match upstream_definition(
        tmp.path(),
        c.kind,
        &src_name,
        &c.origin_path,
        &c.key,
        &pkgs,
        &bundles,
    ) {
        Ok(b) => b,
        Err(e) => return fail("uneject", vec![write_err(&c.origin_path, &e)]),
    };
    let target = info.folded(&addr, &[Scope::Repo]).unwrap_or(Value::Null);

    // What cannot be expressed.
    let main_rel = match c.kind {
        ItemKind::Package => format!("{}/package.toml", c.rel),
        ItemKind::Bundle => c.rel.clone(),
    };
    let mut edits: Vec<Edit> = Vec::new();
    if c.kind == ItemKind::Package {
        let theirs = read_item(&tmp, &c.origin_path);
        let ours = read_local(&c);
        let mut names: Vec<&String> = theirs.keys().chain(ours.keys()).collect();
        names.sort();
        names.dedup();
        for rel in names.into_iter().filter(|r| *r != "package.toml") {
            let file = format!("{}/{rel}", c.rel);
            match (theirs.get(rel), ours.get(rel)) {
                (Some((t, te)), Some((o, oe))) => {
                    if t != o {
                        edits.push(Edit {
                            file,
                            kind: "changed",
                            detail: "edited by hand".into(),
                            diff: text_diff(t, o),
                        });
                    } else if te != oe {
                        edits.push(Edit {
                            file,
                            kind: "mode",
                            detail: "the executable bit changed".into(),
                            diff: Vec::new(),
                        });
                    }
                }
                (None, Some((o, _))) => edits.push(Edit {
                    file,
                    kind: "added",
                    detail: "a file the source does not have".into(),
                    diff: text_diff(b"", o),
                }),
                (Some((t, _)), None) => edits.push(Edit {
                    file,
                    kind: "removed",
                    detail: "a file of the source that is gone".into(),
                    diff: text_diff(t, b""),
                }),
                (None, None) => {}
            }
        }
    }
    let ex = express(c.kind == ItemKind::Bundle, &base, &target);
    for p in &ex.problems {
        edits.push(Edit {
            file: main_rel.clone(),
            kind: "setting",
            detail: p.clone(),
            diff: Vec::new(),
        });
    }
    let item_json = item.json(&src_name);
    if !edits.is_empty() {
        let list = edits
            .iter()
            .map(|e| format!("{} ({})", e.file, e.detail))
            .collect::<Vec<_>>()
            .join("; ");
        let mut report = fail(
            "uneject",
            vec![Diagnostic::from_code(
                "uneject-not-expressible",
                &[
                    ("item", &addr),
                    ("count", &edits.len().to_string()),
                    ("edits", &list),
                ],
            )],
        );
        report.data = json!({
            "action": "uneject", "dry_run": a.dry_run, "applied": false, "item": item_json,
            "unexpressible": edits.iter().map(|e| json!({
                "file": e.file, "kind": e.kind, "detail": e.detail, "diff": e.diff,
            })).collect::<Vec<_>>(),
        });
        for e in &edits {
            if !e.diff.is_empty() {
                report.push(Block::Code {
                    title: Some(format!("{} ({})", e.file, e.detail)),
                    lines: e.diff.clone(),
                });
            }
        }
        return report;
    }

    // The repo as it would be: the entry, the lock, no copy.
    let mut after: Vec<Upstream> = entries.clone();
    match existing {
        Some(i) => {
            if was_ejected {
                after[i].ejected.retain(|x| *x != item_ref);
            } else {
                if !after[i].import.contains(&item_ref) {
                    after[i].import.push(item_ref.clone());
                }
                if c.key != src_name {
                    after[i].rename.insert(item_ref.clone(), c.key.clone());
                }
            }
        }
        None => after.push(Upstream {
            alias: Some(alias.clone()),
            url: c.repo.clone(),
            import: vec![item_ref.clone()],
            rename: if c.key != src_name {
                BTreeMap::from([(item_ref.clone(), c.key.clone())])
            } else {
                BTreeMap::new()
            },
            ..Default::default()
        }),
    }
    let content = content_id(&alias, c.kind, &src_name);
    let mut lock_after = lock.clone();
    if pinned.is_none() {
        lock_after.upstream.push(UpstreamRow {
            alias: alias.clone(),
            rev: pin.clone(),
            extra: Default::default(),
        });
    }
    let mut row = ContentRow::new(&content);
    row.rev = Some(pin.clone());
    row.tree = Some(tree_at_pin.clone());
    lock_after.set_content(row);
    lock_after.normalize();
    let cand = Candidate {
        upstream: Some(after),
        lock: Some(lock_after.clone()),
        without: vec![(c.kind == ItemKind::Bundle, c.key.clone())],
        ..Default::default()
    };
    let cand_rc = match load_repo_with(ctx, None, &cand) {
        Ok(rc) => Some(rc),
        Err((errors, _)) => {
            let errors: Vec<Diagnostic> = errors
                .into_iter()
                .filter(|d| d.code != "stale-override")
                .collect();
            if !errors.is_empty() {
                return fail("uneject", errors);
            }
            None
        }
    };

    // The copy's skills were already the user's own. Following again records an acceptance for
    // each one whose content is what the copy has (the source at its origin rev); a skill that
    // differs, or that the copy does not have, stays held until it is accepted.
    let mut accepted_skills: Vec<String> = Vec::new();
    if c.kind == ItemKind::Package
        && let Some(crc) = &cand_rc
    {
        let at_pin = crate::skill_ask::units_of(
            ctx,
            crc,
            &crate::preview::offline_resolution(crc),
            Some(std::slice::from_ref(&c.key)),
        );
        let origin = crate::skill_ask::followed_as_copy(
            ctx,
            &root,
            entries,
            &lock,
            &source,
            &c.rev,
            std::slice::from_ref(&src_name),
        );
        if let Ok(o) = origin {
            let had = crate::skill_ask::units_of(ctx, &o.rc, &o.resolution, None);
            for u in at_pin.iter().filter(|u| u.alias == alias) {
                let same = u.hash().is_some()
                    && had.iter().any(|h| {
                        h.alias == o.alias
                            && h.source_package == src_name
                            && h.kind == u.kind
                            && h.name == u.name
                            && h.hash() == u.hash()
                    });
                if same && let Some(hash) = u.hash() {
                    lock_after.set_skill(dots_lock::SkillRow::new(&u.item, hash, &u.rev));
                    accepted_skills.push(u.item.clone());
                }
            }
            lock_after.normalize();
        }
    }

    let ov_rel = match c.kind {
        ItemKind::Package => format!("overrides/packages/{}/override.toml", c.key),
        ItemKind::Bundle => format!("overrides/bundles/{}.toml", c.key),
    };
    let ov_path = root.join(&ov_rel);
    let ov_text = if ex.value.is_empty() {
        None
    } else {
        match to_toml(&ex.value) {
            Ok(t) => Some(t),
            Err(e) => return fail("uneject", vec![write_err(&ov_rel, &e)]),
        }
    };
    let mut changed = vec![
        "dots.toml".to_string(),
        dots_lock::FILE.to_string(),
        c.rel.clone(),
        ov_rel.clone(),
    ];
    changed.sort();
    let mut data = json!({
        "action": "uneject",
        "dry_run": a.dry_run,
        "applied": false,
        "item": item_json,
        "source": {
            "alias": alias, "url": c.repo, "rev": pin, "path": c.origin_path,
            "tree": tree_at_pin, "new_entry": existing.is_none(),
        },
        "override": ov_text.as_ref().map(|_| json!({
            "file": ov_rel, "keys": ex.value.keys().collect::<Vec<_>>(),
        })),
        "files": changed,
        "removed": [c.rel],
        "unexpressible": [],
        "accepted_skills": accepted_skills,
        "commit": null,
    });
    let mut warnings = rc.m.warnings.clone();

    if !a.dry_run {
        let _lock = match run_lock(ctx, "uneject") {
            Ok(l) => l,
            Err(r) => return *r,
        };
        let snap = Snapshot::take([root.join("dots.toml"), lock_path.clone(), ov_path.clone()]);
        let keep = match tempfile::Builder::new().prefix("dots-copy-").tempdir() {
            Ok(t) => t,
            Err(e) => {
                return fail(
                    "uneject",
                    vec![write_err("a temporary directory", &e.to_string())],
                );
            }
        };
        let saved = keep.path().join("item");
        let saved_ok = match c.kind {
            ItemKind::Package => copy_dir(&c.path, &saved).is_ok(),
            ItemKind::Bundle => std::fs::copy(&c.path, &saved).is_ok(),
        };
        if !saved_ok {
            return fail(
                "uneject",
                vec![write_err(&c.rel, "could not take a backup of the copy")],
            );
        }
        let rollback = || {
            snap.restore();
            match c.kind {
                ItemKind::Package => {
                    let _ = std::fs::remove_dir_all(&c.path);
                    let _ = copy_dir(&saved, &c.path);
                }
                ItemKind::Bundle => {
                    let _ = std::fs::copy(&saved, &c.path);
                }
            }
            if let Some(d) = ov_path.parent()
                && !snap.0[2].1.is_some()
            {
                let _ = std::fs::remove_dir(d);
            }
        };
        let write = || -> Result<(), Diagnostic> {
            match c.kind {
                ItemKind::Package => std::fs::remove_dir_all(&c.path),
                ItemKind::Bundle => std::fs::remove_file(&c.path),
            }
            .map_err(|e| write_err(&c.rel, &e.to_string()))?;
            match &ov_text {
                Some(t) => {
                    if let Some(d) = ov_path.parent() {
                        std::fs::create_dir_all(d)
                            .map_err(|e| write_err(&ov_rel, &e.to_string()))?;
                    }
                    std::fs::write(&ov_path, t).map_err(|e| write_err(&ov_rel, &e.to_string()))?;
                }
                None => {
                    let _ = std::fs::remove_file(&ov_path);
                    if let Some(d) = ov_path.parent() {
                        let _ = std::fs::remove_dir(d);
                    }
                }
            }
            let manifest = root.join("dots.toml");
            if was_ejected {
                edit_ejected(
                    &manifest,
                    &alias,
                    &entries[existing.unwrap_or(0)].url,
                    &item_ref,
                    false,
                )
                .map_err(|e| write_err("dots.toml", &e))?;
            } else {
                let rename_pair =
                    (c.key != src_name).then_some((item_ref.as_str(), c.key.as_str()));
                let edit = ManifestEdit {
                    alias: &alias,
                    url: existing.map_or(c.repo.as_str(), |i| entries[i].url.as_str()),
                    follow: None,
                    import: &item_ref,
                    rename: rename_pair,
                    exclude: &[],
                };
                edit_manifest(&manifest, &edit).map_err(|e| write_err("dots.toml", &e))?;
            }
            lock_after.save(&lock_path)?;
            Ok(())
        };
        if let Err(d) = write() {
            rollback();
            return fail("uneject", vec![d]);
        }
        let after = match load_repo(ctx, None) {
            Ok(rc2) => rc2,
            Err((errors, _)) => {
                rollback();
                return fail("uneject", errors);
            }
        };
        let followed = match c.kind {
            ItemKind::Package => after
                .repo
                .packages
                .get(&c.key)
                .is_some_and(|p| p.followed.is_some()),
            ItemKind::Bundle => after
                .repo
                .bundles
                .get(&c.key)
                .is_some_and(|b| b.followed.is_some()),
        };
        let before = resolved(&info, &addr);
        let now = after
            .repo
            .effective
            .as_deref()
            .and_then(|i| resolved(i, &addr));
        let why = if followed {
            differs(&before, &now)
        } else {
            Some("it is not supplied by the source".to_string())
        };
        if let Some(detail) = why {
            rollback();
            return fail(
                "uneject",
                vec![Diagnostic::from_code(
                    "uneject-changed-effective",
                    &[("item", &addr), ("detail", &detail)],
                )],
            );
        }
        data["applied"] = json!(true);
        let (sha, w) = journal_and_commit(
            ctx,
            &rc,
            a,
            "uneject",
            &item,
            (&alias, &c.repo, &pin),
            &changed,
        );
        data["commit"] = json!(sha);
        warnings.extend(w);
    }

    let mut report = Report::ok("uneject", data);
    report.warnings = warnings;
    let text = if a.dry_run {
        format!("Would follow {addr} again from {alias} @ {}", short(&pin))
    } else {
        format!("{addr} follows {alias} @ {} again", short(&pin))
    };
    report = report.with_headline(if a.dry_run { Tone::Info } else { Tone::Ok }, text);
    let mut facts = vec![(
        "copy".to_string(),
        Cell::muted(format!("{} is removed", c.rel)),
    )];
    facts.push((
        "override".to_string(),
        Cell::muted(if ov_text.is_some() {
            format!("your edits are in {ov_rel}")
        } else {
            "none needed".to_string()
        }),
    ));
    if existing.is_none() {
        facts.push((
            "source".to_string(),
            Cell::muted(format!("new [[upstream]] `{alias}`")),
        ));
    }
    report.push(Block::Section(
        Section::new(&addr).block(Block::Facts(facts)),
    ));
    if a.dry_run {
        report.push(Block::Hint(
            "Dry run: nothing was changed. Run without --dry-run to follow again.".to_string(),
        ));
    }
    report
}
