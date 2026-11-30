//! Overrides: what `dots override list` reports, per scope, marked stale or redundant from
//! `dots lint`. An override's details show each value before and after it (`override diff`)
//! and the file and line that set it (`show --effective`).

use dots_core::{Diagnostic, Report, State};
use serde_json::Value;

use super::{Ctx, Data, Panel, argv, failed, loading, sentence};
use crate::keymap::Action;
use crate::model::{Line, Pane, Row, RowAction, Section, Span};
use crate::nav::{Node, ViewId};
use crate::theme::{Tok, arrow, state_symbol};
use crate::util::{arr, plural, s, scalar};

pub struct Overrides;

fn list_argv() -> Vec<String> {
    argv(&["override", "list"])
}

fn lint_argv() -> Vec<String> {
    argv(&["lint"])
}

fn diff_argv(target: &str) -> Vec<String> {
    argv(&["override", "diff", target])
}

fn show_argv(target: &str) -> Vec<String> {
    argv(&["show", target, "--effective"])
}

/// An override's node key: `machine pkg:ghostty` (one file per target and scope).
fn node_key(scope: &str, target: &str) -> String {
    format!("{scope} {target}")
}

/// One override, as listed.
struct Item<'a> {
    scope: &'a str,
    target: &'a str,
    file: &'a str,
    keys: Vec<String>,
}

fn items(list: &Value) -> Vec<Item<'_>> {
    let mut v = Vec::new();
    for scope in arr(list, "scopes") {
        for o in arr(scope, "overrides") {
            v.push(Item {
                scope: s(scope, "scope"),
                target: s(o, "target"),
                file: s(o, "file"),
                keys: arr(o, "keys").iter().map(scalar).collect(),
            });
        }
    }
    v
}

/// What lint says about an override: its stale-override errors and redundant-override warnings,
/// matched by the file that sets it.
struct Findings<'a> {
    stale: Vec<&'a Diagnostic>,
    redundant: Vec<&'a Diagnostic>,
}

fn findings<'a>(lint: Option<&'a Report>, file: &str) -> Findings<'a> {
    let from_file = |d: &&Diagnostic| d.provenance.iter().any(|p| p.file.as_deref() == Some(file));
    match lint {
        None => Findings {
            stale: Vec::new(),
            redundant: Vec::new(),
        },
        Some(r) => Findings {
            stale: r
                .errors
                .iter()
                .filter(|d| d.code == "stale-override")
                .filter(from_file)
                .collect(),
            redundant: r
                .warnings
                .iter()
                .filter(|d| d.code == "redundant-override")
                .filter(from_file)
                .collect(),
        },
    }
}

/// The lint report, when lint ran (a repo that does not load has no lint findings to match).
fn lint_report<'a>(cx: &Ctx<'a>) -> Option<&'a Report> {
    match cx.data(&lint_argv()) {
        Data::Ready(_, r) => Some(r),
        _ => None,
    }
}

/// `≈ stale`, `= redundant` or `✓ ok`: symbol and word.
fn mark(f: &Findings, cx: &Ctx) -> Span {
    if !f.stale.is_empty() {
        Span::new(
            format!("{} stale", state_symbol(State::Stale, cx.ascii)),
            Tok::Err,
        )
    } else if !f.redundant.is_empty() {
        Span::new(
            format!("{} redundant", if cx.ascii { "=" } else { "≡" }),
            Tok::Warn,
        )
    } else {
        cx.state(State::Ok)
    }
}

/// `file:line` of a diagnostic, or the file alone.
fn location(d: &Diagnostic) -> Option<String> {
    d.provenance.iter().find_map(|p| {
        p.file.as_ref().map(|f| match p.line {
            Some(l) => format!("{f}:{l}"),
            None => f.clone(),
        })
    })
}

fn actions(target: &str, scope: &str) -> Vec<RowAction> {
    let mut edit = vec!["override", "edit", target];
    if scope == "machine" {
        edit.push("--machine");
    }
    vec![
        RowAction::new(Some(Action::Edit), "Edit the override", &edit).terminal(),
        RowAction::new(
            Some(Action::Diff),
            "Show its effect",
            &["override", "diff", target],
        ),
    ]
}

impl Panel for Overrides {
    fn view(&self) -> ViewId {
        ViewId::Overrides
    }

    fn owns(&self, node: &Node) -> bool {
        matches!(node, Node::View(ViewId::Overrides) | Node::Override(_))
    }

    fn queries(&self, node: &Node) -> Vec<Vec<String>> {
        let mut v = vec![list_argv(), lint_argv()];
        if let Node::Override(key) = node
            && let Some((_, target)) = key.split_once(' ')
        {
            v.push(diff_argv(target));
            v.push(show_argv(target));
        }
        v
    }

    fn pane(&self, node: &Node, cx: &Ctx) -> Pane {
        let d = match cx.data(&list_argv()) {
            Data::Loading => return loading("Overrides", "the overrides"),
            Data::Failed(lines, _) => return failed("Overrides", lines),
            Data::Ready(d, _) => d,
        };
        match node {
            Node::Override(key) => detail(key, d, cx),
            _ => list(d, cx),
        }
    }

    fn attention(&self, cx: &Ctx) -> usize {
        let Data::Ready(d, _) = cx.data(&list_argv()) else {
            return 0;
        };
        let lint = lint_report(cx);
        items(d)
            .iter()
            .filter(|i| {
                let f = findings(lint, i.file);
                !f.stale.is_empty() || !f.redundant.is_empty()
            })
            .count()
    }
}

