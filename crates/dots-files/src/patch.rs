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

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "one\ntwo\nthree\nfour\nfive\n";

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
