//! What a file on disk differs by from what dots would write: a structural diff for structured
//! formats (the key paths that changed, reusing `adopt`'s tree diff) and a line diff for
//! everything else (reusing `diff3`'s line matching). Nothing here writes anything.

use std::fs;

use serde::Serialize;

use crate::adopt::{Op, diff_nodes, get_path, parse_node};
use crate::diff3::line_matches;
use crate::merge::Node;
use crate::model::{FilesCtx, Mode, ResolvedFile};
use crate::status::{build_step, extract_block};

/// Lines kept before a trailing `... N more lines` line.
const MAX_LINES: usize = 200;
/// Unchanged lines kept around each change in a text diff.
const CONTEXT: usize = 2;
/// Text diffs of files with more lines than this are not computed.
const MAX_INPUT_LINES: usize = 20_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiffLine {
    /// `+` (dots would add it), `-` (only on disk), ` ` (unchanged context) or `~` (a value
    /// that differs).
    pub tag: char,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileDiff {
    /// `structural` or `text`.
    pub kind: &'static str,
    pub lines: Vec<DiffLine>,
}

fn line(tag: char, text: impl Into<String>) -> DiffLine {
    DiffLine {
        tag,
        text: text.into(),
    }
}

fn show(n: &Node) -> String {
    let s = match n {
        Node::Null => "null".to_string(),
        Node::Bool(b) => b.to_string(),
        Node::Int(i) => i.to_string(),
        Node::Float(f) => f.to_string(),
        Node::Str(s) => format!("{s:?}"),
        Node::Array(a) => format!("[{}]", a.iter().map(show).collect::<Vec<_>>().join(", ")),
        Node::Table(t) => format!(
            "{{{}}}",
            t.iter()
                .map(|(k, v)| format!("{k}: {}", show(v)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    };
    if s.chars().count() > 80 {
        format!("{}...", s.chars().take(77).collect::<String>())
    } else {
        s
    }
}

/// `disk -> want`: one line per changed key path.
fn structural(format: &str, disk: &str, want: &str) -> Option<Vec<DiffLine>> {
    let d = parse_node(format, disk).ok()?;
    let w = parse_node(format, want).ok()?;
    let mut ops: Vec<Op> = Vec::new();
    diff_nodes(&d, &w, &mut Vec::new(), &mut ops);
    Some(
        ops.iter()
            .map(|op| {
                let path = op.path.join(".");
                let before = get_path(&d, &op.path);
                match (before, &op.value) {
                    (Some(b), Some(a)) => {
                        line('~', format!("{path}: {} \u{2192} {}", show(b), show(a)))
                    }
                    (None, Some(a)) => line('+', format!("{path}: {}", show(a))),
                    (Some(b), None) => line('-', format!("{path}: {}", show(b))),
                    (None, None) => line('~', path),
                }
            })
            .collect(),
    )
}

/// `-` lines only on disk, `+` lines dots would write, with a little context.
fn text_lines(disk: &str, want: &str) -> Option<Vec<DiffLine>> {
    let a: Vec<&str> = disk.lines().collect();
    let b: Vec<&str> = want.lines().collect();
    if a.len() > MAX_INPUT_LINES || b.len() > MAX_INPUT_LINES {
        return None;
    }
    let m = line_matches(&a, &b);
    let mut all: Vec<DiffLine> = Vec::new();
    let mut j = 0;
    for (i, pair) in m.iter().enumerate() {
        match pair {
            Some(k) => {
                while j < *k {
                    all.push(line('+', b[j]));
                    j += 1;
                }
                all.push(line(' ', a[i]));
                j = k + 1;
            }
            None => all.push(line('-', a[i])),
        }
    }
    while j < b.len() {
        all.push(line('+', b[j]));
        j += 1;
    }
    let keep: Vec<bool> = (0..all.len())
        .map(|i| {
            let lo = i.saturating_sub(CONTEXT);
            let hi = (i + CONTEXT + 1).min(all.len());
            all[lo..hi].iter().any(|l| l.tag != ' ')
        })
        .collect();
    Some(
        all.into_iter()
            .zip(keep)
            .filter_map(|(l, k)| k.then_some(l))
            .collect(),
    )
}

/// The difference between `file` on disk and what dots would write, or `None` when there is
/// nothing to compare (missing, a link that leads nowhere, binary, unrenderable, identical).
pub fn file_diff(file: &ResolvedFile, ctx: &FilesCtx) -> Option<FileDiff> {
    let step = build_step(file, ctx);
    if step.error.is_some() {
        return None;
    }
    let want: String = match file.mode {
        Mode::Render | Mode::Copy | Mode::Inject => String::from_utf8(step.content?).ok()?,
        Mode::Link => fs::read_to_string(file.src.as_deref()?).ok()?,
        Mode::Dir | Mode::Terminfo | Mode::Reverse => return None,
    };
    let on_disk = fs::read_to_string(&file.dst).ok()?;
    let disk = match file.mode {
        Mode::Inject => extract_block(&on_disk, step.marker.as_deref()?, step.comment.as_deref()?)?,
        _ => on_disk,
    };
    if disk == want {
        return None;
    }
    let structured = file.mode == Mode::Render
        && matches!(
            file.format.as_str(),
            "json" | "jsonc" | "yaml" | "toml" | "ini"
        );
    let (kind, mut lines) = match structured
        .then(|| structural(&file.format, &disk, &want))
        .flatten()
    {
        // Formatting-only differences leave no key to show; fall back to the lines.
        Some(l) if !l.is_empty() => ("structural", l),
        _ => ("text", text_lines(&disk, &want)?),
    };
    if lines.len() > MAX_LINES {
        let more = lines.len() - MAX_LINES;
        lines.truncate(MAX_LINES);
        lines.push(line(' ', format!("\u{2026} {more} more lines")));
    }
    Some(FileDiff { kind, lines })
}
