//! Text with ANSI escapes (an external previewer's output) as styled lines. Only SGR is kept:
//! the foreground color (16, 256 and truecolor) and bold; dim becomes muted. Backgrounds,
//! italics, underline and every other escape (cursor moves, OSC titles and hyperlinks) are
//! dropped, so the output draws inside a column without moving anything.

use ratatui::style::Color;

use crate::model::{Line, Span};
use crate::theme::Tok;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Pen {
    fg: Option<Color>,
    bold: bool,
    dim: bool,
}

impl Pen {
    fn tok(&self) -> Tok {
        match self.fg {
            Some(c) => Tok::Fg(c),
            None if self.dim => Tok::Muted,
            None => Tok::Text,
        }
    }
}

/// Convert `text` to lines. Tabs become spaces (to the next multiple of 4); trailing blanks are
/// trimmed; other control characters are dropped.
pub fn to_lines(text: &str) -> Vec<Line> {
    let mut out = Vec::new();
    let mut pen = Pen::default();
    for raw in text.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        out.push(line(raw, &mut pen));
    }
    // A final newline does not make an extra line.
    if text.ends_with('\n') {
        out.pop();
    }
    out
}

fn line(raw: &str, pen: &mut Pen) -> Line {
    let mut spans: Vec<Span> = Vec::new();
    let mut buf = String::new();
    let mut col = 0usize;
    let mut chars = raw.chars().peekable();
    let flush = |buf: &mut String, spans: &mut Vec<Span>, pen: &Pen| {
        if buf.is_empty() {
            return;
        }
        let text = std::mem::take(buf);
        let mut s = Span::new(text, pen.tok());
        s.bold = pen.bold;
        // Join with the previous span when the style is the same.
        if let Some(last) = spans.last_mut()
            && last.tok == s.tok
            && last.bold == s.bold
        {
            last.text.push_str(&s.text);
            return;
        }
        spans.push(s);
    };
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.next() {
                Some('[') => {
                    // CSI: parameters, then one final byte in @..~.
                    let mut params = String::new();
                    let mut fin = None;
                    for d in chars.by_ref() {
                        if ('@'..='~').contains(&d) {
                            fin = Some(d);
                            break;
                        }
                        params.push(d);
                    }
                    if fin == Some('m') {
                        flush(&mut buf, &mut spans, pen);
                        sgr(&params, pen);
                    }
                }
                Some(']') => {
                    // OSC: up to BEL or ESC \.
                    while let Some(d) = chars.next() {
                        if d == '\u{7}' {
                            break;
                        }
                        if d == '\u{1b}' {
                            chars.next_if_eq(&'\\');
                            break;
                        }
                    }
                }
                // Other two-character escapes.
                _ => {}
            },
            '\t' => {
                let n = 4 - col % 4;
                buf.push_str(&" ".repeat(n));
                col += n;
            }
            c if c.is_control() => {}
            c => {
                buf.push(c);
                col += unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
            }
        }
    }
    flush(&mut buf, &mut spans, pen);
    // Trim trailing blanks.
    while let Some(last) = spans.last_mut() {
        let t = last.text.trim_end().len();
        if t == 0 {
            spans.pop();
        } else {
            last.text.truncate(t);
            break;
        }
    }
    Line::new(spans)
}

const BASIC: [Color; 8] = [
    Color::Black,
    Color::Red,
    Color::Green,
    Color::Yellow,
    Color::Blue,
    Color::Magenta,
    Color::Cyan,
    Color::Gray,
];
const BRIGHT: [Color; 8] = [
    Color::DarkGray,
    Color::LightRed,
    Color::LightGreen,
    Color::LightYellow,
    Color::LightBlue,
    Color::LightMagenta,
    Color::LightCyan,
    Color::White,
];

