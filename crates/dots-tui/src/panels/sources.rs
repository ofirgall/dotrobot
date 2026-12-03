//! Sources: `dots sources --json` (followed upstreams and copies with an origin), or a note while
//! that command is not implemented (design D9). A source opens to its imported items and what a
//! pull would stop on.

use serde_json::Value;

use super::{Ctx, Data, Panel, argv, failed, loading};
use crate::model::{Line, Pane, Row, Section, Span};
use crate::nav::{Node, ViewId};
use crate::theme::Tok;
use crate::util::{ago, arr, num, opt, parse_time, plural, s, short_version};

pub struct Sources;

pub fn sources_argv() -> Vec<String> {
    argv(&["sources"])
}

fn short(rev: &str) -> &str {
    &rev[..rev.len().min(7)]
}

/// `3 behind · 2 changed`, or why the source cannot be read.
fn status_spans(x: &Value) -> Vec<Span> {
    match opt(x, "state").unwrap_or("ok") {
        "ok" | "stale" => {}
        other => return vec![Span::new(other.replace('-', " "), Tok::Warn)],
    }
    let behind = num(x, "behind");
    // `stale`: the fetch failed and the figures come from the copy cached earlier.
    let stale = opt(x, "state") == Some("stale");
    let mut out = Vec::new();
    if behind == 0 && stale {
        out.push(Span::new("cached only", Tok::Warn));
    } else if behind == 0 {
        out.push(Span::muted("up to date"));
    } else {
        out.push(Span::new(format!("{behind} behind"), Tok::Warn));
        let changed = num(x, "changed");
        if changed > 0 {
            out.push(Span::muted(format!(" · {changed} changed")));
        }
    }
    if !arr(x, "pull_blockers").is_empty() {
        out.push(Span::new(" · pull would stop", Tok::Warn));
    }
    if stale && behind > 0 {
        out.push(Span::new(" · cached", Tok::Warn));
    }
    out
}

fn checked(x: &Value, cx: &Ctx) -> String {
    opt(x, "checked_at").and_then(parse_time).map_or_else(
        || "never fetched".to_string(),
        |t| format!("checked {}", ago(t, cx.now)),
    )
}

impl Panel for Sources {
    fn view(&self) -> ViewId {
        ViewId::Sources
    }

    fn owns(&self, node: &Node) -> bool {
        matches!(node, Node::View(ViewId::Sources) | Node::Source(_))
    }

    fn queries(&self, _node: &Node) -> Vec<Vec<String>> {
        vec![sources_argv()]
    }

    fn attention(&self, cx: &Ctx) -> usize {
        match cx.data(&sources_argv()) {
            Data::Ready(d, _) => {
                arr(d, "sources")
                    .iter()
                    .filter(|x| num(x, "behind") > 0)
                    .count()
                    + arr(d, "copies")
                        .iter()
                        .filter(|c| c.get("moved").and_then(Value::as_bool) == Some(true))
                        .count()
            }
            _ => 0,
        }
    }

    fn pane(&self, node: &Node, cx: &Ctx) -> Pane {
        match cx.data(&sources_argv()) {
            Data::Loading => loading("Sources", "the sources"),
            Data::Failed(_, r) if r.errors.iter().any(|e| e.code == "not-implemented") => {
                Pane::text(
                    "Sources",
                    vec![
                        Line::plain("Sharing is not available yet."),
                        Line::blank(),
                        Line::muted(
                            "Sources (other repos to take bundles and packages from) come with `dots sources`.",
                        ),
                    ],
                )
            }
            Data::Failed(lines, _) => failed("Sources", lines),
            Data::Ready(d, _) => match node {
                Node::Source(name) => match arr(d, "sources").iter().find(|x| s(x, "name") == name)
                {
                    Some(x) => detail(x, cx),
                    None => Pane::text(name, vec![Line::muted("No source has this name.")]),
                },
                _ => list(d, cx),
            },
        }
    }
}

