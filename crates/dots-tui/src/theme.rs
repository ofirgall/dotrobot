//! Color tokens and state symbols, the same vocabulary as the text renderers (UX §3). Panels
//! never pick colors: they tag spans with a [`Tok`], and the palette maps it for the terminal
//! (truecolor per theme, 16 colors, or none under `NO_COLOR`).

use dots_core::{State, Tone};
use ratatui::style::{Color, Modifier, Style};

/// How much color the terminal gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorMode {
    /// `NO_COLOR` or `--color never`: no colors at all; focus is drawn reversed.
    None,
    /// 16 colors.
    Basic,
    /// Truecolor, tuned for the background.
    #[default]
    Rich,
}

/// The terminal background, for the truecolor palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeKind {
    #[default]
    Dark,
    Light,
}

/// A semantic token (UX §3.1) plus `Text`, the terminal's default foreground.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tok {
    Text,
    Ok,
    Warn,
    Err,
    Info,
    Accent,
    Muted,
    Hint,
    /// A color an external previewer chose (kept as it is; dropped without color).
    Fg(Color),
}

impl From<Tone> for Tok {
    fn from(t: Tone) -> Tok {
        match t {
            Tone::Ok => Tok::Ok,
            Tone::Warn => Tok::Warn,
            Tone::Err => Tok::Err,
            Tone::Info => Tok::Info,
            Tone::Accent => Tok::Accent,
            Tone::Muted => Tok::Muted,
            Tone::Hint => Tok::Hint,
        }
    }
}

type Rgb = (u8, u8, u8);

