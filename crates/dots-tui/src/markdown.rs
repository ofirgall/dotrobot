//! The built-in markdown renderer for previews: headings, lists, emphasis, inline code, code
//! blocks and links. (An external previewer, `ui.toml` `previewer.markdown`, comes later.)

use crate::model::{Line, Span};
use crate::theme::Tok;

pub fn render(text: &str, ascii: bool) -> Vec<Line> {
    let mut out = Vec::new();
    let mut in_code = false;
    for raw in text.lines() {
        let line = raw.trim_end();
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            out.push(Line::new(vec![Span::hint(format!("  {line}"))]));
            continue;
        }
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        if let Some(h) = trimmed.strip_prefix('#') {
            let title = h.trim_start_matches('#').trim();
            out.push(Line::new(vec![Span::plain(title).bold()]));
            continue;
        }
        let (bullet, rest) = if let Some(r) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            (
                format!("{}{} ", " ".repeat(indent), if ascii { "-" } else { "•" }),
                r,
            )
        } else if let Some((n, r)) = ordered(trimmed) {
            (format!("{}{n}. ", " ".repeat(indent)), r)
        } else {
            (" ".repeat(indent), trimmed)
        };
        let mut spans = Vec::new();
        if !bullet.is_empty() {
            spans.push(Span::muted(bullet));
        }
        spans.extend(inline(rest));
        out.push(Line::new(spans));
    }
    out
}

fn ordered(s: &str) -> Option<(&str, &str)> {
    let end = s.find(|c: char| !c.is_ascii_digit())?;
    if end == 0 {
        return None;
    }
    let rest = s[end..].strip_prefix(". ")?;
    Some((&s[..end], rest))
}

/// `code`, **bold**, *emphasis* (shown plain: no italics, UX §3.1) and [links](url).
fn inline(text: &str) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut buf = String::new();
    let mut i = 0;
    let flush = |buf: &mut String, spans: &mut Vec<Span>| {
        if !buf.is_empty() {
            spans.push(Span::plain(std::mem::take(buf)));
        }
    };
    while i < text.len() {
        let rest = &text[i..];
        if let Some(r) = rest.strip_prefix('`')
            && let Some(end) = r.find('`')
        {
            flush(&mut buf, &mut spans);
            spans.push(Span::new(&r[..end], Tok::Hint));
            i += end + 2;
            continue;
        }
        if let Some(r) = rest.strip_prefix("**")
            && let Some(end) = r.find("**")
        {
            flush(&mut buf, &mut spans);
            spans.push(Span::plain(&r[..end]).bold());
            i += end + 4;
            continue;
        }
        if rest.starts_with('[')
            && let (Some(close), Some(open)) = (rest.find("]("), rest.find(')'))
            && close < open
        {
            flush(&mut buf, &mut spans);
            spans.push(Span::accent(&rest[1..close]));
            spans.push(Span::muted(format!(" ({})", &rest[close + 2..open])));
            i += open + 1;
            continue;
        }
        let c = rest.chars().next().unwrap_or(' ');
        buf.push(c);
        i += c.len_utf8();
    }
    flush(&mut buf, &mut spans);
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_the_common_forms() {
        let lines = render(
            "# Grant access\n1. `open -a X`\n2. Enable **Input Monitoring** in [Settings](x-apple:y).\n- item\n",
            false,
        );
        let text: Vec<String> = lines.iter().map(Line::text).collect();
        assert_eq!(
            text,
            vec![
                "Grant access",
                "1. open -a X",
                "2. Enable Input Monitoring in Settings (x-apple:y).",
                "• item",
            ]
        );
        assert!(
            lines[1]
                .spans
                .iter()
                .any(|s| s.tok == Tok::Hint && s.text == "open -a X")
        );
        assert!(
            lines[2]
                .spans
                .iter()
                .any(|s| s.bold && s.text == "Input Monitoring")
        );
    }
}
