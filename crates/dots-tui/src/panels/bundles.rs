//! Bundles: the `bundles` inventory of `status --all` (name, description, applies here, members).
//! Until `status --all` reports it, the panel says so.

use serde_json::Value;

use super::folders::{self, Entry};
use super::packages::folder_section;
use super::{Ctx, Data, Panel, failed, loading, status_all};
use crate::model::{Line, Pane, Row, Section, Span};
use crate::nav::{Node, ViewId};
use crate::theme::Tok;
use crate::util::{arr, opt, plural, s, scalar};

pub struct Bundles;

impl Panel for Bundles {
    fn view(&self) -> ViewId {
        ViewId::Bundles
    }

    fn owns(&self, node: &Node) -> bool {
        matches!(
            node,
            Node::View(ViewId::Bundles) | Node::Folder(ViewId::Bundles, _) | Node::Bundle(_)
        )
    }

    fn queries(&self, _node: &Node) -> Vec<Vec<String>> {
        vec![status_all()]
    }

    fn pane(&self, node: &Node, cx: &Ctx) -> Pane {
        let d = match cx.data(&status_all()) {
            Data::Loading => return loading("Bundles", "the inventory"),
            Data::Failed(lines, _) => return failed("Bundles", lines),
            Data::Ready(d, _) => d,
        };
        let Some(bundles) = d.get("bundles").and_then(Value::as_array) else {
            let title = match node {
                Node::Bundle(b) => b.as_str(),
                _ => "Bundles",
            };
            return Pane::text(
                title,
                vec![Line::muted(
                    "This version of dots does not list bundles in `dots status --all --json` yet.",
                )],
            );
        };
        match node {
            Node::Bundle(name) => match bundles.iter().find(|b| s(b, "name") == name) {
                Some(b) => bundle(b, bundles, cx),
                None => Pane::text(name, vec![Line::muted("No bundle has this name.")]),
            },
            _ => list(node, bundles, cx),
        }
    }
}

fn applies(b: &Value) -> bool {
    b.get("applies").and_then(Value::as_bool).unwrap_or(true)
}

fn list(node: &Node, bundles: &[Value], cx: &Ctx) -> Pane {
    let folder = match node {
        Node::Folder(_, p) => p.as_str(),
        _ => "",
    };
    let entries: Vec<Entry<&Value>> = bundles
        .iter()
        .map(|b| Entry::new(b, opt(b, "path"), "bundles", false))
        .collect();
    let filter = cx.filter(node).filter(|_| folders::has_folders(&entries));
    // A filter reaches every bundle below this list, with its folder shown.
    let shown = match filter {
        Some(_) => folders::subtree(&entries, folder),
        None => folders::direct(&entries, folder),
    };
    let mut active = Section::new("Applies here");
    let mut skipped = Section::new("Not on this machine");
    // Both sections line up (each aligns its own columns): pad to the widest of all.
    let count = |b: &Value| plural(arr(b, "packages").len(), "package", "packages");
    let name_w = shown
        .iter()
        .map(|e| width(s(e.item, "name")))
        .max()
        .unwrap_or(0);
    let count_w = shown
        .iter()
        .map(|e| width(&count(e.item)))
        .max()
        .unwrap_or(0);
    for e in &shown {
        let b = e.item;
        let name = s(b, "name");
        let mut cells = vec![Span::accent(pad(name, name_w))];
        if filter.is_some() {
            cells.push(Span::muted(e.category.as_str()));
        }
        cells.push(Span::muted(pad(&count(b), count_w)));
        cells.push(Span::plain(s(b, "description")));
        let row = Row::new(name, cells).target(Node::Bundle(name.to_string()));
        if applies(b) {
            active.push(row);
        } else {
            skipped.push(row.dim());
        }
    }
    let found = match filter {
        Some(f) => {
            let f = f.to_lowercase();
            let mut all = folders::descendants(&entries, folder);
            all.retain(|d| d.name.to_lowercase().contains(&f));
            all
        }
        None => folders::subfolders(&entries, folder),
    };
    let total = if folder.is_empty() {
        bundles.len()
    } else {
        folders::subtree(&entries, folder).len()
    };
    Pane::new(if folder.is_empty() { "Bundles" } else { folder })
        .line(Line::plain(plural(total, "bundle", "bundles")))
        .section(folder_section(
            ViewId::Bundles,
            &found,
            ("bundle", "bundles"),
        ))
        .section(active)
        .section(skipped)
}

fn bundle(b: &Value, all: &[Value], cx: &Ctx) -> Pane {
    let name = s(b, "name");
    let mut pane = Pane::new(name);
    let mut head = vec![Span::accent(name).bold()];
    if let Some(d) = opt(b, "description") {
        head.push(Span::plain(format!("  {d}")));
    }
    pane.headline.push(Line::new(head));
    pane.headline.push(if applies(b) {
        Line::new(vec![Span::new("Applies on this machine", Tok::Ok)])
    } else {
        Line::new(vec![
            Span::muted("Does not apply here"),
            Span::muted(opt(b, "reason").map_or(String::new(), |r| format!(": {r}"))),
        ])
    });
    for (title, key) in [("Included by", "included_by"), ("Includes", "includes")] {
        let mut sec = Section::new(title);
        for i in arr(b, key) {
            let n = scalar(i);
            let known = all.iter().any(|x| s(x, "name") == n);
            let row = if known {
                Row::new(format!("{key}-{n}"), vec![Span::accent(n.clone())])
                    .target(Node::Bundle(n))
            } else {
                // `machine` (machine.toml) includes bundles but is not one.
                Row::new(
                    format!("{key}-{n}"),
                    vec![Span::plain(n.clone()), Span::muted("machine.toml")],
                )
            };
            sec.push(row);
        }
        pane.push_section(sec);
    }
    let mut members = Section::new("Packages");
    for p in arr(b, "packages") {
        let pn = opt(p, "name").map_or_else(|| scalar(p), str::to_string);
        let applies = p.get("applies").and_then(Value::as_bool).unwrap_or(true);
        let mut row = Row::new(
            format!("pkg-{pn}"),
            vec![
                cx.state_word(opt(p, "state").unwrap_or(if applies { "unknown" } else { "n/a" })),
                Span::accent(pn.clone()),
                Span::muted(if applies {
                    String::new()
                } else {
                    opt(p, "reason")
                        .unwrap_or("does not apply here")
                        .to_string()
                }),
            ],
        )
        .target(Node::Package(pn))
        .wrap();
        if !applies {
            row = row.dim();
        }
        members.push(row);
    }
    pane.push_section(members);
    pane
}

fn width(text: &str) -> usize {
    unicode_width::UnicodeWidthStr::width(text)
}

/// `text` padded with spaces to `w` cells.
fn pad(text: &str, w: usize) -> String {
    format!("{text}{}", " ".repeat(w.saturating_sub(width(text))))
}
