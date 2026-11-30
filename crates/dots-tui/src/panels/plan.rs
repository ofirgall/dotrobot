//! The plan shown before `a`/`u` hand the terminal to `dots apply` or `dots upgrade`: what
//! `plan --json` (or `upgrade --dry-run --json`) reports, as a readable list.

use dots_core::Report;
use serde_json::Value;

use super::{Ctx, error_lines, sentence};
use crate::model::{Line, Span};
use crate::theme::{Tok, arrow, callout};
use crate::util::{arr, num, opt, plural, s};

fn heading(text: &str, n: usize) -> Line {
    Line::new(vec![
        Span::plain(text).bold(),
        Span::muted(format!("  {n}")),
    ])
}

/// `+ install  ripgrep  brew  14.1.0`, aligned by padding.
fn row(cells: Vec<Span>, widths: &[usize]) -> Line {
    let mut spans = vec![Span::plain("  ")];
    let n = cells.len();
    for (i, mut c) in cells.into_iter().enumerate() {
        if i + 1 < n {
            let pad = widths
                .get(i)
                .copied()
                .unwrap_or(0)
                .saturating_sub(c.width());
            c.text.push_str(&" ".repeat(pad + 2));
        }
        spans.push(c);
    }
    Line::new(spans)
}

fn table(rows: Vec<Vec<Span>>) -> Vec<Line> {
    let n = rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut ws = vec![0; n];
    for r in &rows {
        for (i, c) in r.iter().enumerate() {
            ws[i] = ws[i].max(c.width());
        }
    }
    rows.into_iter().map(|r| row(r, &ws)).collect()
}

fn marker(action: &str) -> (&'static str, Tok) {
    match action {
        "install" | "create" | "set" | "start" | "link" | "copy" => ("+", Tok::Ok),
        "remove" | "delete" | "stop" => ("-", Tok::Err),
        _ => ("~", Tok::Warn),
    }
}

