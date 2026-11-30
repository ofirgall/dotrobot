//! Sources: `dots sources --json`, or a note while that command is not implemented (design D9).

use super::{Ctx, Data, Panel, argv, failed, loading};
use crate::model::{Line, Pane, Row, Section, Span};
use crate::nav::{Node, ViewId};
use crate::util::{arr, s};

pub struct Sources;

pub fn sources_argv() -> Vec<String> {
    argv(&["sources"])
}

impl Panel for Sources {
    fn view(&self) -> ViewId {
        ViewId::Sources
    }

    fn queries(&self, _node: &Node) -> Vec<Vec<String>> {
        vec![sources_argv()]
    }

    fn pane(&self, _node: &Node, cx: &Ctx) -> Pane {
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
            Data::Ready(d, _) => {
                let mut sec = Section::new("Sources");
                for src in arr(d, "sources") {
                    let name = s(src, "name");
                    sec.push(
                        Row::new(name, vec![Span::accent(name), Span::muted(s(src, "url"))])
                            .target(Node::Source(name.to_string())),
                    );
                }
                Pane::new("Sources").section(sec)
            }
        }
    }
}
