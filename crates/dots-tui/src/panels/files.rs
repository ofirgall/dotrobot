//! Files: managed files from `status --all`, those that need attention first.

use serde_json::Value;

use super::packages::items;
use super::{
    Ctx, Data, Panel, argv, edit_action, failed, file_source, loading, needs_attention, show_argv,
    status_all, urgency,
};
use crate::keymap::Action;
use crate::model::{Body, BodyKind, Line, Pane, Row, RowAction, Section, Span};
use crate::nav::{Node, ViewId};
use crate::theme::{Tok, arrow};
use crate::util::{arr, plural, s, scalar};

pub struct Files;

fn actions(path: &str, pkg: &str, state: &str) -> Vec<RowAction> {
    let mut v = Vec::new();
    if state != "ok" {
        v.push(
            RowAction::new(
                Some(Action::Adopt),
                "Adopt the file's current content",
                &["adopt", path],
            )
            .confirm(),
        );
    }
    if !pkg.is_empty() {
        v.push(
            RowAction::new(
                Some(Action::Apply),
                "Put dots' version back",
                &["apply", pkg],
            )
            .terminal(),
        );
    }
    v
}

pub fn file_row(i: &Value, cx: &Ctx) -> Row {
    let name = s(i, "name");
    let mut r = Row::new(
        name,
        vec![
            cx.state_word(s(i, "state")),
            Span::plain(name),
            // The mode last: a long path squeezes the package, never the mode.
            Span::accent(s(i, "package")),
            Span::muted(s(i, "provider")),
        ],
    )
    .target(Node::File(name.to_string()));
    for a in actions(name, s(i, "package"), s(i, "state")) {
        r = r.action(a);
    }
    r
}

impl Panel for Files {
    fn view(&self) -> ViewId {
        ViewId::Files
    }

    fn owns(&self, node: &Node) -> bool {
        matches!(node, Node::View(ViewId::Files) | Node::File(_))
    }

    fn queries(&self, _node: &Node) -> Vec<Vec<String>> {
        vec![status_all()]
    }

    fn queries_after(&self, node: &Node, cx: &Ctx) -> Vec<Vec<String>> {
        // A file's details: its package's deep status (the difference) and definition.
        let Node::File(path) = node else {
            return Vec::new();
        };
        match cx.data(&status_all()) {
            Data::Ready(d, _) => match items(d, "files").find(|i| s(i, "name") == path) {
                Some(i) if !s(i, "package").is_empty() => {
                    let pkg = s(i, "package");
                    vec![argv(&["status", pkg]), show_argv(pkg)]
                }
                _ => Vec::new(),
            },
            _ => Vec::new(),
        }
    }

    fn pane(&self, node: &Node, cx: &Ctx) -> Pane {
        let d = match cx.data(&status_all()) {
            Data::Loading => return loading("Files", "the inventory"),
            Data::Failed(lines, _) => return failed("Files", lines),
            Data::Ready(d, _) => d,
        };
        match node {
            Node::File(path) => file(path, d, cx),
            _ => list(d, cx),
        }
    }

    fn attention(&self, cx: &Ctx) -> usize {
        match cx.data(&status_all()) {
            Data::Ready(d, _) => items(d, "files")
                .filter(|i| needs_attention(s(i, "state")))
                .count(),
            _ => 0,
        }
    }
}

fn list(d: &Value, cx: &Ctx) -> Pane {
    let mut all: Vec<&Value> = items(d, "files").collect();
    all.sort_by_key(|i| (urgency(s(i, "state")), s(i, "name")));
    let mut attention = Section::new("Needs attention");
    let mut ok = Section::new("Up to date");
    for i in &all {
        if needs_attention(s(i, "state")) {
            attention.push(file_row(i, cx));
        } else {
            ok.push(file_row(i, cx));
        }
    }
    let n = attention.rows.len();
    let headline = if n == 0 {
        Line::new(vec![Span::new(
            match all.len() {
                0 => "dots manages no files here".to_string(),
                1 => "The one managed file is as dots wrote it".to_string(),
                k => format!("All {k} files are as dots wrote them"),
            },
            Tok::Ok,
        )])
    } else {
        Line::new(vec![Span::new(
            format!("{} attention", plural(n, "file needs", "files need")),
            Tok::Warn,
        )])
    };
    ok.summary = vec![Span::muted(ok.rows.len().to_string())];
    Pane::new("Files")
        .line(headline)
        .section(attention)
        .section(ok)
}

