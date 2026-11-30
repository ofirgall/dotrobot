//! Todo: manual actions grouped by package, pending first; an action's markdown in the preview.

use serde_json::Value;

use super::{Ctx, Data, Panel, argv, failed, loading};
use crate::keymap::Action;
use crate::model::{Body, BodyKind, Line, Pane, Row, RowAction, Section, Span};
use crate::nav::{Node, ViewId};
use crate::theme::Tok;
use crate::util::{arr, num, opt, plural, s, scalar};

pub struct Todo;

fn todo_argv() -> Vec<String> {
    argv(&["todo"])
}

fn show_argv(id: &str) -> Vec<String> {
    argv(&["todo", "show", id])
}

/// `Space` ticks a pending action off and a closed one back on; `s` skips.
fn actions(id: &str, status: &str) -> Vec<RowAction> {
    let mut v = Vec::new();
    if status == "pending" {
        v.push(RowAction::new(
            Some(Action::Tick),
            "Mark done",
            &["todo", "done", id],
        ));
        v.push(RowAction::new(
            Some(Action::Skip),
            "Skip",
            &["todo", "skip", id],
        ));
    } else {
        v.push(RowAction::new(
            Some(Action::Tick),
            "Mark pending again",
            &["todo", "reopen", id],
        ));
    }
    v.push(check());
    v
}

fn check() -> RowAction {
    RowAction::new(
        Some(Action::Check),
        "Run the self-checks",
        &["todo", "check"],
    )
}

impl Panel for Todo {
    fn view(&self) -> ViewId {
        ViewId::Todo
    }

    fn owns(&self, node: &Node) -> bool {
        matches!(node, Node::View(ViewId::Todo) | Node::Todo(_))
    }

    fn queries(&self, node: &Node) -> Vec<Vec<String>> {
        match node {
            Node::Todo(id) => vec![todo_argv(), show_argv(id)],
            _ => vec![todo_argv()],
        }
    }

    fn pane(&self, node: &Node, cx: &Ctx) -> Pane {
        match node {
            Node::Todo(id) => detail(id, cx),
            _ => list(cx),
        }
    }

    fn attention(&self, cx: &Ctx) -> usize {
        match cx.data(&todo_argv()) {
            Data::Ready(d, _) => num(d, "pending") as usize,
            _ => 0,
        }
    }
}

fn badges(a: &Value) -> String {
    arr(a, "requires")
        .iter()
        .map(|r| format!("needs {}", scalar(r)))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The group key of the closed todos (see [`Ctx::expanded`]).
pub const CLOSED: &str = "todo:closed";

fn list(cx: &Ctx) -> Pane {
    let data = match cx.data(&todo_argv()) {
        Data::Loading => return loading("Todo", "the manual actions"),
        Data::Failed(lines, _) => return failed("Todo", lines),
        Data::Ready(d, _) => d,
    };
    let all = arr(data, "actions");
    let pending: Vec<&Value> = all.iter().filter(|a| s(a, "status") == "pending").collect();
    let closed: Vec<&Value> = all.iter().filter(|a| s(a, "status") != "pending").collect();
    let mut pane = Pane::new("Todo");
    pane.headline.push(if pending.is_empty() {
        Line::new(vec![Span::new("Nothing left to do", Tok::Ok)])
    } else {
        Line::new(vec![Span::new(
            format!(
                "{} left",
                plural(pending.len(), "manual step", "manual steps")
            ),
            Tok::Warn,
        )])
    });
    // Pending, grouped by package (in the order the report lists them).
    let mut packages: Vec<&str> = pending.iter().map(|a| s(a, "package")).collect();
    packages.dedup();
    for p in packages {
        let mut sec = Section::new(p);
        for a in pending.iter().filter(|a| s(a, "package") == p) {
            sec.push(row(a, cx));
        }
        pane.push_section(sec);
    }
    // Closed ones, collapsed behind one row; the ones closed in this session stay in view so
    // the highlight can follow them.
    if !closed.is_empty() {
        let open = cx.expanded.contains(CLOSED);
        let mut done = Section::new("Closed");
        let (sym, verb) = if open {
            (if cx.ascii { "v" } else { "▾" }, "hide")
        } else {
            (if cx.ascii { ">" } else { "▸" }, "show")
        };
        done.push(
            Row::new(
                CLOSED,
                vec![
                    Span::muted(sym),
                    Span::plain(format!(
                        "{} done, skipped or closed automatically",
                        closed.len()
                    )),
                    Span::hint(format!("Enter to {verb}")),
                ],
            )
            .toggle(CLOSED),
        );
        for a in closed {
            if open || cx.touched.contains(s(a, "id")) {
                done.push(row(a, cx).dim());
            }
        }
        pane.push_section(done);
    }
    pane.actions.push(check());
    pane
}

fn row(a: &Value, cx: &Ctx) -> Row {
    let id = s(a, "id");
    let mut r = Row::new(
        id,
        vec![
            cx.state_word(s(a, "status")),
            Span::plain(s(a, "title")),
            Span::new(badges(a), Tok::Warn),
        ],
    )
    .target(Node::Todo(id.to_string()));
    for act in actions(id, s(a, "status")) {
        r = r.action(act);
    }
    r
}

/// The program that opens a link with the desktop's default handler.
fn opener() -> &'static str {
    if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    }
}