fn sgr(params: &str, pen: &mut Pen) {
    if params.is_empty() {
        *pen = Pen::default();
        return;
    }
    let ps: Vec<u16> = params
        .split([';', ':'])
        .map(|p| p.parse().unwrap_or(0))
        .collect();
    let mut i = 0;
    while i < ps.len() {
        match ps[i] {
            0 => *pen = Pen::default(),
            1 => pen.bold = true,
            2 => pen.dim = true,
            22 => {
                pen.bold = false;
                pen.dim = false;
            }
            n @ 30..=37 => pen.fg = Some(BASIC[(n - 30) as usize]),
            n @ 90..=97 => pen.fg = Some(BRIGHT[(n - 90) as usize]),
            39 => pen.fg = None,
            38 => match ps.get(i + 1) {
                Some(5) => {
                    if let Some(n) = ps.get(i + 2) {
                        pen.fg = Some(Color::Indexed(*n as u8));
                    }
                    i += 2;
                }
                Some(2) => {
                    if let (Some(r), Some(g), Some(b)) =
                        (ps.get(i + 2), ps.get(i + 3), ps.get(i + 4))
                    {
                        pen.fg = Some(Color::Rgb(*r as u8, *g as u8, *b as u8));
                    }
                    i += 4;
                }
                _ => {}
            },
            // Background colors are skipped with their arguments.
            48 => match ps.get(i + 1) {
                Some(5) => i += 2,
                Some(2) => i += 4,
                _ => {}
            },
            _ => {}
        }
        i += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(lines: &[Line]) -> Vec<String> {
        lines.iter().map(Line::text).collect()
    }

    #[test]
    fn plain_text_passes_through() {
        let l = to_lines("one\ntwo  \n\nthree\n");
        assert_eq!(text(&l), vec!["one", "two", "", "three"]);
        assert!(l[0].spans.iter().all(|s| s.tok == Tok::Text && !s.bold));
    }

    #[test]
    fn colors_and_bold() {
        let l = to_lines(
            "\u{1b}[1;31mError\u{1b}[0m: \u{1b}[38;5;208mwarm\u{1b}[39m and \u{1b}[38;2;1;2;3mrgb\u{1b}[m",
        );
        assert_eq!(text(&l), vec!["Error: warm and rgb"]);
        let s = &l[0].spans;
        assert_eq!(s[0].text, "Error");
        assert!(s[0].bold);
        assert_eq!(s[0].tok, Tok::Fg(Color::Red));
        assert_eq!(s[1].text, ": ");
        assert_eq!(s[1].tok, Tok::Text);
        assert_eq!(s[2].tok, Tok::Fg(Color::Indexed(208)));
        assert_eq!(s[4].tok, Tok::Fg(Color::Rgb(1, 2, 3)));
    }

    #[test]
    fn styles_carry_over_lines() {
        let l = to_lines("\u{1b}[32mgreen\nstill green\u{1b}[0m\nplain");
        assert_eq!(l[1].spans[0].tok, Tok::Fg(Color::Green));
        assert_eq!(l[2].spans[0].tok, Tok::Text);
    }

    #[test]
    fn other_escapes_and_backgrounds_are_dropped() {
        let l = to_lines(
            "\u{1b}]8;;https://x.y\u{1b}\\link\u{1b}]8;;\u{1b}\\ \u{1b}[2K\u{1b}[48;5;236mcode\u{1b}[0m\u{7}",
        );
        assert_eq!(text(&l), vec!["link code"]);
        assert!(l[0].spans.iter().all(|s| s.tok == Tok::Text));
    }

    #[test]
    fn dim_is_muted_and_tabs_expand() {
        let l = to_lines("\u{1b}[2mquiet\u{1b}[22m\tx");
        assert_eq!(l[0].spans[0].tok, Tok::Muted);
        assert_eq!(text(&l), vec!["quiet   x"]);
    }

    #[test]
    fn same_styles_merge() {
        let l = to_lines("\u{1b}[33ma\u{1b}[33mb\u{1b}[0m");
        assert_eq!(l[0].spans.len(), 1);
        assert_eq!(l[0].spans[0].text, "ab");
    }
}
