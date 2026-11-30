//! Overrides: what `dots override list` reports, per scope.

use super::{Ctx, Data, Panel, argv, failed, loading};
use crate::keymap::Action;
use crate::model::{Line, Pane, Row, RowAction, Section, Span};
use crate::nav::{Node, ViewId};
use crate::util::{arr, plural, s, scalar};

pub struct Overrides;

fn list_argv() -> Vec<String> {
    argv(&["override", "list"])
}

impl Panel for Overrides {
    fn view(&self) -> ViewId {
        ViewId::Overrides
    }

    fn queries(&self, _node: &Node) -> Vec<Vec<String>> {
        vec![list_argv()]
    }

    fn pane(&self, _node: &Node, cx: &Ctx) -> Pane {
        let d = match cx.data(&list_argv()) {
            Data::Loading => return loading("Overrides", "the overrides"),
            Data::Failed(lines, _) => return failed("Overrides", lines),
            Data::Ready(d, _) => d,
        };
        let mut pane = Pane::new("Overrides");
        let mut total = 0;
        for scope in arr(d, "scopes") {
            let mut sec = Section::new(format!("{} ({})", s(scope, "scope"), s(scope, "location")));
            for o in arr(scope, "overrides") {
                total += 1;
                let target = s(o, "target");
                let keys: Vec<String> = arr(o, "keys").iter().map(scalar).collect();
                sec.push(
                    Row::new(
                        format!("{}-{target}", s(scope, "scope")),
                        vec![
                            Span::accent(target),
                            Span::muted(keys.join(", ")),
                            Span::muted(s(o, "file")),
                        ],
                    )
                    .preview(vec![
                        Line::new(vec![Span::accent(target).bold()]),
                        Line::muted(s(o, "file")),
                        Line::blank(),
                        Line::plain(format!("Changes {}", keys.join(", "))),
                    ])
                    .action(
                        RowAction::new(Some(Action::Edit), "Edit", &["override", "edit", target])
                            .terminal(),
                    )
                    .action(RowAction::new(
                        Some(Action::Diff),
                        "Show its effect",
                        &["override", "diff", target],
                    )),
                );
            }
            pane.push_section(sec);
        }
        pane.headline.insert(
            0,
            Line::plain(if total == 0 {
                "No overrides".to_string()
            } else {
                plural(total, "override", "overrides")
            }),
        );
        pane
    }
}