fn file(path: &str, d: &Value, cx: &Ctx) -> Pane {
    let Some(i) = items(d, "files").find(|i| s(i, "name") == path) else {
        return Pane::text(
            path,
            vec![Line::muted("dots does not manage this file any more.")],
        );
    };
    let pkg = s(i, "package");
    let mut pane = Pane::new(path);
    pane.headline
        .push(Line::new(vec![Span::plain(path).bold()]));
    let mut state = vec![cx.state_word(s(i, "state"))];
    if !s(i, "detail").is_empty() {
        state.push(Span::muted(format!("  {}", s(i, "detail"))));
    }
    pane.headline.push(Line::new(state));
    for h in arr(i, "hints") {
        pane.headline.push(Line::new(vec![
            Span::hint(format!("{} ", arrow(cx.ascii))),
            Span::hint(scalar(h)),
        ]));
    }
    let mut sec = Section::new("Managed by");
    sec.push(
        Row::new("package", vec![Span::muted("package"), Span::accent(pkg)])
            .target(Node::Package(pkg.to_string())),
    );
    sec.push(Row::new(
        "mode",
        vec![Span::muted("mode"), Span::plain(s(i, "provider"))],
    ));
    pane.push_section(sec);
    pane.actions = actions(path, pkg, s(i, "state"));

    // How it differs, from the package's deep status.
    let deep = match cx.data(&argv(&["status", pkg])) {
        Data::Ready(d, _) => Some(d),
        _ => None,
    };
    let entry = deep.and_then(|d| arr(d, "files").iter().find(|f| s(f, "name") == path));
    match entry.and_then(|f| f.get("diff")).filter(|d| !d.is_null()) {
        Some(diff) => {
            let (text, lines) = diff_lines(diff);
            pane.headline.push(Line::blank());
            pane.headline.push(Line::new(vec![
                Span::plain(if s(diff, "kind") == "structural" {
                    "What differs, by key"
                } else {
                    "What differs"
                })
                .bold(),
                Span::muted("  - only on disk, + what dots would write"),
            ]));
            let mut h = std::collections::hash_map::DefaultHasher::new();
            std::hash::Hash::hash(&text, &mut h);
            pane.body = Some(Body {
                kind: BodyKind::Diff,
                key: format!("diff:{path}:{:x}", std::hash::Hasher::finish(&h)),
                text: text.clone(),
                lines,
            });
            pane.actions.push(
                RowAction::program(
                    Some(Action::Diff),
                    "Read the difference in the pager",
                    cx.pager.to_vec(),
                )
                .stdin(text),
            );
        }
        None if s(i, "state") != "ok" && deep.is_none() && !pkg.is_empty() => {
            pane.headline.push(Line::muted("Loading the difference…"));
        }
        _ => {}
    }
    if !pkg.is_empty()
        && let Some(rel) = file_source(cx, pkg, path)
        && let Some(a) = edit_action(cx, &rel, &format!("Edit the source ({rel})"))
    {
        pane.actions.push(a);
    }
    pane
}

/// The difference as text (for an external previewer or the pager) and as styled lines.
fn diff_lines(diff: &Value) -> (String, Vec<Line>) {
    let mut text = String::new();
    let mut lines = Vec::new();
    for l in arr(diff, "lines") {
        let body = s(l, "text");
        let (mark, tok) = match s(l, "tag") {
            "+" => ("+", Tok::Ok),
            "-" => ("-", Tok::Err),
            "~" => ("~", Tok::Warn),
            _ => (" ", Tok::Muted),
        };
        text.push_str(&format!("{mark} {body}\n"));
        lines.push(Line::new(vec![Span::new(format!("{mark} {body}"), tok)]));
    }
    if lines.is_empty() {
        lines.push(Line::muted("No line-level difference to show."));
    }
    (text, lines)
}
