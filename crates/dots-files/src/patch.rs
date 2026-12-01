//! `*.patch` layers: a unified diff applied, with no fuzz and no offset, to the text of the
//! layer before it (ARCHITECTURE 6.1). A patch either applies whole or not at all: the result
//! is a new string, so a failed patch leaves nothing half done.

/// Why a patch did not apply: the first hunk that failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PatchError {
    /// 1-based number of the hunk that failed.
    pub hunk: usize,
    /// The hunk's first line in the text it was made against.
    pub line: usize,
}

struct Hunk {
    old_start: usize,
    old_count: usize,
    /// (kind, text, ends with a newline)
    lines: Vec<(char, String, bool)>,
}

fn parse_range(s: &str) -> Option<(usize, usize)> {
    let s = s.trim_start_matches(['-', '+']);
    match s.split_once(',') {
        Some((a, b)) => Some((a.parse().ok()?, b.parse().ok()?)),
        None => Some((s.parse().ok()?, 1)),
    }
}

/// `@@ -a,b +c,d @@ ...`
fn parse_header(l: &str) -> Option<(usize, usize)> {
    let rest = l.strip_prefix("@@ ")?;
    let (old, _) = rest.split_once(' ')?;
    parse_range(old)
}

fn parse(patch: &str) -> Result<Vec<Hunk>, PatchError> {
    let mut hunks: Vec<Hunk> = Vec::new();
    for raw in patch.split_inclusive('\n') {
        let l = raw.strip_suffix('\n').unwrap_or(raw);
        let l = l.strip_suffix('\r').unwrap_or(l);
        if l.starts_with("@@ ") {
            let (old_start, old_count) = parse_header(l).ok_or(PatchError {
                hunk: hunks.len() + 1,
                line: 1,
            })?;
            hunks.push(Hunk {
                old_start,
                old_count,
                lines: Vec::new(),
            });
            continue;
        }
        let Some(h) = hunks.last_mut() else {
            continue; // `diff`, `index`, `---`, `+++` headers
        };
        if l.starts_with('\\') {
            // `\ No newline at end of file` belongs to the line above.
            if let Some(last) = h.lines.last_mut() {
                last.2 = false;
            }
            continue;
        }
        match l.chars().next() {
            Some(c @ (' ' | '-' | '+')) => h.lines.push((c, l[1..].to_string(), true)),
            // A blank context line whose leading space an editor stripped.
            None => h.lines.push((' ', String::new(), true)),
            Some(_) => {}
        }
    }
    Ok(hunks)
}

fn content(l: &str) -> &str {
    let l = l.strip_suffix('\n').unwrap_or(l);
    l.strip_suffix('\r').unwrap_or(l)
}

/// Apply `patch` to `text`. Every context and removed line must match exactly where the hunk
/// says it is.
pub(crate) fn apply(text: &str, patch: &str) -> Result<String, PatchError> {
    let hunks = parse(patch)?;
    if hunks.is_empty() {
        return Err(PatchError { hunk: 1, line: 1 });
    }
    let old: Vec<&str> = text.split_inclusive('\n').collect();
    let crlf = text.contains("\r\n");
    let mut out = String::new();
    let mut cursor = 0usize;
    for (i, h) in hunks.iter().enumerate() {
        let fail = PatchError {
            hunk: i + 1,
            line: h.old_start.max(1),
        };
        // `-N,0` inserts after line N; otherwise the hunk starts at line N.
        let mut pos = if h.old_count == 0 {
            h.old_start
        } else {
            h.old_start.saturating_sub(1)
        };
        if pos < cursor || pos > old.len() {
            return Err(fail);
        }
        for l in &old[cursor..pos] {
            out.push_str(l);
        }
        for (kind, line, nl) in &h.lines {
            match kind {
                ' ' | '-' => {
                    let Some(have) = old.get(pos) else {
                        return Err(fail);
                    };
                    if content(have) != line {
                        return Err(fail);
                    }
                    if *kind == ' ' {
                        out.push_str(have);
                    }
                    pos += 1;
                }
                _ => {
                    out.push_str(line);
                    if *nl {
                        out.push_str(if crlf { "\r\n" } else { "\n" });
                    }
                }
            }
        }
        cursor = pos;
    }
    for l in &old[cursor..] {
        out.push_str(l);
    }
    Ok(out)
}

/// Lines of unchanged context around each change in a patch [`make`] writes.
const CONTEXT: usize = 3;

