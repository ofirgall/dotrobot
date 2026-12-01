//! A small line diff for showing what changed in a script between two reviewed revisions.

/// One line of a diff. `tag` is `+` (added), `-` (removed), ` ` (context) or `@` (a hunk
/// header such as `@@ -3,4 +3,5 @@`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    pub tag: char,
    pub text: String,
}

const CONTEXT: usize = 3;
/// Past this many differing lines in the middle, the exact diff is not computed.
const MAX_MIDDLE: usize = 2500;

fn line(tag: char, text: impl Into<String>) -> DiffLine {
    DiffLine {
        tag,
        text: text.into(),
    }
}

/// `(tag, text)` for every line of the two texts, in order. Common head and tail are cut off
/// first; the middle goes through an LCS table.
fn edit_script<'a>(old: &[&'a str], new: &[&'a str]) -> Vec<(char, &'a str)> {
    let head = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let tail = old[head..]
        .iter()
        .rev()
        .zip(new[head..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let (om, nm) = (&old[head..old.len() - tail], &new[head..new.len() - tail]);

    let mut out: Vec<(char, &str)> = old[..head].iter().map(|l| (' ', *l)).collect();
    if om.len() > MAX_MIDDLE || nm.len() > MAX_MIDDLE {
        out.extend(om.iter().map(|l| ('-', *l)));
        out.extend(nm.iter().map(|l| ('+', *l)));
    } else {
        let (n, m) = (om.len(), nm.len());
        // lcs[i][j]: length of the LCS of om[i..] and nm[j..].
        let mut lcs = vec![vec![0u32; m + 1]; n + 1];
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                lcs[i][j] = if om[i] == nm[j] {
                    lcs[i + 1][j + 1] + 1
                } else {
                    lcs[i + 1][j].max(lcs[i][j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < n || j < m {
            if i < n && j < m && om[i] == nm[j] {
                out.push((' ', om[i]));
                i += 1;
                j += 1;
            } else if i < n && (j == m || lcs[i + 1][j] >= lcs[i][j + 1]) {
                out.push(('-', om[i]));
                i += 1;
            } else {
                out.push(('+', nm[j]));
                j += 1;
            }
        }
    }
    out.extend(old[old.len() - tail..].iter().map(|l| (' ', *l)));
    out
}

/// A unified diff of `old` to `new` with three lines of context. Empty when they are equal.
pub fn unified(old: &str, new: &str) -> Vec<DiffLine> {
    let (o, n): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let script = edit_script(&o, &n);
    if script.iter().all(|(t, _)| *t == ' ') {
        return Vec::new();
    }
    // Which script positions are shown: every change and CONTEXT lines around it.
    let mut keep = vec![false; script.len()];
    for (idx, (t, _)) in script.iter().enumerate() {
        if *t != ' ' {
            let from = idx.saturating_sub(CONTEXT);
            let to = (idx + CONTEXT + 1).min(script.len());
            keep[from..to].iter_mut().for_each(|k| *k = true);
        }
    }
    // Line numbers (1-based) at each script position.
    let mut at = Vec::with_capacity(script.len());
    let (mut ol, mut nl) = (1usize, 1usize);
    for (t, _) in &script {
        at.push((ol, nl));
        if *t != '+' {
            ol += 1;
        }
        if *t != '-' {
            nl += 1;
        }
    }
    let mut out = Vec::new();
    let mut idx = 0;
    while idx < script.len() {
        if !keep[idx] {
            idx += 1;
            continue;
        }
        let start = idx;
        while idx < script.len() && keep[idx] {
            idx += 1;
        }
        let hunk = &script[start..idx];
        let old_n = hunk.iter().filter(|(t, _)| *t != '+').count();
        let new_n = hunk.iter().filter(|(t, _)| *t != '-').count();
        let (os, ns) = at[start];
        out.push(line('@', format!("@@ -{os},{old_n} +{ns},{new_n} @@")));
        out.extend(hunk.iter().map(|(t, l)| line(*t, *l)));
    }
    out
}

/// The diff as text, one prefixed line each (what the pager shows).
pub fn render(lines: &[DiffLine]) -> String {
    let mut s = String::new();
    for l in lines {
        if l.tag != '@' {
            s.push(l.tag);
        }
        s.push_str(&l.text);
        s.push('\n');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_texts_have_no_diff() {
        assert!(unified("a\nb\n", "a\nb\n").is_empty());
    }

    #[test]
    fn one_changed_line_shows_with_context() {
        let d = unified("a\nb\nc\nd\n", "a\nb\nX\nd\n");
        let text = render(&d);
        assert_eq!(text, "@@ -1,4 +1,4 @@\n a\n b\n-c\n+X\n d\n");
    }

    #[test]
    fn added_and_removed_lines_and_distant_hunks() {
        let old: String = (1..=30).map(|i| format!("l{i}\n")).collect();
        let new = old.replace("l2\n", "").replace("l28\n", "l28\nextra\n");
        let d = unified(&old, &new);
        assert_eq!(d.iter().filter(|l| l.tag == '@').count(), 2);
        assert!(d.iter().any(|l| l.tag == '-' && l.text == "l2"));
        assert!(d.iter().any(|l| l.tag == '+' && l.text == "extra"));
    }

    #[test]
    fn a_new_file_against_an_empty_one_is_all_additions() {
        let d = unified("", "x\ny\n");
        assert_eq!(render(&d), "@@ -1,0 +1,2 @@\n+x\n+y\n");
    }
}