/// Links in a todo: its `open` field (a string or a list) and the URLs in its markdown, in
/// order, without repeats.
pub fn links(todo: &Value, body: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |u: &str| {
        let u = u.trim().trim_end_matches(['.', ',', ';', ':']);
        if !u.is_empty() && !out.iter().any(|x| x == u) {
            out.push(u.to_string());
        }
    };
    match todo.get("open") {
        Some(Value::String(u)) => add(u),
        Some(Value::Array(us)) => us.iter().filter_map(Value::as_str).for_each(&mut add),
        _ => {}
    }
    for word in body.split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '`')) {
        // `[text](url)` leaves `(url)` or `text](url)` in a word.
        let w = match word.find("](") {
            Some(i) => &word[i + 2..],
            None => word.trim_start_matches('('),
        };
        let w = w.split(')').next().unwrap_or(w);
        let scheme = w.split(':').next().unwrap_or("");
        let ok = w.contains(':')
            && (matches!(scheme, "http" | "https")
                || scheme.starts_with("x-apple")
                || scheme == "file");
        if ok {
            add(w);
        }
    }
    out
}

fn detail(id: &str, cx: &Ctx) -> Pane {
    // The list has everything but the body; draw that at once.
    let listed = match cx.data(&todo_argv()) {
        Data::Ready(d, _) => arr(d, "actions").iter().find(|a| s(a, "id") == id).cloned(),
        _ => None,
    };
    let shown = match cx.data(&show_argv(id)) {
        Data::Ready(d, _) => Some(d.clone()),
        Data::Failed(lines, _) if listed.is_none() => return failed(id, lines),
        _ => None,
    };
    let Some(a) = shown.clone().or(listed) else {
        return loading(id, &format!("`todo show {id}`"));
    };
    let mut pane = Pane::new(id);
    pane.headline
        .push(Line::new(vec![Span::plain(s(&a, "title")).bold()]));
    let mut meta = vec![
        cx.state_word(s(&a, "status")),
        Span::muted(format!("  {}", s(&a, "package"))),
    ];
    if let Some(at) = opt(&a, "at") {
        meta.push(Span::muted(format!(" · {}", cx.ago(at))));
    }
    let b = badges(&a);
    if !b.is_empty() {
        meta.push(Span::new(format!("  {b}"), Tok::Warn));
    }
    pane.headline.push(Line::new(meta));
    if let Some(note) = opt(&a, "note") {
        pane.headline.push(Line::muted(format!("Note: {note}")));
    }
    pane.headline.push(Line::blank());
    pane.actions = actions(id, s(&a, "status"));
    let body = shown
        .as_ref()
        .and_then(|d| opt(d, "body"))
        .or(opt(&a, "body"));
    match body {
        Some(body) => {
            pane.body = Some(Body {
                kind: BodyKind::Markdown,
                key: format!(
                    "todo:{id}:{}",
                    a.get("revision").map(scalar).unwrap_or_default()
                ),
                text: body.to_string(),
                lines: crate::markdown::render(body, cx.ascii),
            });
            for (n, u) in links(&a, body).into_iter().enumerate() {
                pane.actions.push(RowAction::detached(
                    Some(Action::OpenLink),
                    format!("Open {u}"),
                    vec![opener().to_string(), u],
                ));
                if n == 8 {
                    break;
                }
            }
        }
        None if shown.is_none() => pane.headline.push(Line::muted("Loading the steps…")),
        None => {}
    }
    pane
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn links_come_from_open_and_the_markdown() {
        let t = json!({ "open": "x-apple.systempreferences:com.apple.preference.security" });
        let body = "See [the docs](https://example.com/a), or <https://example.com/b>.\n\
                    Then https://example.com/a again, and `code` (https://example.com/c).";
        assert_eq!(
            links(&t, body),
            vec![
                "x-apple.systempreferences:com.apple.preference.security",
                "https://example.com/a",
                "https://example.com/b",
                "https://example.com/c",
            ]
        );
        assert!(links(&json!({}), "no links: here").is_empty());
    }
}
