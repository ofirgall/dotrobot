//! The review: every piece of code a source will run, what changed since it was last reviewed,
//! and what the per-source policies do to it.

use std::collections::{BTreeMap, BTreeSet};

use dots_core::{Block, Cell, Diagnostic, Marker, Row, Section, State, Style, Table, Tone};
use dots_model::Repo;
use dots_source::{Entry, Resolved, Store, short};
use serde_json::{Value, json};

use crate::diff::{self, DiffLine};
use crate::items::DenyScope;
use crate::items::{
    AgentFiles, CodeItem, Files, PluginManifests, UnreadPlugin, collect, expand, hash,
};
use crate::policy::{Policy, Scripts, Trust};
use crate::record::{RecordedItem, ReviewRecord};

/// The bundles and packages being added or pulled (as named in the source).
#[derive(Debug, Clone, Default)]
pub struct Selection {
    pub bundles: Vec<String>,
    pub packages: Vec<String>,
}

/// The files of a source at one commit, read from the mirror's object database.
pub struct StoreFiles<'a> {
    store: &'a Store,
    resolved: &'a Resolved,
    entries: BTreeMap<String, Entry>,
}

impl<'a> StoreFiles<'a> {
    pub fn open(store: &'a Store, resolved: &'a Resolved) -> Result<StoreFiles<'a>, Diagnostic> {
        let entries = store
            .list_tree(resolved)?
            .into_iter()
            .map(|e| (e.path.clone(), e))
            .collect();
        Ok(StoreFiles {
            store,
            resolved,
            entries,
        })
    }
}

impl Files for StoreFiles<'_> {
    fn exists(&self, path: &str) -> bool {
        self.entries.contains_key(path)
    }
    fn is_executable(&self, path: &str) -> bool {
        self.entries.get(path).is_some_and(|e| e.mode == "100755")
    }
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        let e = self.entries.get(path)?;
        if e.mode == "160000" {
            return None;
        }
        // A symlink's blob is its target text, which is what is shown.
        self.store
            .read_file(self.resolved, &self.resolved.commit, path)
    }
    fn under(&self, dir: &str) -> Vec<String> {
        let prefix = format!("{}/", dir.trim_end_matches('/'));
        self.entries
            .range(prefix.clone()..)
            .take_while(|(k, _)| k.starts_with(&prefix))
            .filter(|(_, e)| e.mode != "160000")
            .map(|(k, _)| k.clone())
            .collect()
    }
}

/// Is an item new, changed or unchanged since the reviewed record?
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    New,
    Changed,
    Unchanged,
}

