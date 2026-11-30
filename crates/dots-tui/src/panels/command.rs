//! The result of a read-only command from the `:` command line: its headline, problems and the
//! JSON data, as the CLI would report them.

use serde_json::Value;

use super::{Ctx, error_lines};
use crate::model::{Line, Pane, Row, Section, Span};
use crate::theme::Tok;

pub fn command_pane(argv: &[String], cx: &Ctx) -> Pane {
    let title = format!("dots {}", crate::cmdline::display(argv));
    let Some(r) = cx.report(argv) else {
        return super::loading(title, &format!("`{}`", crate::cmdline::display(argv)));
    };
    let mut pane = Pane::new(title);
    if let Some(h) = &r.headline {
        pane.headline.push(Line::new(vec![Span::plain(h).bold()]));
    }
    pane.headline
        .push(Line::muted(format!("exit {}", r.exit.code())));
    if !r.errors.is_empty() {
        pane.headline.push(Line::blank());
        pane.headline.extend(error_lines(r, cx.ascii));
    }
    for w in &r.warnings {
        pane.headline.push(Line::new(vec![
            Span::new(format!("{} ", crate::theme::callout(cx.ascii)), Tok::Warn),
            Span::plain(super::sentence(&w.message)),
        ]));
    }
    // Top-level fields as rows; each previews its JSON.
    let mut sec = Section::new("Data");
    if let Value::Object(map) = &r.data {
        for (k, v) in map {
            let summary = match v {
                Value::Array(a) => format!("{} entries", a.len()),
                Value::Object(o) => format!("{} fields", o.len()),
                other => crate::util::scalar(other),
            };
            let pretty = serde_json::to_string_pretty(v).unwrap_or_default();
            sec.push(
                Row::new(k, vec![Span::accent(k), Span::muted(summary)])
                    .preview(pretty.lines().map(Line::plain).collect()),
            );
        }
    }
    pane.push_section(sec);
    pane
}