fn list(d: &Value, cx: &Ctx) -> Pane {
    let sources = arr(d, "sources");
    let copies = arr(d, "copies");
    if sources.is_empty() && copies.is_empty() {
        return Pane::text(
            "Sources",
            vec![
                Line::plain("Nothing is followed or copied."),
                Line::blank(),
                Line::muted(
                    "`dots add bundle <owner/repo>:<name>` follows a bundle from someone's repo.",
                ),
            ],
        );
    }
    let mut pane = Pane::new("Sources");
    if !sources.is_empty() {
        let mut sec = Section::new("Followed");
        sec.summary = vec![Span::muted(plural(sources.len(), "source", "sources"))];
        for x in sources {
            let name = s(x, "name");
            let at = format!(
                "{} @ {}",
                opt(x, "follow").unwrap_or("HEAD"),
                opt(x, "rev").map_or("-", short)
            );
            let mut cells = vec![Span::accent(name), Span::muted(at)];
            cells.extend(status_spans(x));
            cells.push(Span::muted(format!("  {}", checked(x, cx))));
            sec.push(Row::new(name, cells).target(Node::Source(name.to_string())));
        }
        pane.push_section(sec);
    }
    if !copies.is_empty() {
        let mut sec = Section::new("Copies");
        sec.summary = vec![Span::muted(plural(copies.len(), "copy", "copies"))];
        for c in copies {
            let key = s(c, "key");
            let status = match (
                opt(c, "state").unwrap_or("ok"),
                c.get("moved").and_then(Value::as_bool),
            ) {
                ("ok" | "stale", _)
                    if c.get("removed_upstream").and_then(Value::as_bool) == Some(true) =>
                {
                    Span::muted("gone upstream")
                }
                ("ok" | "stale", Some(true)) => Span::new("source moved", Tok::Warn),
                ("ok" | "stale", _) => Span::muted("up to date"),
                (other, _) => Span::new(other.replace('-', " "), Tok::Warn),
            };
            sec.push(Row::new(
                format!("copy-{key}"),
                vec![
                    Span::accent(key),
                    Span::muted(format!("{} @ {}", s(c, "url"), short(s(c, "rev")))),
                    status,
                ],
            ));
        }
        pane.push_section(sec);
    }
    pane
}

fn detail(x: &Value, cx: &Ctx) -> Pane {
    let name = s(x, "name");
    let mut pane = Pane::new(name);
    pane.headline.push(Line::new(vec![
        Span::accent(name).bold(),
        Span::muted(format!("  {}", s(x, "url"))),
    ]));
    let mut at = vec![Span::muted(format!(
        "{} @ {}",
        opt(x, "follow").unwrap_or("HEAD"),
        opt(x, "rev").map_or("-", short_version)
    ))];
    if let Some(h) = opt(x, "head").filter(|h| Some(*h) != opt(x, "rev")) {
        at.push(Span::muted(format!(" -> {}", short(h))));
    }
    at.push(Span::muted(format!("  ·  {}", checked(x, cx))));
    pane.headline.push(Line::new(at));
    pane.headline.push(Line::new(status_spans(x)));
    if let Some(d) = opt(x, "detail") {
        pane.headline.push(Line::muted(d));
    }
    let blockers = arr(x, "pull_blockers");
    if !blockers.is_empty() {
        let mut sec = Section::new("A pull would stop");
        for (i, b) in blockers.iter().enumerate() {
            sec.push(
                Row::new(
                    format!("blocker-{i}"),
                    vec![Span::new(s(b, "message"), Tok::Warn)],
                )
                .wrap(),
            );
        }
        pane.push_section(sec);
    }
    let mut items = Section::new("Items");
    for i in arr(x, "items") {
        let change = s(i, "change");
        let tok = if change == "same" {
            Tok::Muted
        } else {
            Tok::Warn
        };
        let node = match s(i, "kind") {
            "bundle" => Node::Bundle(s(i, "name").to_string()),
            _ => Node::Package(s(i, "name").to_string()),
        };
        items.push(
            Row::new(
                s(i, "item"),
                vec![
                    Span::accent(s(i, "name")),
                    Span::muted(s(i, "kind")),
                    Span::new(change, tok),
                ],
            )
            .target(node),
        );
    }
    pane.push_section(items);
    pane.line(Line::muted(format!(
        "dots pull {name} --dry-run   shows what a pull would change, scripts first"
    )))
}