impl Change {
    pub fn word(self) -> &'static str {
        match self {
            Change::New => "new",
            Change::Changed => "changed",
            Change::Unchanged => "unchanged",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ReviewItem {
    pub item: CodeItem,
    pub change: Change,
    /// `scripts = "deny"` drops it (and, for most kinds, its package).
    pub blocked: bool,
    /// What was reviewed before, for a changed item.
    pub previous: Option<RecordedItem>,
    /// The diff from the reviewed version; `None` when it is not available (a new item, or the
    /// old revision is no longer in the mirror).
    pub diff: Option<Vec<DiffLine>>,
}

/// Code that was reviewed before and is gone from the source.
#[derive(Debug, Clone)]
pub struct RemovedItem {
    pub key: String,
    pub item: RecordedItem,
}

/// A package `scripts = "deny"` keeps off the machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockedPackage {
    pub package: String,
    /// The keys of the code that blocks it.
    pub because: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Review {
    /// `Source::canonical()`.
    pub source: String,
    pub rev: String,
    /// The revision the previous review was at (`None`: nothing reviewed before).
    pub previous_rev: Option<String>,
    pub policy: Policy,
    /// The packages reviewed: the selection with its dependencies in the source.
    pub packages: BTreeSet<String>,
    /// Names asked for that the source does not have (`bundle:x`, `pkg:y`).
    pub missing: Vec<String>,
    /// New and changed first, then blocked, then unchanged.
    pub items: Vec<ReviewItem>,
    pub removed: Vec<RemovedItem>,
    pub blocked_packages: Vec<BlockedPackage>,
    pub unread: Vec<UnreadPlugin>,
    pub warnings: Vec<Diagnostic>,
}

pub struct Input<'a> {
    pub store: &'a Store,
    pub resolved: &'a Resolved,
    pub repo: &'a Repo,
    pub selection: &'a Selection,
    pub policy: Policy,
    /// Reads plugin manifests (`review = { manifest, commands }`); without it a plugin's
    /// commands are listed as unread and the review is incomplete.
    pub plugins: Option<&'a dyn PluginManifests>,
    /// Tells which followed files go into an agent's config directory; without it none is
    /// listed as `agent-config`.
    pub agents: Option<&'a dyn AgentFiles>,
}

/// Review `input.selection` at `input.resolved`, against what `record` says was reviewed.
///
/// Nothing from the source runs: the model is already loaded, and files are read from the
/// object database. For an `add`, pass the stored record of the alias if there is one (`None`
/// reviews everything); for a `pull`, pass the stored record and the new resolved rev.
pub fn review(input: &Input<'_>, record: Option<&ReviewRecord>) -> Result<Review, Diagnostic> {
    let files = StoreFiles::open(input.store, input.resolved)?;
    let (packages, missing) = expand(
        input.repo,
        &input.selection.bundles,
        &input.selection.packages,
    );
    let collected = collect(input.repo, &packages, &files, input.plugins, input.agents);
    let mut review = Review::build(
        input.resolved.source.canonical(),
        input.resolved.commit.clone(),
        input.policy,
        packages,
        missing,
        collected.items,
        collected.unread,
        record,
    );
    // The old text, for diffs of changed code.
    if let Some(rec) = record
        && rec.rev != review.rev
        && review.items.iter().any(|i| i.change == Change::Changed)
    {
        let old = old_texts(input, &rec.rev, &review.packages);
        review.attach_diffs(&old);
    }
    Ok(review)
}

/// The reviewed revision's code, by key. Empty when that revision is not in the mirror or does
/// not load: the diff is then unavailable, and the review says so.
fn old_texts(
    input: &Input<'_>,
    rev: &str,
    packages: &BTreeSet<String>,
) -> BTreeMap<String, String> {
    let Ok(old) = input.store.resolve(&input.resolved.source, Some(rev)) else {
        return BTreeMap::new();
    };
    if old.commit != rev {
        return BTreeMap::new();
    }
    let Ok(repo) = input.store.read_repo(&old) else {
        return BTreeMap::new();
    };
    let Ok(files) = StoreFiles::open(input.store, &old) else {
        return BTreeMap::new();
    };
    // The package set at the old revision: the same names (a package that did not exist then
    // has no old code).
    let collected = collect(&repo.repo, packages, &files, input.plugins, input.agents);
    collected
        .items
        .into_iter()
        .map(|i| (i.key, i.text))
        .collect()
}

impl Review {
    #[allow(clippy::too_many_arguments)]
    fn build(
        source: String,
        rev: String,
        policy: Policy,
        packages: BTreeSet<String>,
        missing: Vec<String>,
        found: Vec<CodeItem>,
        unread: Vec<UnreadPlugin>,
        record: Option<&ReviewRecord>,
    ) -> Review {
        let mut items: Vec<ReviewItem> = found
            .into_iter()
            .map(|item| {
                let blocked = policy.scripts == Scripts::Deny && item.kind.deny_scope().is_some();
                let previous = record.and_then(|r| r.items.get(&item.key)).cloned();
                let change = match &previous {
                    None => Change::New,
                    Some(p) if p.sha256 == item.sha256 => Change::Unchanged,
                    Some(_) => Change::Changed,
                };
                ReviewItem {
                    item,
                    change,
                    blocked,
                    previous: if change == Change::Changed {
                        previous
                    } else {
                        None
                    },
                    diff: None,
                }
            })
            .collect();
        let rank = |i: &ReviewItem| match (i.blocked, i.change) {
            (false, Change::Changed) => 0,
            (false, Change::New) => 1,
            (true, _) => 2,
            (false, Change::Unchanged) => 3,
        };
        items.sort_by(|a, b| {
            rank(a)
                .cmp(&rank(b))
                .then_with(|| a.item.key.cmp(&b.item.key))
        });

        let present: BTreeSet<&str> = items.iter().map(|i| i.item.key.as_str()).collect();
        let removed: Vec<RemovedItem> = record
            .map(|r| {
                r.items
                    .iter()
                    .filter(|(k, i)| {
                        !present.contains(k.as_str())
                            && i.package.as_ref().is_some_and(|p| packages.contains(p))
                    })
                    .map(|(k, i)| RemovedItem {
                        key: k.clone(),
                        item: i.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default();

        let mut blocked: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for i in items.iter().filter(|i| i.blocked) {
            if i.item.kind.deny_scope() != Some(DenyScope::Package) {
                continue;
            }
            let owners: Vec<&String> = match &i.item.package {
                Some(p) => vec![p],
                None => i.item.used_by.iter().collect(),
            };
            for o in owners {
                blocked
                    .entry(o.clone())
                    .or_default()
                    .push(i.item.key.clone());
            }
        }
        let blocked_packages = blocked
            .into_iter()
            .map(|(package, because)| BlockedPackage { package, because })
            .collect();

        let warnings = unread
            .iter()
            .map(|u| {
                Diagnostic::from_code(
                    "review-plugin-unreadable",
                    &[
                        ("package", &u.package),
                        ("provider", &u.provider),
                        ("detail", &u.reason),
                    ],
                )
            })
            .collect();

        Review {
            source,
            previous_rev: record.map(|r| r.rev.clone()),
            rev,
            policy,
            packages,
            missing,
            items,
            removed,
            blocked_packages,
            unread,
            warnings,
        }
    }

    /// Fill in the diffs of changed items from the old texts. A text is only used when it is
    /// what was reviewed (its hash matches the record).
    fn attach_diffs(&mut self, old: &BTreeMap<String, String>) {
        for i in &mut self.items {
            if i.change != Change::Changed {
                continue;
            }
            let (Some(prev), Some(text)) = (&i.previous, old.get(&i.item.key)) else {
                continue;
            };
            if hash(text.as_bytes()) == prev.sha256 {
                i.diff = Some(diff::unified(text, &i.item.text));
            }
        }
    }

    /// New and changed code that is not blocked: what the user must read.
    pub fn to_confirm(&self) -> impl Iterator<Item = &ReviewItem> {
        self.items
            .iter()
            .filter(|i| !i.blocked && i.change != Change::Unchanged)
    }

    /// Does the policy require the user to confirm this review?
    pub fn needs_confirmation(&self) -> bool {
        self.policy.trust == Trust::Review && self.to_confirm().next().is_some()
    }

    /// Nothing new, changed or removed: a pull has nothing to show.
    pub fn is_unchanged(&self) -> bool {
        self.items.iter().all(|i| i.change == Change::Unchanged) && self.removed.is_empty()
    }

    /// Can every command be known? `false` when a plugin manifest was not read.
    pub fn is_complete(&self) -> bool {
        self.unread.is_empty()
    }

    /// The packages `scripts = "deny"` keeps off the machine (status shows `blocked-by-policy`).
    pub fn blocked_package_names(&self) -> BTreeSet<&str> {
        self.blocked_packages
            .iter()
            .map(|b| b.package.as_str())
            .collect()
    }

    /// The items the user can open with `v`, numbered from 1 in this order: everything new,
    /// changed or blocked.
    pub fn viewable(&self) -> Vec<&ReviewItem> {
        self.items
            .iter()
            .filter(|i| i.blocked || i.change != Change::Unchanged)
            .collect()
    }

    /// The record to store once the user accepted this review (and the add or pull went
    /// through): everything that can run, at this revision.
    pub fn accepted_record(&self, previous: Option<&ReviewRecord>) -> ReviewRecord {
        let accepted = self
            .items
            .iter()
            .filter(|i| !i.blocked)
            .map(|i| {
                (
                    i.item.key.clone(),
                    RecordedItem {
                        package: i.item.package.clone(),
                        kind: i.item.kind.word().to_string(),
                        path: i.item.path.clone(),
                        lines: i.item.lines,
                        sha256: i.item.sha256.clone(),
                    },
                )
            })
            .collect();
        ReviewRecord::accepted(previous, &self.source, &self.rev, &self.packages, accepted)
    }

    /// The text `v` shows for an item: the whole script when it is new, the diff from the
    /// reviewed version when it changed.
    pub fn view_text(&self, item: &ReviewItem) -> String {
        let it = &item.item;
        let mut s = format!(
            "# {}  ({}, {}, {} line{})\n",
            vis(&it.path),
            it.kind.word(),
            vis(&it.label),
            it.lines,
            if it.lines == 1 { "" } else { "s" }
        );
        match (&item.change, &item.diff) {
            (Change::Changed, Some(d)) => {
                s.push_str(&format!(
                    "# changed since {}; the diff:\n\n",
                    self.previous_rev
                        .as_deref()
                        .map(short)
                        .unwrap_or("the last review")
                ));
                s.push_str(&diff::render(d));
            }
            (Change::Changed, None) => {
                s.push_str("# changed, but the reviewed version is not available to diff; the whole text:\n\n");
                s.push_str(&it.text);
            }
            _ => {
                s.push('\n');
                s.push_str(&it.text);
            }
        }
        if !s.ends_with('\n') {
            s.push('\n');
        }
        // The source wrote these bytes: a terminal must not act on them.
        dots_core::text::visible(&s).into_owned()
    }

    /// The review as presentation blocks: a summary headline, one row per piece of code
    /// (numbered for `v`), then a callout that scripts are not sandboxed.
    pub fn blocks(&self) -> Vec<Block> {
        let new = self
            .items
            .iter()
            .filter(|i| !i.blocked && i.change == Change::New)
            .count();
        let changed = self
            .items
            .iter()
            .filter(|i| !i.blocked && i.change == Change::Changed)
            .count();
        let unchanged = self
            .items
            .iter()
            .filter(|i| !i.blocked && i.change == Change::Unchanged)
            .count();
        let blocked = self.items.iter().filter(|i| i.blocked).count();
        let mut parts: Vec<String> = Vec::new();
        if new > 0 {
            parts.push(format!("{new} new"));
        }
        if changed > 0 {
            parts.push(format!("{changed} changed"));
        }
        if !self.removed.is_empty() {
            parts.push(format!("{} removed", self.removed.len()));
        }
        if blocked > 0 {
            parts.push(format!("{blocked} blocked by policy"));
        }
        let title = if parts.is_empty() {
            "Code that will run".to_string()
        } else {
            format!("Code that will run · {}", parts.join(" · "))
        };

        let mut table = Table::new()
            .column("kind", 3)
            .styled_column("file", 2, Style::Path)
            .column("lines", 1);
        let numbers: BTreeMap<&str, usize> = self
            .viewable()
            .iter()
            .enumerate()
            .map(|(n, i)| (i.item.key.as_str(), n + 1))
            .collect();
        for i in self
            .items
            .iter()
            .filter(|i| i.blocked || i.change != Change::Unchanged)
        {
            let lead = if i.blocked {
                dots_core::Lead::State(State::BlockedByPolicy)
            } else if i.change == Change::Changed {
                Marker::Change.into()
            } else {
                Marker::Add.into()
            };
            let n = numbers.get(i.item.key.as_str()).copied().unwrap_or(0);
            let lines = match (&i.previous, i.change) {
                (Some(p), Change::Changed) => format!("{} → {} lines", p.lines, i.item.lines),
                _ => format!(
                    "{} line{}",
                    i.item.lines,
                    if i.item.lines == 1 { "" } else { "s" }
                ),
            };
            let mut row = Row::named(
                lead,
                Cell::accent(vis(&format!("[{n}] {}", i.item.display_name()))),
            )
            .cell(Cell::muted(i.item.kind.word()))
            .cell(Cell::path(vis(&i.item.path)))
            .cell(Cell::new(lines, Style::Plain));
            if i.blocked {
                row = row.hint("`scripts = \"allow\"` on the upstream lets it run");
            }
            table.push(row);
        }
        for r in &self.removed {
            table.push(
                Row::named(Marker::Remove, Cell::muted(vis(&r.key)))
                    .cell(Cell::muted(vis(&r.item.kind)))
                    .cell(Cell::path(vis(&r.item.path)))
                    .cell(Cell::muted("removed")),
            );
        }

        let mut section = Section::new(&title);
        if !table.rows.is_empty() {
            section = section.block(Block::Table(table));
            // The table is cut to the width of the terminal; this is every name in full.
            let full: Vec<String> = self
                .items
                .iter()
                .filter(|i| i.blocked || i.change != Change::Unchanged)
                .map(|i| {
                    let n = numbers.get(i.item.key.as_str()).copied().unwrap_or(0);
                    format!(
                        "[{n}] {}  {}  {}  {}",
                        i.item.display_name(),
                        i.item.kind.word(),
                        i.item.path,
                        lines_word(i.item.lines)
                    )
                })
                .collect();
            section = section.block(Block::Code {
                title: Some("in full".to_string()),
                lines: full,
            });
        }
        let mut out = vec![Block::Section(section)];
        // Characters nobody can see, or that a terminal acts on, in what is to be read.
        let hidden: Vec<String> = self
            .items
            .iter()
            .filter(|i| i.blocked || i.change != Change::Unchanged)
            .flat_map(|i| {
                let n = numbers.get(i.item.key.as_str()).copied().unwrap_or(0);
                i.item
                    .hidden
                    .iter()
                    .map(move |h| format!("[{n}] {}: {}", i.item.display_name(), h.describe()))
            })
            .collect();
        if !hidden.is_empty() {
            out.push(Block::Callout(format!(
                "HIDDEN CHARACTERS, a reader cannot see them (open the file with `v`, they are shown escaped): {}",
                hidden.join("; ")
            )));
        }
        if unchanged > 0 {
            out.push(Block::Collapsed {
                state: State::Ok,
                text: format!("{unchanged} unchanged, already reviewed"),
                aside: self
                    .previous_rev
                    .as_deref()
                    .map(|r| format!("at {}", short(r))),
            });
        }
        for u in &self.unread {
            out.push(Block::Callout(format!(
                "the plugin manifest of `{}` ({}) was not read: {}",
                vis(&u.package),
                vis(&u.provider),
                vis(&u.reason)
            )));
        }
        if self.needs_confirmation() {
            out.push(Block::Callout(
                "scripts, hooks and checks run as you and are not sandboxed".to_string(),
            ));
        }
        if self.to_confirm().any(|i| {
            matches!(
                i.item.kind,
                crate::items::CodeKind::AgentConfig | crate::items::CodeKind::Plugin
            )
        }) {
            out.push(Block::Callout(
                "agent files and plugins change what your coding agents are told and may do"
                    .to_string(),
            ));
        }
        if self.items.is_empty() && self.removed.is_empty() {
            out.clear();
            out.push(Block::Headline {
                tone: Tone::Ok,
                text: "No scripts, hooks, checks or agent files to review".to_string(),
            });
        }
        out
    }

    /// The `review` object of `--json` (`dots_core::commands::review_schema`).
    pub fn to_json(&self) -> Value {
        const MAX_TEXT: usize = 256 * 1024;
        let items: Vec<Value> = self
            .items
            .iter()
            .map(|i| {
                let carries_text = !i.blocked && i.change != Change::Unchanged;
                let (text, truncated) = if carries_text {
                    if i.item.text.len() > MAX_TEXT {
                        (
                            Value::String(i.item.text.chars().take(MAX_TEXT).collect()),
                            true,
                        )
                    } else {
                        (Value::String(i.item.text.clone()), false)
                    }
                } else {
                    (Value::Null, false)
                };
                json!({
                    "key": i.item.key,
                    "kind": i.item.kind.word(),
                    "package": i.item.package,
                    "used_by": i.item.used_by,
                    "path": i.item.path,
                    "label": i.item.label,
                    "origin": i.item.origin.word(),
                    "lines": i.item.lines,
                    "sha256": i.item.sha256,
                    "change": i.change.word(),
                    "blocked": i.blocked,
                    "previous": i.previous.as_ref().map(|p| json!({ "lines": p.lines, "sha256": p.sha256 })),
                    "diff": i.diff.as_ref().map(|d| d.iter().map(|l| json!({
                        "tag": l.tag.to_string(),
                        "text": l.text,
                    })).collect::<Vec<_>>()),
                    "text": text,
                    "truncated": truncated,
                    "hidden": i.item.hidden.iter().map(|h| json!({
                        "place": h.place, "line": h.line, "count": h.count, "chars": h.chars,
                    })).collect::<Vec<_>>(),
                })
            })
            .collect();
        let count = |c: Change| {
            self.items
                .iter()
                .filter(|i| !i.blocked && i.change == c)
                .count()
        };
        json!({
            "source": self.source,
            "rev": self.rev,
            "previous_rev": self.previous_rev,
            "policy": { "trust": self.policy.trust.word(), "scripts": self.policy.scripts.word() },
            "packages": self.packages,
            "complete": self.is_complete(),
            "needs_confirmation": self.needs_confirmation(),
            "summary": {
                "new": count(Change::New),
                "changed": count(Change::Changed),
                "unchanged": count(Change::Unchanged),
                "removed": self.removed.len(),
                "blocked": self.items.iter().filter(|i| i.blocked).count(),
                "lines": self.to_confirm().map(|i| i.item.lines).sum::<usize>(),
            },
            "items": items,
            "removed": self.removed.iter().map(|r| json!({
                "key": r.key,
                "kind": r.item.kind,
                "package": r.item.package,
                "path": r.item.path,
                "lines": r.item.lines,
                "sha256": r.item.sha256,
            })).collect::<Vec<_>>(),
            "blocked_packages": self.blocked_packages.iter().map(|b| json!({
                "package": b.package,
                "because": b.because,
            })).collect::<Vec<_>>(),
            "unread_plugins": self.unread.iter().map(|u| json!({
                "package": u.package,
                "provider": u.provider,
                "reason": u.reason,
            })).collect::<Vec<_>>(),
        })
    }
}

/// Text from the source, safe to print.
fn vis(text: &str) -> String {
    dots_core::text::visible_line(text).into_owned()
}

fn lines_word(n: usize) -> String {
    format!("{n} line{}", if n == 1 { "" } else { "s" })
}

impl CodeItem {
    /// `fd hooks.post_install`, or `go providers.go.install` for a shared provider.
    pub fn display_name(&self) -> String {
        match &self.package {
            Some(p) => format!("{p} {}", self.label),
            None => self.label.clone(),
        }
    }
}
