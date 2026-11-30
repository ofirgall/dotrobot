//! Machine: name, platform chain, tags and facts with their sources (`dots facts`), and what is
//! skipped here (once `facts` reports `skipped`).

use serde_json::Value;

use super::{Ctx, Data, Panel, argv, failed, loading};
use crate::model::{Line, Pane, Row, Section, Span};
use crate::nav::{Node, ViewId};
use crate::util::{arr, opt, s, scalar};

pub struct Machine;

fn facts_argv() -> Vec<String> {
    argv(&["facts"])
}

impl Panel for Machine {
    fn view(&self) -> ViewId {
        ViewId::Machine
    }

    fn queries(&self, _node: &Node) -> Vec<Vec<String>> {
        vec![facts_argv()]
    }

    fn pane(&self, _node: &Node, cx: &Ctx) -> Pane {
        let d = match cx.data(&facts_argv()) {
            Data::Loading => return loading("Machine", "the facts"),
            Data::Failed(lines, _) => return failed("Machine", lines),
            Data::Ready(d, _) => d,
        };
        let fact = |k: &str| {
            d.get("facts")
                .and_then(|f| f.get(k))
                .and_then(|f| f.get("value"))
        };
        let host = fact("hostname").map(scalar).unwrap_or_default();
        let mut pane = Pane::new("Machine");
        pane.headline
            .push(Line::new(vec![Span::accent(host).bold()]));
        let chain: Vec<String> = arr(d, "platform_chain").iter().map(scalar).collect();
        let tags: Vec<String> = arr(d, "tags").iter().map(scalar).collect();
        let mut about = Section::new("This machine");
        about.push(Row::new(
            "platform",
            vec![Span::muted("platform"), Span::plain(chain.join(" › "))],
        ));
        about.push(Row::new(
            "arch",
            vec![Span::muted("arch"), Span::plain(s(d, "arch"))],
        ));
        about.push(Row::new(
            "tags",
            vec![
                Span::muted("tags"),
                Span::plain(if tags.is_empty() {
                    "(none)".to_string()
                } else {
                    tags.join(", ")
                }),
            ],
        ));
        pane.push_section(about);

        let mut facts = Section::new("Facts");
        if let Some(map) = d.get("facts").and_then(Value::as_object) {
            for (name, f) in map {
                let v = f.get("value").map(scalar).unwrap_or_default();
                let mut source = s(f, "source").to_string();
                if let Some(detail) = opt(f, "detail") {
                    source = format!("{source} ({detail})");
                }
                facts.push(Row::new(
                    name,
                    vec![
                        Span::accent(name),
                        Span::plain(if v.is_empty() { "-".into() } else { v }),
                        Span::muted(source),
                    ],
                ));
            }
        }
        pane.push_section(facts);

        let mut skipped = Section::new("Skipped here");
        for (n, sk) in arr(d, "skipped").iter().enumerate() {
            let kind = s(sk, "kind");
            let name = s(sk, "name");
            let mut row = Row::new(
                format!("skipped-{n}"),
                vec![
                    Span::muted(kind),
                    Span::accent(name),
                    Span::plain(s(sk, "reason")),
                ],
            );
            row = match kind {
                "bundle" => row.target(Node::Bundle(name.to_string())),
                _ => row.target(Node::Package(name.to_string())),
            };
            skipped.push(row);
        }
        pane.push_section(skipped);
        pane
    }
}
