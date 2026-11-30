//! Files: managed files from `status --all`, those that need attention first.

use serde_json::Value;

use super::packages::items;
use super::{Ctx, Data, Panel, failed, loading, needs_attention, status_all, urgency};
use crate::keymap::Action;
use crate::model::{Line, Pane, Row, RowAction, Section, Span};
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
            Span::muted(s(i, "provider")),
            Span::accent(s(i, "package")),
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
            format!(
                "All {} are as dots wrote them",
                plural(all.len(), "file", "files")
            ),
            Tok::Ok,
        )])
    } else {
        Line::new(vec![Span::new(
            format!("{} need attention", plural(n, "file", "files")),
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
    pane
}
