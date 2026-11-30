//! History: runs from `dots log`, newest first, and each run's changes (failures first).

use serde_json::Value;

use super::{Ctx, Data, Panel, argv, failed, loading};
use crate::model::{Line, Pane, Row, RowAction, Section, Span};
use crate::nav::{Node, ViewId};
use crate::theme::Tok;
use crate::util::{arr, opt, plural, s};

pub struct History;

pub fn log_argv() -> Vec<String> {
    argv(&["log"])
}

/// A run: its id and its journal entries, in log order.
pub struct Run<'a> {
    pub id: String,
    pub entries: Vec<&'a Value>,
}

impl<'a> Run<'a> {
    pub fn failures(&self) -> Vec<&'a Value> {
        self.entries
            .iter()
            .copied()
            .filter(|e| {
                e.get("exit")
                    .and_then(Value::as_i64)
                    .is_some_and(|c| c != 0)
            })
            .collect()
    }
}

/// Journal entries grouped by run, in the order of the log (newest first).
pub fn runs(log: &Value) -> Vec<Run<'_>> {
    let mut out: Vec<Run> = Vec::new();
    for e in arr(log, "entries") {
        let Some(id) = opt(e, "run") else { continue };
        match out.iter_mut().find(|r| r.id == id) {
            Some(r) => r.entries.push(e),
            None => out.push(Run {
                id: id.to_string(),
                entries: vec![e],
            }),
        }
    }
    out
}

/// The most recent run and its failed steps, when it had any.
pub fn last_run_failures(log: &Value) -> Option<(String, Vec<&Value>)> {
    let runs = runs(log);
    let last = runs.first()?;
    let f = last.failures();
    (!f.is_empty()).then(|| (last.id.clone(), f))
}

fn undo(id: &str) -> RowAction {
    RowAction::new(None, "Undo this run", &["restore", id]).confirm()
}

impl Panel for History {
    fn view(&self) -> ViewId {
        ViewId::History
    }

    fn owns(&self, node: &Node) -> bool {
        matches!(node, Node::View(ViewId::History) | Node::Run(_))
    }

    fn queries(&self, _node: &Node) -> Vec<Vec<String>> {
        vec![log_argv()]
    }

    fn pane(&self, node: &Node, cx: &Ctx) -> Pane {
        let log = match cx.data(&log_argv()) {
            Data::Loading => return loading("History", "the history"),
            Data::Failed(lines, _) => return failed("History", lines),
            Data::Ready(d, _) => d,
        };
        match node {
            Node::Run(id) => run_pane(id, log, cx),
            _ => list(log, cx),
        }
    }

    fn attention(&self, cx: &Ctx) -> usize {
        match cx.data(&log_argv()) {
            Data::Ready(d, _) => last_run_failures(d).map_or(0, |(_, f)| f.len()),
            _ => 0,
        }
    }
}

fn list(log: &Value, cx: &Ctx) -> Pane {
    let runs = runs(log);
    let mut sec = Section::new("Runs").summary(vec![Span::muted(runs.len().to_string())]);
    for r in &runs {
        let first = r.entries.first().copied().unwrap_or(&Value::Null);
        let failures = r.failures().len();
        let mut pkgs: Vec<&str> = r.entries.iter().filter_map(|e| opt(e, "pkg")).collect();
        pkgs.dedup();
        let shown = pkgs.iter().take(3).copied().collect::<Vec<_>>().join(", ");
        let more = pkgs.len().saturating_sub(3);
        sec.push(
            Row::new(
                &r.id,
                vec![
                    Span::muted(cx.ago(s(first, "ts"))),
                    Span::plain(&r.id),
                    Span::plain(plural(r.entries.len(), "change", "changes")),
                    if failures > 0 {
                        Span::new(format!("{failures} failed"), Tok::Err)
                    } else {
                        Span::muted("")
                    },
                    Span::muted(if more > 0 {
                        format!("{shown} +{more}")
                    } else {
                        shown
                    }),
                ],
            )
            .target(Node::Run(r.id.clone()))
            .action(undo(&r.id)),
        );
    }
    Pane::new("History")
        .line(Line::plain(format!(
            "{} recorded on this machine",
            plural(runs.len(), "run", "runs")
        )))
        .section(sec)
}

fn run_pane(id: &str, log: &Value, cx: &Ctx) -> Pane {
    let runs = runs(log);
    let Some(run) = runs.iter().find(|r| r.id == id) else {
        return Pane::text(
            id,
            vec![Line::muted("This run is not in the log any more.")],
        );
    };
    let first = run.entries.first().copied().unwrap_or(&Value::Null);
    let failures = run.failures();
    let mut pane = Pane::new(id);
    pane.headline.push(Line::new(vec![
        Span::plain(id).bold(),
        Span::muted(format!(
            "  {} · {}",
            cx.ago(s(first, "ts")),
            opt(first, "rev").map_or(String::new(), |r| format!("at {r}"))
        )),
    ]));
    pane.headline.push(if failures.is_empty() {
        Line::new(vec![Span::new(
            plural(run.entries.len(), "change", "changes"),
            Tok::Ok,
        )])
    } else {
        Line::new(vec![
            Span::plain(plural(run.entries.len(), "change", "changes")),
            Span::plain(", "),
            Span::new(format!("{} failed", failures.len()), Tok::Err),
        ])
    });
    let row = |n: usize, e: &Value, failed: bool| {
        let mut r = Row::new(
            format!("{n}"),
            vec![
                if failed {
                    cx.state(dots_core::State::Failed)
                } else {
                    cx.state(dots_core::State::Ok)
                },
                Span::plain(s(e, "op")),
                Span::accent(s(e, "pkg")),
                Span::muted(s(e, "to")),
            ],
        );
        if let Some(p) = opt(e, "pkg") {
            r = r.target(Node::Package(p.to_string()));
        }
        r
    };
    let mut fsec = Section::new("Failed");
    let mut csec = Section::new("Changes");
    for (n, e) in run.entries.iter().enumerate() {
        let failed = e
            .get("exit")
            .and_then(Value::as_i64)
            .is_some_and(|c| c != 0);
        if failed {
            fsec.push(row(n, e, true));
        } else {
            csec.push(row(n, e, false));
        }
    }
    pane.push_section(fsec);
    pane.push_section(csec);
    pane.actions.push(undo(id));
    pane
}