/// `(dark rgb, light rgb, 16-color)` per token; the same values as `dots-ui`'s theme.
fn rgb(tok: Tok) -> Option<(Rgb, Rgb, Color)> {
    Some(match tok {
        Tok::Text | Tok::Fg(_) => return None,
        Tok::Ok => ((0x7e, 0xe7, 0x87), (0x1a, 0x7f, 0x37), Color::Green),
        Tok::Warn => ((0xe3, 0xb3, 0x41), (0x9a, 0x67, 0x00), Color::Yellow),
        Tok::Err => ((0xff, 0x7b, 0x72), (0xcf, 0x22, 0x2e), Color::Red),
        Tok::Info => ((0x79, 0xc0, 0xff), (0x09, 0x69, 0xda), Color::Blue),
        Tok::Accent => ((0xd2, 0xa8, 0xff), (0x82, 0x50, 0xdf), Color::Magenta),
        Tok::Muted => ((0x8b, 0x94, 0x9e), (0x6e, 0x77, 0x81), Color::DarkGray),
        Tok::Hint => ((0x56, 0xd4, 0xdd), (0x0a, 0x7f, 0x8a), Color::Cyan),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Palette {
    pub color: ColorMode,
    pub theme: ThemeKind,
}

impl Palette {
    pub fn new(color: ColorMode, theme: ThemeKind) -> Palette {
        Palette { color, theme }
    }

    pub fn style(&self, tok: Tok, bold: bool) -> Style {
        let mut s = Style::default();
        if bold {
            s = s.add_modifier(Modifier::BOLD);
        }
        if let Tok::Fg(c) = tok {
            return if self.color == ColorMode::None {
                s
            } else {
                s.fg(c)
            };
        }
        let Some((dark, light, basic)) = rgb(tok) else {
            return s;
        };
        match self.color {
            ColorMode::None => {
                // Secondary text stays secondary without color.
                if tok == Tok::Muted {
                    s = s.add_modifier(Modifier::DIM);
                }
                s
            }
            ColorMode::Basic => s.fg(basic),
            ColorMode::Rich => {
                let (r, g, b) = if self.theme == ThemeKind::Dark {
                    dark
                } else {
                    light
                };
                s.fg(Color::Rgb(r, g, b))
            }
        }
    }

    /// The highlighted row of the focused column.
    pub fn focus(&self) -> Style {
        match self.color {
            ColorMode::None | ColorMode::Basic => Style::default().add_modifier(Modifier::REVERSED),
            ColorMode::Rich => Style::default().bg(match self.theme {
                ThemeKind::Dark => Color::Rgb(0x26, 0x3d, 0x5a),
                ThemeKind::Light => Color::Rgb(0xd6, 0xe6, 0xf7),
            }),
        }
    }

    /// The highlighted row of a column without focus.
    pub fn selected(&self) -> Style {
        match self.color {
            ColorMode::None | ColorMode::Basic => Style::default().add_modifier(Modifier::BOLD),
            ColorMode::Rich => Style::default().bg(match self.theme {
                ThemeKind::Dark => Color::Rgb(0x22, 0x27, 0x2e),
                ThemeKind::Light => Color::Rgb(0xea, 0xee, 0xf2),
            }),
        }
    }

    /// Overlay surfaces (menus, dialogs, help).
    pub fn overlay(&self) -> Style {
        match self.color {
            ColorMode::None | ColorMode::Basic => Style::default(),
            ColorMode::Rich => Style::default().bg(match self.theme {
                ThemeKind::Dark => Color::Rgb(0x16, 0x1b, 0x22),
                ThemeKind::Light => Color::Rgb(0xf6, 0xf8, 0xfa),
            }),
        }
    }

    /// The `dots` badge, the only background fill of the text UI (UX §4.1).
    pub fn badge(&self) -> Style {
        let s = self.style(Tok::Accent, true);
        match self.color {
            ColorMode::Rich => s.bg(match self.theme {
                ThemeKind::Dark => Color::Rgb(0x2d, 0x23, 0x3d),
                ThemeKind::Light => Color::Rgb(0xee, 0xe6, 0xfb),
            }),
            _ => s,
        }
    }
}

/// The state symbol (unicode, or ascii when the locale is not UTF-8).
pub fn state_symbol(s: State, ascii: bool) -> &'static str {
    let (u, a) = match s {
        State::Ok => ("✓", "[ok]"),
        State::Outdated => ("↑", "[up]"),
        State::Drift => ("≠", "[!=]"),
        State::Modified => ("✎", "[mod]"),
        State::Pending => ("○", "[ ]"),
        State::Done => ("●", "[x]"),
        State::Missing => ("✗", "[--]"),
        State::Failed => ("✗", "[FAIL]"),
        State::Conflict => ("↯", "[!!]"),
        State::Orphan => ("◌", "[orph]"),
        State::NotApplicable => ("·", "[n/a]"),
        State::Running => ("…", "[..]"),
        State::Skipped => ("⊘", "[skip]"),
        State::Unmanaged => ("?", "[?]"),
        State::Excluded => ("⊖", "[excl]"),
        State::PendingRestart => ("↻", "[rst]"),
        State::BlockedByPolicy => ("⊗", "[blk]"),
        State::Stale => ("≈", "[old]"),
        State::Dangling => ("∅", "[dang]"),
        State::ForeignEntries => ("↯", "[!!]"),
        State::Tampered => ("‼", "[TAMP]"),
        State::Auto => ("↺", "[auto]"),
        State::Unknown => ("?", "[?]"),
    };
    if ascii { a } else { u }
}

/// The state word as lists show it: the shared word, shortened where it is long
/// (`pending-restart` is `restart`).
pub fn short_word(s: State) -> &'static str {
    match s {
        State::PendingRestart => "restart",
        State::BlockedByPolicy => "blocked",
        State::ForeignEntries => "foreign",
        other => other.word(),
    }
}

/// `▲`, the warning callout.
pub fn callout(ascii: bool) -> &'static str {
    if ascii { "[!]" } else { "▲" }
}

/// `→`, the hint arrow.
pub fn arrow(ascii: bool) -> &'static str {
    if ascii { "->" } else { "→" }
}

pub fn ellipsis(ascii: bool) -> &'static str {
    if ascii { "..." } else { "…" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_color_draws_no_colors() {
        let p = Palette::new(ColorMode::None, ThemeKind::Dark);
        for tok in [Tok::Ok, Tok::Warn, Tok::Err, Tok::Accent, Tok::Hint] {
            assert_eq!(p.style(tok, false).fg, None);
        }
        assert_eq!(p.focus().bg, None);
        assert!(p.focus().add_modifier.contains(Modifier::REVERSED));
    }

    #[test]
    fn rich_follows_the_theme() {
        let dark = Palette::new(ColorMode::Rich, ThemeKind::Dark);
        let light = Palette::new(ColorMode::Rich, ThemeKind::Light);
        assert_eq!(
            dark.style(Tok::Ok, false).fg,
            Some(Color::Rgb(0x7e, 0xe7, 0x87))
        );
        assert_eq!(
            light.style(Tok::Ok, false).fg,
            Some(Color::Rgb(0x1a, 0x7f, 0x37))
        );
    }
}