fn list(d: &Value, cx: &Ctx) -> Pane {
    let lint = lint_report(cx);
    let all = items(d);
    let mut pane = Pane::new("Overrides");
    let mut stale = 0;
    let mut sections: Vec<(String, Section)> = Vec::new();
    for scope in arr(d, "scopes") {
        let name = s(scope, "scope");
        let title = match name {
            "repo" => format!("In the repo ({})", s(scope, "location")),
            "machine" => format!("On this machine ({})", s(scope, "location")),
            other => format!("{other} ({})", s(scope, "location")),
        };
        sections.push((name.to_string(), Section::new(title)));
    }
    for i in &all {
        let f = findings(lint, i.file);
        stale += usize::from(!f.stale.is_empty());
        let mut row = Row::new(
            node_key(i.scope, i.target),
            vec![
                mark(&f, cx),
                Span::accent(i.target),
                Span::muted(i.keys.join(", ")),
            ],
        )
        .target(Node::Override(node_key(i.scope, i.target)));
        for a in actions(i.target, i.scope) {
            row = row.action(a);
        }
        if let Some((_, sec)) = sections.iter_mut().find(|(n, _)| n == i.scope) {
            sec.push(row);
        }
    }
    let mut head = vec![Span::plain(if all.is_empty() {
        "No overrides".to_string()
    } else {
        plural(all.len(), "override", "overrides")
    })];
    if stale > 0 {
        head.push(Span::muted(" · "));
        head.push(Span::new(format!("{stale} stale"), Tok::Err));
    }
    pane.headline.push(Line::new(head));
    for (_, sec) in sections {
        pane.push_section(sec);
    }
    pane
}

fn detail(key: &str, d: &Value, cx: &Ctx) -> Pane {
    let all = items(d);
    let Some(i) = all.iter().find(|i| node_key(i.scope, i.target) == key) else {
        return Pane::text(
            key,
            vec![Line::muted("This override is not there any more.")],
        );
    };
    let f = findings(lint_report(cx), i.file);
    let mut pane = Pane::new(i.target);
    pane.headline.push(Line::new(vec![
        Span::accent(i.target).bold(),
        Span::muted(format!(
            "  {} override",
            if i.scope == "repo" { "repo" } else { "machine" }
        )),
    ]));
    pane.headline.push(Line::muted(i.file));

    // Stale: the lint message is the reason, with where and what to do.
    for diag in &f.stale {
        pane.headline.push(Line::blank());
        pane.headline.push(Line::new(vec![
            mark(&f, cx),
            Span::plain(format!("  {}", sentence(&diag.message))),
        ]));
        let mut detail = vec![diag.code.clone()];
        detail.extend(location(diag));
        pane.headline
            .push(Line::muted(format!("  {}", detail.join(" · "))));
        if !diag.hint.is_empty() {
            pane.headline.push(Line::new(vec![
                Span::hint(format!("  {} ", arrow(cx.ascii))),
                Span::hint(diag.hint.clone()),
            ]));
        }
    }

    // What it changes: before and after, and the line that sets it.
    let lines: Vec<&Value> = match cx.data(&show_argv(i.target)) {
        Data::Ready(sd, _) => arr(sd, "provenance")
            .iter()
            .filter(|p| s(p, "file") == i.file)
            .collect(),
        _ => Vec::new(),
    };
    let mut changes = Section::new("Changes");
    match cx.data(&diff_argv(i.target)) {
        Data::Ready(dd, _) => {
            for c in arr(dd, "changes") {
                // Only what this file sets (the other scope's override has its own entry).
                if !s(c, "source").ends_with(&format!("({})", i.file)) {
                    continue;
                }
                let path = s(c, "path");
                let value = |k: &str| match c.get(k) {
                    None | Some(Value::Null) => "(unset)".to_string(),
                    Some(v) => scalar(v),
                };
                let at = lines
                    .iter()
                    .find(|p| s(p, "path") == path)
                    .and_then(|p| p.get("line").and_then(Value::as_u64))
                    .map_or_else(|| i.file.to_string(), |l| format!("{}:{l}", i.file));
                let cells = vec![
                    Span::accent(path),
                    Span::muted(value("before")),
                    Span::muted(arrow(cx.ascii)),
                    Span::plain(value("after")),
                ];
                changes.push(Row::new(format!("change:{path}"), cells).preview(vec![
                    Line::new(vec![Span::plain(path).bold()]),
                    Line::new(vec![Span::muted("before  "), Span::plain(value("before"))]),
                    Line::new(vec![Span::muted("after   "), Span::accent(value("after"))]),
                    Line::blank(),
                    Line::muted(format!("set in {at}")),
                ]));
            }
        }
        Data::Failed(err, _) if f.stale.is_empty() => {
            pane.headline.push(Line::blank());
            pane.headline.extend(err);
        }
        _ => {}
    }
    // Redundant keys: they change nothing, so the diff does not list them.
    for diag in &f.redundant {
        let loc = location(diag).unwrap_or_default();
        changes.push(
            Row::new(
                format!("redundant:{loc}"),
                vec![
                    mark(&f, cx),
                    Span::plain(sentence(&diag.message)),
                    Span::muted(loc.clone()),
                ],
            )
            .preview(vec![
                Line::plain(sentence(&diag.message)),
                Line::muted(format!("redundant-override · {loc}")),
                Line::blank(),
                Line::new(vec![
                    Span::hint(format!("{} ", arrow(cx.ascii))),
                    Span::hint(diag.hint.clone()),
                ]),
            ]),
        );
    }
    if changes.rows.is_empty() && f.stale.is_empty() {
        changes = changes.line(Line::muted(format!(
            "Sets {} (no value differs from what it would be without it)",
            i.keys.join(", ")
        )));
    }
    pane.push_section(changes);
    pane.actions = actions(i.target, i.scope);
    pane
}