/// A unified diff turning `old` into `new`, in the form [`apply`] reads (three lines of
/// context, `\ No newline at end of file` where a side lacks the final newline). Empty when the
/// texts are equal. `name` goes in the `---`/`+++` headers.
pub(crate) fn make(old: &str, new: &str, name: &str) -> String {
    let a: Vec<&str> = old.split_inclusive('\n').collect();
    let b: Vec<&str> = new.split_inclusive('\n').collect();
    let m = crate::diff3::line_matches(&a, &b);
    // (kind, text, old lines before it, new lines before it)
    let mut ops: Vec<(char, &str, usize, usize)> = Vec::new();
    let mut j = 0;
    for (i, line) in a.iter().enumerate() {
        match m[i] {
            Some(k) => {
                for (n, l) in b.iter().enumerate().take(k).skip(j) {
                    ops.push(('+', l, i, n));
                }
                ops.push((' ', line, i, k));
                j = k + 1;
            }
            None => ops.push(('-', line, i, j)),
        }
    }
    for (n, l) in b.iter().enumerate().skip(j) {
        ops.push(('+', l, a.len(), n));
    }
    let changes: Vec<usize> = ops
        .iter()
        .enumerate()
        .filter(|(_, o)| o.0 != ' ')
        .map(|(i, _)| i)
        .collect();
    let Some(&first) = changes.first() else {
        return String::new();
    };
    let mut out = format!("--- a/{name}\n+++ b/{name}\n");
    let mut k = 0;
    let mut group_start = first;
    while k < changes.len() {
        // Extend the group while the next change is within reach of this one's context.
        let mut last = changes[k];
        while k + 1 < changes.len() && changes[k + 1] - last <= 2 * CONTEXT + 1 {
            k += 1;
            last = changes[k];
        }
        let from = group_start.saturating_sub(CONTEXT);
        let to = (last + CONTEXT + 1).min(ops.len());
        let slice = &ops[from..to];
        let old_count = slice.iter().filter(|o| o.0 != '+').count();
        let new_count = slice.iter().filter(|o| o.0 != '-').count();
        // A range of nothing names the line before the hunk, as `diff` does.
        let old_start = slice[0].2 + usize::from(old_count > 0);
        let new_start = slice[0].3 + usize::from(new_count > 0);
        out.push_str(&format!(
            "@@ -{old_start},{old_count} +{new_start},{new_count} @@\n"
        ));
        for (kind, text, _, _) in slice {
            out.push(*kind);
            out.push_str(text.strip_suffix('\n').unwrap_or(text));
            out.push('\n');
            if !text.ends_with('\n') {
                out.push_str("\\ No newline at end of file\n");
            }
        }
        k += 1;
        if k < changes.len() {
            group_start = changes[k];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "one\ntwo\nthree\nfour\nfive\n";

    #[test]
    fn make_round_trips_through_apply() {
        let long_old: String = (1..=15).map(|i| format!("{i}\n")).collect();
        let long_new = long_old
            .replace("\n2\n", "\nTWO\n")
            .replace("\n14\n", "\nFOURTEEN\n");
        let cases = [
            (BASE, "one\nTWO\nthree\nfour\nfive\n"),
            (BASE, "one\ntwo\nthree\nfour\n"),
            (BASE, "zero\none\ntwo\nthree\nfour\nfive\nsix\n"),
            (BASE, "one\ntwo\nthree\nfour\nfive"),
            ("a\nb", "a\nb\nc\n"),
            ("", "new\n"),
            ("gone\n", ""),
            (long_old.as_str(), long_new.as_str()),
        ];
        for (old, new) in cases {
            let p = make(old, new, "f");
            assert_eq!(apply(old, &p).as_deref(), Ok(new), "{p}");
        }
        assert_eq!(make(BASE, BASE, "f"), "");
    }

    #[test]
    fn make_keeps_distant_changes_in_separate_hunks() {
        let old: String = (1..=30).map(|i| format!("{i}\n")).collect();
        let new = old
            .replace("\n2\n", "\ntwo\n")
            .replace("\n29\n", "\nnineteen\n");
        let p = make(&old, &new, "f");
        assert_eq!(p.matches("@@ -").count(), 2, "{p}");
    }

    #[test]
    fn applies_a_hunk() {
        let p = "--- a\n+++ b\n@@ -2,3 +2,3 @@\n two\n-three\n+THREE\n four\n";
        assert_eq!(apply(BASE, p).unwrap(), "one\ntwo\nTHREE\nfour\nfive\n");
    }

    #[test]
    fn applies_several_hunks_and_an_insert() {
        let p = "@@ -1,1 +1,2 @@\n one\n+one and a half\n@@ -5,1 +6,1 @@\n-five\n+5\n";
        assert_eq!(
            apply(BASE, p).unwrap(),
            "one\none and a half\ntwo\nthree\nfour\n5\n"
        );
    }

    #[test]
    fn a_moved_line_does_not_apply_and_names_the_hunk() {
        let p = "@@ -1,1 +1,1 @@\n-one\n+1\n@@ -3,1 +3,1 @@\n-four\n+4\n";
        let e = apply(BASE, p).unwrap_err();
        assert_eq!((e.hunk, e.line), (2, 3));
    }

    #[test]
    fn no_offset_is_tried() {
        // The text gained a line on top: the hunk's line numbers no longer point at "three".
        let p = "@@ -3,1 +3,1 @@\n-three\n+3\n";
        assert!(apply(&format!("zero\n{BASE}"), p).is_err());
    }

    #[test]
    fn no_newline_at_end_is_kept() {
        let p =
            "@@ -1,1 +1,1 @@\n-a\n\\ No newline at end of file\n+b\n\\ No newline at end of file\n";
        assert_eq!(apply("a", p).unwrap(), "b");
    }

    #[test]
    fn a_patch_without_hunks_is_an_error() {
        assert!(apply(BASE, "just words\n").is_err());
    }
}
