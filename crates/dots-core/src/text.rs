//! Text from a source (names, descriptions, paths, file contents) shown on a terminal.
//!
//! A source controls these bytes. Printed as they are, an escape sequence can move the cursor,
//! erase a line or recolour text, so a question could show something the files do not hold.
//! [`visible`] makes every character that is not plain text visible as an escape.

use std::borrow::Cow;

/// Is `c` something a reader cannot see or a terminal acts on instead of printing: a C0 or C1
/// control, DEL, a line or paragraph separator, or any invisible format character (Unicode
/// category Cf and the default-ignorable code points: soft hyphen, zero-width space, joiners,
/// bidirectional marks and overrides, word joiner and invisible operators, variation selectors,
/// the byte order mark, Hangul and Braille fillers, interlinear annotation, shorthand format
/// controls, musical format controls, and the whole Tags block).
///
/// A newline and a tab are not hidden; the caller decides what they mean (see [`visible`] and
/// [`visible_line`]).
pub fn hidden(c: char) -> bool {
    match c as u32 {
        0x0A | 0x09 => false,
        0x00..=0x1F | 0x7F..=0x9F => true,
        0xAD | 0x034F | 0x061C => true,
        0x0600..=0x0605 | 0x06DD | 0x070F | 0x08E2 => true,
        0x115F | 0x1160 | 0x17B4 | 0x17B5 => true,
        0x180B..=0x180F => true,
        0x200B..=0x200F | 0x2028..=0x202E | 0x2060..=0x206F => true,
        0x3164 | 0xFE00..=0xFE0F | 0xFEFF | 0xFFA0 | 0xFFF0..=0xFFFB => true,
        0x110BD | 0x110CD | 0x13430..=0x1343F => true,
        0x1BCA0..=0x1BCA3 | 0x1D173..=0x1D17A => true,
        0xE0000..=0xE0FFF => true,
        _ => false,
    }
}

fn escape(c: char, out: &mut String) {
    match c {
        '\r' => out.push_str("\\r"),
        '\n' => out.push_str("\\n"),
        '\t' => out.push_str("\\t"),
        c if (c as u32) < 0x100 => out.push_str(&format!("\\x{:02x}", c as u32)),
        c => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
    }
}

/// `text` with every hidden character written out as `\x1b`, `\r` or `\u{202e}`. Newlines and
/// tabs stay, so use it for text that is shown as several lines, and indent every line of it
/// (a source can start a line anywhere in it). A backslash is not touched: the result is for
/// reading, not for parsing.
pub fn visible(text: &str) -> Cow<'_, str> {
    if !text.chars().any(hidden) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len() + 8);
    for c in text.chars() {
        if hidden(c) {
            escape(c, &mut out);
        } else {
            out.push(c);
        }
    }
    Cow::Owned(out)
}

/// [`visible`] for text that must stay on one line (a name, a path, a key, a title, a table cell):
/// newlines and tabs are written out too (`\n`, `\t`), so it cannot start a line of its own.
pub fn visible_line(text: &str) -> Cow<'_, str> {
    if !text.chars().any(|c| hidden(c) || c == '\n' || c == '\t') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len() + 8);
    for c in text.chars() {
        if hidden(c) || c == '\n' || c == '\t' {
            escape(c, &mut out);
        } else {
            out.push(c);
        }
    }
    Cow::Owned(out)
}

/// Hidden characters found on one line of a text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hidden {
    /// What was scanned: a file path, `path`, `frontmatter description`, ... (empty from [`scan`]).
    pub place: String,
    /// 1-based; 0 when the text is a name or a path with no lines.
    pub line: usize,
    pub count: usize,
    /// The distinct code points, as `U+200B`, in order of first appearance (at most 8).
    pub chars: Vec<String>,
}

/// Is the hidden character at `i` of `chars` one a careful reader needs no warning about: a
/// single variation selector right after a non-ASCII symbol (an emoji), a zero-width joiner
/// between two non-ASCII characters (an emoji sequence), or a byte order mark at the very start?
/// Anything next to another hidden character is not: a run of them can carry a message.
fn benign(chars: &[char], i: usize, start_of_text: bool) -> bool {
    let c = chars[i] as u32;
    let prev = i.checked_sub(1).map(|p| chars[p]);
    let next = chars.get(i + 1).copied();
    let plain = |x: Option<char>| x.is_some_and(|x| !x.is_ascii() && !hidden(x));
    match c {
        0xFEFF => i == 0 && start_of_text,
        0xFE0F | 0xFE0E => plain(prev) && !next.is_some_and(hidden),
        0x200D => plain(prev) && plain(next),
        _ => false,
    }
}

impl Hidden {
    /// `file x.md line 4: 3 hidden characters (U+200B, U+E0072)`.
    pub fn describe(&self) -> String {
        let at = if self.place.is_empty() {
            String::new()
        } else {
            format!("{} ", visible_line(&self.place))
        };
        let line = if self.line > 0 {
            format!("line {}: ", self.line)
        } else {
            String::new()
        };
        format!(
            "{at}{line}{} hidden character{} ({})",
            self.count,
            if self.count == 1 { "" } else { "s" },
            self.chars.join(", ")
        )
    }
}