/// The plan as lines. `fallback` says the plan stands in for an upgrade's dry run.
pub fn lines(report: &Report, cx: &Ctx, fallback_for_upgrade: bool) -> Vec<Line> {
    let d = &report.data;
    let mut out = Vec::new();
    if !report.errors.is_empty() {
        out.extend(error_lines(report, cx.ascii));
        return out;
    }
    let steps = arr(d, "steps");
    let files = arr(d, "files");
    let settings = arr(d, "settings");
    let services = arr(d, "services");
    let hooks = arr(d, "hooks");
    let shims = arr(d, "shims");
    let lock = arr(d, "lock");
    let manual = d.get("manual").map_or(0, |m| num(m, "count") as usize);
    let changes = steps.len() + files.len() + settings.len() + services.len() + shims.len();
    let head = match &report.headline {
        Some(h) => h.clone(),
        None if changes == 0 => "Nothing to change".to_string(),
        None => {
            let mut parts = Vec::new();
            if !steps.is_empty() {
                parts.push(plural(steps.len(), "package step", "package steps"));
            }
            if !files.is_empty() {
                parts.push(plural(files.len(), "file change", "file changes"));
            }
            if !settings.is_empty() {
                parts.push(plural(settings.len(), "setting", "settings"));
            }
            if !services.is_empty() {
                parts.push(plural(services.len(), "service", "services"));
            }
            if !shims.is_empty() {
                parts.push(plural(shims.len(), "shim", "shims"));
            }
            format!("Plan: {}", parts.join(", "))
        }
    };
    out.push(Line::new(vec![Span::plain(head).bold()]));
    if fallback_for_upgrade {
        out.push(Line::muted(
            "`dots upgrade` has no dry run yet: this is the plan of what applying does, and the upgrade also moves the packages to their latest versions.",
        ));
    }
    for w in &report.warnings {
        out.push(Line::new(vec![
            Span::new(format!("{} ", callout(cx.ascii)), Tok::Warn),
            Span::plain(sentence(&w.message)),
        ]));
    }
    let sudo = steps
        .iter()
        .any(|st| st.get("needs_root").and_then(Value::as_bool) == Some(true));
    if sudo {
        out.push(Line::new(vec![Span::new(
            format!(
                "{} Some steps need your password (sudo).",
                callout(cx.ascii)
            ),
            Tok::Warn,
        )]));
    }
    if !steps.is_empty() {
        out.push(Line::blank());
        out.push(heading("Packages", steps.len()));
        let rows = steps
            .iter()
            .map(|st| {
                let action = s(st, "action");
                let (m, tok) = marker(action);
                let version = match (opt(st, "from"), opt(st, "to")) {
                    (Some(f), Some(t)) => format!("{f} {} {t}", arrow(cx.ascii)),
                    (None, Some(t)) => t.to_string(),
                    (Some(f), None) => format!("{f} {} latest", arrow(cx.ascii)),
                    (None, None) => String::new(),
                };
                let mut cells = vec![
                    Span::new(format!("{m} {action}"), tok),
                    Span::accent(s(st, "package")),
                    Span::muted(s(st, "provider")),
                    Span::plain(version),
                ];
                if let Some(n) = opt(st, "note") {
                    cells.push(Span::muted(n));
                }
                cells
            })
            .collect();
        out.extend(table(rows));
    }
    if !files.is_empty() {
        out.push(Line::blank());
        out.push(heading("Files", files.len()));
        let rows = files
            .iter()
            .map(|f| {
                let kind = s(f, "kind");
                let (m, tok) = marker(kind);
                vec![
                    Span::new(format!("{m} {kind}"), tok),
                    Span::plain(s(f, "dst")),
                    Span::accent(s(f, "package")),
                    Span::muted(s(f, "detail")),
                ]
            })
            .collect();
        out.extend(table(rows));
    }
    if !settings.is_empty() {
        out.push(Line::blank());
        out.push(heading("Settings", settings.len()));
        let rows = settings
            .iter()
            .map(|st| {
                let action = s(st, "action");
                let (m, tok) = marker(action);
                vec![
                    Span::new(format!("{m} {action}"), tok),
                    Span::plain(s(st, "label")),
                    Span::accent(s(st, "package")),
                    Span::muted(s(st, "detail")),
                ]
            })
            .collect();
        out.extend(table(rows));
    }
    if !services.is_empty() {
        out.push(Line::blank());
        out.push(heading("Services", services.len()));
        let rows = services
            .iter()
            .map(|sv| {
                let action = s(sv, "action");
                let (m, tok) = marker(action);
                vec![
                    Span::new(format!("{m} {action}"), tok),
                    Span::plain(s(sv, "name")),
                    Span::accent(s(sv, "package")),
                    Span::muted(s(sv, "detail")),
                ]
            })
            .collect();
        out.extend(table(rows));
    }
    if !shims.is_empty() {
        out.push(Line::blank());
        out.push(heading("Shims", shims.len()));
        let rows = shims
            .iter()
            .map(|sh| {
                let action = s(sh, "action");
                let (m, tok) = marker(action);
                vec![
                    Span::new(format!("{m} {action}"), tok),
                    Span::plain(s(sh, "name")),
                    Span::accent(s(sh, "package")),
                ]
            })
            .collect();
        out.extend(table(rows));
    }
    if !hooks.is_empty() {
        out.push(Line::blank());
        out.push(heading("Hooks that run", hooks.len()));
        let rows = hooks
            .iter()
            .map(|h| {
                vec![
                    Span::muted(s(h, "event").replace('_', " ")),
                    Span::accent(s(h, "package")),
                    Span::hint(s(h, "command")),
                ]
            })
            .collect();
        out.extend(table(rows));
    }
    let rewrites: Vec<&Value> = lock
        .iter()
        .filter(|l| l.get("rewrite").and_then(Value::as_bool) == Some(true))
        .collect();
    if !rewrites.is_empty() {
        out.push(Line::blank());
        out.push(heading("dots.lock updates", rewrites.len()));
        let rows = rewrites
            .iter()
            .map(|l| {
                vec![
                    Span::accent(s(l, "package")),
                    Span::muted(s(l, "provider")),
                    Span::plain(format!(
                        "{} {} {}",
                        opt(l, "from").unwrap_or("-"),
                        arrow(cx.ascii),
                        opt(l, "to").unwrap_or("latest")
                    )),
                ]
            })
            .collect();
        out.extend(table(rows));
    }
    if manual > 0 {
        out.push(Line::blank());
        out.push(Line::new(vec![
            Span::new(
                format!(
                    "{} ",
                    crate::theme::state_symbol(dots_core::State::Pending, cx.ascii)
                ),
                Tok::Warn,
            ),
            Span::plain(format!(
                "{} left afterwards (see Todo)",
                plural(manual, "manual step", "manual steps")
            )),
        ]));
    }
    out
}
