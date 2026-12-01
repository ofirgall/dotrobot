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

/// One line's worth of a run: from `runs` in `dots log --json`, or worked out from its
/// entries when this dots does not report runs.
pub struct Summary {
    pub id: String,
    pub ts: String,
    pub command: Option<String>,
    pub changes: usize,
    pub failures: usize,
    pub rev: Option<String>,
}

pub fn summaries(log: &Value) -> Vec<Summary> {
    if let Some(rs) = log.get("runs").and_then(Value::as_array) {
        return rs
            .iter()
            .map(|r| Summary {
                id: s(r, "run").to_string(),
                ts: s(r, "ts").to_string(),
                command: opt(r, "command").map(str::to_string),
                changes: r.get("changes").and_then(Value::as_u64).unwrap_or(0) as usize,
                failures: r.get("failures").and_then(Value::as_u64).unwrap_or(0) as usize,
                rev: opt(r, "rev").map(str::to_string),
            })
            .collect();
    }
    runs(log)
        .iter()
        .map(|r| {
            let first = r
                .entries
                .iter()
                .min_by_key(|e| s(e, "ts"))
                .copied()
                .unwrap_or(&Value::Null);
            Summary {
                id: r.id.clone(),
                ts: s(first, "ts").to_string(),
                command: None,
                changes: r.entries.len(),
                failures: r.failures().len(),
                rev: r
                    .entries
                    .iter()
                    .find_map(|e| opt(e, "rev"))
                    .map(str::to_string),
            }
        })
        .collect()
}

/// `Nov 29 14:02 · 20m ago`.
fn when(ts: &str, cx: &Ctx) -> String {
    match crate::util::parse_time(ts) {
        Some(t) => format!(
            "{} · {}",
            crate::util::format_local(t, cx.utc_offset, cx.now),
            crate::util::ago(t, cx.now)
        ),
        None => ts.to_string(),
    }
}

/// `20m ago` (the narrow form of [`when`]).
fn ago(ts: &str, cx: &Ctx) -> String {
    crate::util::parse_time(ts).map_or_else(|| ts.to_string(), |t| crate::util::ago(t, cx.now))
}

/// Journal ops that only `apply` (and `upgrade`) record.
fn is_apply_op(op: &str) -> bool {
    matches!(
        op,
        "install"
            | "upgrade"
            | "uninstall"
            | "link"
            | "unlink"
            | "copy"
            | "render"
            | "dir"
            | "env"
            | "inject"
            | "terminfo"
            | "reverse"
            | "setting-set"
            | "setting_set"
    ) || op.starts_with("hook")
        || op.starts_with("service")
}

/// What to call a run whose command was not recorded (journals before `runs[].command`):
/// `apply (older run)` when every change is one apply makes, `adopt (older run)` when it only
/// adopted, else `run`.
pub fn unrecorded_label(run: Option<&Run>) -> String {
    let ops: Vec<&str> = run
        .map(|r| r.entries.iter().map(|e| s(e, "op")).collect())
        .unwrap_or_default();
    if !ops.is_empty() && ops.iter().all(|o| is_apply_op(o)) {
        "apply (older run)".into()
    } else if !ops.is_empty() && ops.iter().all(|o| *o == "adopt") {
        "adopt (older run)".into()
    } else {
        "run".into()
    }
}

/// `5 changes · 2 failed`.
fn outcome(changes: usize, failures: usize) -> Vec<Span> {
    let mut v = vec![Span::plain(plural(changes, "change", "changes"))];
    if failures > 0 {
        v.push(Span::muted(" · "));
        v.push(Span::new(format!("{failures} failed"), Tok::Err));
    }
    v
}