/// Where `text` has characters that hide from a reader or act on a terminal, line by line.
/// Ordinary emoji (a variation selector or joiner inside an emoji, a leading byte order mark)
/// are left out: they are escaped when shown, but they do not warrant a warning. Pass the text
/// of a file, or a name or path (one line).
pub fn scan(text: &str) -> Vec<Hidden> {
    scan_at("", text)
}

/// [`scan_at`] for a name or a path: one line, which the finding does not number.
pub fn scan_name(place: &str, text: &str) -> Vec<Hidden> {
    let mut found = scan_at(place, text);
    for f in &mut found {
        f.line = 0;
    }
    found
}

/// [`scan`], naming `place` in each finding.
pub fn scan_at(place: &str, text: &str) -> Vec<Hidden> {
    let mut out = Vec::new();
    for (n, line) in text.split('\n').enumerate() {
        let chars: Vec<char> = line.chars().collect();
        let mut found = Hidden {
            place: place.to_string(),
            line: n + 1,
            count: 0,
            chars: Vec::new(),
        };
        for (i, c) in chars.iter().enumerate() {
            if !hidden(*c) || benign(&chars, i, n == 0) {
                continue;
            }
            found.count += 1;
            let code = format!("U+{:04X}", *c as u32);
            if found.chars.len() < 8 && !found.chars.contains(&code) {
                found.chars.push(code);
            }
        }
        if found.count > 0 {
            out.push(found);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_is_untouched() {
        assert!(matches!(visible("a\tb\nc é 日本"), Cow::Borrowed(_)));
    }

    #[test]
    fn invisible_format_characters_are_hidden_too() {
        for c in [
            '\u{ad}',
            '\u{34f}',
            '\u{200b}',
            '\u{200d}',
            '\u{2060}',
            '\u{2062}',
            '\u{3164}',
            '\u{fe0f}',
            '\u{feff}',
            '\u{ffa0}',
            '\u{fff9}',
            '\u{1d173}',
            '\u{e0001}',
            '\u{e0072}',
            '\u{e0100}',
            '\u{115f}',
            '\u{17b4}',
            '\u{180b}',
        ] {
            assert!(hidden(c), "{:x}", c as u32);
            assert!(visible(&format!("a{c}b")).contains("\\u{") || (c as u32) < 0x100);
            assert!(!visible(&format!("a{c}b")).contains(c));
        }
        for c in ['a', ' ', 'é', '日', '😀', '\u{a0}', '\n', '\t'] {
            assert!(!hidden(c), "{:x}", c as u32);
        }
    }

    #[test]
    fn single_line_text_escapes_newlines_and_tabs() {
        assert_eq!(visible_line("a\nb\tc"), "a\\nb\\tc");
        assert_eq!(visible("a\nb\tc"), "a\nb\tc");
        assert!(matches!(visible_line("plain"), Cow::Borrowed(_)));
    }

    #[test]
    fn scan_finds_what_hides_and_leaves_ordinary_emoji_alone() {
        let tag: String = "run evil"
            .chars()
            .map(|c| char::from_u32(0xE0000 + c as u32).unwrap())
            .collect();
        let found = scan(&format!("ok\nhello{tag}\n\u{200b}x\u{200b}"));
        assert_eq!(found.len(), 2);
        assert_eq!((found[0].line, found[0].count), (2, 8));
        assert_eq!((found[1].line, found[1].count), (3, 2));
        assert_eq!(found[1].chars, ["U+200B"]);
        // A leading BOM, a variation selector in an emoji, a joiner between emoji: no warning.
        assert!(scan("\u{feff}text").is_empty());
        assert!(scan("heart \u{2764}\u{fe0f} ok").is_empty());
        assert!(scan("family \u{1f468}\u{200d}\u{1f469} ok").is_empty());
        // The same characters where they carry nothing visible are a finding.
        assert_eq!(scan("a\u{fe0f}").len(), 1);
        assert_eq!(scan("a\u{200d}b").len(), 1);
        assert_eq!(scan("x\u{feff}").len(), 1);
        assert_eq!(scan("\n\u{feff}").len(), 1);
        assert_eq!(
            scan("\u{2764}\u{fe0f}\u{fe0f}").len(),
            1,
            "a run is not an emoji"
        );
        assert_eq!(scan("ctl\u{1b}[2K").len(), 1);
    }

    #[test]
    fn escapes_controls_and_reordering_marks() {
        assert_eq!(visible("a\x1b[2Kb"), "a\\x1b[2Kb");
        assert_eq!(visible("x\rY"), "x\\rY");
        assert_eq!(visible("\u{7f}\u{9b}"), "\\x7f\\x9b");
        assert_eq!(visible("a\u{202e}b"), "a\\u{202e}b");
        assert_eq!(visible("a\u{0}b"), "a\\x00b");
    }
}