fn list(log: &Value, cx: &Ctx) -> Pane {
    let sums = summaries(log);
    let grouped = runs(log);
    let mut sec = Section::new("Runs").summary(vec![Span::muted(sums.len().to_string())]);
    for r in &sums {
        let run = grouped.iter().find(|g| g.id == r.id);
        let mut cells = vec![
            if r.failures > 0 {
                Span::new(
                    crate::theme::state_symbol(dots_core::State::Failed, cx.ascii),
                    Tok::Err,
                )
            } else {
                Span::muted(" ")
            },
            // Narrow: the relative time alone.
            Span::muted(when(&r.ts, cx)).or_short(ago(&r.ts, cx)),
            match &r.command {
                Some(c) => Span::plain(c.clone()),
                None => {
                    let label = unrecorded_label(run);
                    // Narrow: the command word alone (`apply`).
                    let word = label.split(' ').next().unwrap_or_default().to_string();
                    Span::muted(label).or_short(word)
                }
            },
        ];
        let out = outcome(r.changes, r.failures);
        cells.push(Span::new(
            out.iter().map(|s| s.text.as_str()).collect::<String>(),
            if r.failures > 0 { Tok::Err } else { Tok::Text },
        ));
        sec.push(
            Row::new(&r.id, cells)
                .target(Node::Run(r.id.clone()))
                .action(undo(&r.id)),
        );
    }
    let failed = sums.iter().filter(|r| r.failures > 0).count();
    let mut head = vec![Span::plain(format!(
        "{} recorded on this machine",
        plural(sums.len(), "run", "runs")
    ))];
    if failed > 0 {
        head.push(Span::muted(" · "));
        head.push(Span::new(
            format!("{} with failures", plural(failed, "run", "runs")),
            Tok::Err,
        ));
    }
    Pane::new("History").line(Line::new(head)).section(sec)
}

fn run_pane(id: &str, log: &Value, cx: &Ctx) -> Pane {
    let grouped = runs(log);
    let sums = summaries(log);
    let run = grouped.iter().find(|r| r.id == id);
    let sum = sums.iter().find(|r| r.id == id);
    let (Some(run), Some(sum)) = (run, sum) else {
        return Pane::text(
            id,
            vec![Line::muted("This run is not in the log any more.")],
        );
    };
    let mut pane = Pane::new(id);
    let mut head = vec![
        Span::plain(
            sum.command
                .as_deref()
                .map_or_else(|| unrecorded_label(Some(run)), |c| format!("dots {c}")),
        )
        .bold(),
    ];
    head.push(Span::muted(format!("  {}", when(&sum.ts, cx))));
    pane.headline.push(Line::new(head));
    let mut meta = outcome(sum.changes, sum.failures);
    meta.push(Span::muted(format!("  ·  run {id}")));
    if let Some(r) = &sum.rev {
        meta.push(Span::muted(format!(" at {r}")));
    }
    pane.headline.push(Line::new(meta));
    let failures = run.failures();
    if !failures.is_empty() {
        pane.headline.push(Line::new(vec![
            Span::hint(format!("{} ", crate::theme::arrow(cx.ascii))),
            Span::hint("open a failed package to see why, or run `dots apply` again"),
        ]));
    }
    let row = |n: usize, e: &Value, failed: bool| {
        let version = match (opt(e, "from"), opt(e, "to")) {
            (Some(f), Some(t)) => format!("{f} {} {t}", crate::theme::arrow(cx.ascii)),
            (None, Some(t)) => t.to_string(),
            _ => String::new(),
        };
        let mut r = Row::new(
            format!("{n}"),
            vec![
                if failed {
                    cx.state(dots_core::State::Failed)
                } else {
                    cx.state(dots_core::State::Ok)
                },
                Span::accent(s(e, "pkg")),
                Span::plain(s(e, "op").replace(['_', '-'], " ")),
                Span::muted(version),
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
    if !fsec.rows.is_empty() {
        fsec.summary = vec![Span::new(fsec.rows.len().to_string(), Tok::Err)];
    }
    pane.push_section(fsec);
    pane.push_section(csec);
    pane.actions.push(undo(id));
    pane
}
