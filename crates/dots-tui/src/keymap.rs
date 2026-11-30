//! Key bindings as data (design D7): the code refers to named [`Action`]s; a [`Keymap`] maps keys
//! to them, from the defaults merged with `ui.toml` `[keys]` overrides.

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    MoveDown,
    MoveUp,
    Back,
    Open,
    Top,
    Bottom,
    PageDown,
    PageUp,
    PreviewDown,
    PreviewUp,
    NextSection,
    PrevSection,
    Filter,
    NextMatch,
    PrevMatch,
    Command,
    Menu,
    Help,
    Quit,
    Tick,
    Skip,
    Check,
    Refresh,
    RefreshAll,
    Apply,
    Upgrade,
    Diff,
    Edit,
    Adopt,
    Pager,
    OpenLink,
    /// Jump to the n-th view (0-based).
    View(u8),
}

impl Action {
    pub const ALL: [Action; 40] = [
        Action::MoveDown,
        Action::MoveUp,
        Action::Back,
        Action::Open,
        Action::Top,
        Action::Bottom,
        Action::PageDown,
        Action::PageUp,
        Action::PreviewDown,
        Action::PreviewUp,
        Action::NextSection,
        Action::PrevSection,
        Action::Filter,
        Action::NextMatch,
        Action::PrevMatch,
        Action::Command,
        Action::Menu,
        Action::Help,
        Action::Quit,
        Action::Tick,
        Action::Skip,
        Action::Check,
        Action::Refresh,
        Action::RefreshAll,
        Action::Apply,
        Action::Upgrade,
        Action::Diff,
        Action::Edit,
        Action::Adopt,
        Action::Pager,
        Action::OpenLink,
        Action::View(0),
        Action::View(1),
        Action::View(2),
        Action::View(3),
        Action::View(4),
        Action::View(5),
        Action::View(6),
        Action::View(7),
        Action::View(8),
    ];

    /// The name used in `ui.toml` `[keys]`.
    pub fn name(self) -> String {
        let s = match self {
            Action::MoveDown => "move_down",
            Action::MoveUp => "move_up",
            Action::Back => "back",
            Action::Open => "open",
            Action::Top => "top",
            Action::Bottom => "bottom",
            Action::PageDown => "page_down",
            Action::PageUp => "page_up",
            Action::PreviewDown => "preview_down",
            Action::PreviewUp => "preview_up",
            Action::NextSection => "next_section",
            Action::PrevSection => "prev_section",
            Action::Filter => "filter",
            Action::NextMatch => "next_match",
            Action::PrevMatch => "prev_match",
            Action::Command => "command",
            Action::Menu => "menu",
            Action::Help => "help",
            Action::Quit => "quit",
            Action::Tick => "tick",
            Action::Skip => "skip",
            Action::Check => "check",
            Action::Refresh => "refresh",
            Action::RefreshAll => "refresh_all",
            Action::Apply => "apply",
            Action::Upgrade => "upgrade",
            Action::Diff => "diff",
            Action::Edit => "edit",
            Action::Adopt => "adopt",
            Action::Pager => "pager",
            Action::OpenLink => "open_link",
            Action::View(n) => return format!("view_{}", n + 1),
        };
        s.to_string()
    }

    pub fn from_name(name: &str) -> Option<Action> {
        Action::ALL.into_iter().find(|a| a.name() == name)
    }

    /// One line for the help overlay.
    pub fn describe(self) -> String {
        let s = match self {
            Action::MoveDown => "Move down",
            Action::MoveUp => "Move up",
            Action::Back => "Go back (columns shift right)",
            Action::Open => "Open the highlighted item (columns shift left)",
            Action::Top => "First row",
            Action::Bottom => "Last row",
            Action::PageDown => "Half a page down",
            Action::PageUp => "Half a page up",
            Action::PreviewDown => "Scroll the preview down",
            Action::PreviewUp => "Scroll the preview up",
            Action::NextSection => "Next section",
            Action::PrevSection => "Previous section",
            Action::Filter => "Filter the list",
            Action::NextMatch => "Next match",
            Action::PrevMatch => "Previous match",
            Action::Command => "Run a dots command (CLI syntax)",
            Action::Menu => "Actions for the highlighted item",
            Action::Help => "This help",
            Action::Quit => "Quit (Esc closes, clears the filter and goes back first)",
            Action::Tick => "Tick a todo off, or back on",
            Action::Skip => "Skip a todo",
            Action::Check => "Run the todo self-checks",
            Action::Refresh => "Refresh this panel",
            Action::RefreshAll => "Refresh everything (ignores caches)",
            Action::Apply => "Apply the highlighted package",
            Action::Upgrade => "Upgrade the highlighted package",
            Action::Diff => "Show the difference",
            Action::Edit => "Edit in $EDITOR",
            Action::Adopt => "Adopt the file's current content",
            Action::Pager => "Read the preview in the pager",
            Action::OpenLink => "Open a link of the highlighted todo",
            Action::View(n) => {
                return format!(
                    "Go to {}",
                    crate::nav::ViewId::ALL
                        .get(n as usize)
                        .map_or("?", |v| v.title())
                );
            }
        };
        s.to_string()
    }
}

/// A key with its modifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Key {
    pub code: KeyCode,
    pub mods: KeyModifiers,
}

impl Key {
    pub const fn new(code: KeyCode, mods: KeyModifiers) -> Key {
        Key { code, mods }
    }
    pub const fn plain(code: KeyCode) -> Key {
        Key::new(code, KeyModifiers::NONE)
    }
    pub const fn ch(c: char) -> Key {
        Key::plain(KeyCode::Char(c))
    }
    pub const fn ctrl(c: char) -> Key {
        Key::new(KeyCode::Char(c), KeyModifiers::CONTROL)
    }
    pub const fn shift(code: KeyCode) -> Key {
        Key::new(code, KeyModifiers::SHIFT)
    }

    /// The key of a terminal event, normalized: `Shift` is folded into characters (`G`, `?`),
    /// and `BackTab` never carries it.
    pub fn from_event(ev: &KeyEvent) -> Key {
        let mut mods =
            ev.modifiers & (KeyModifiers::CONTROL | KeyModifiers::SHIFT | KeyModifiers::ALT);
        let code = match ev.code {
            KeyCode::Char(c) => {
                mods.remove(KeyModifiers::SHIFT);
                if mods.contains(KeyModifiers::CONTROL) {
                    KeyCode::Char(c.to_ascii_lowercase())
                } else {
                    KeyCode::Char(c)
                }
            }
            KeyCode::BackTab => {
                mods.remove(KeyModifiers::SHIFT);
                KeyCode::BackTab
            }
            c => c,
        };
        Key { code, mods }
    }

    /// Parse `x`, `G`, `ctrl-r`, `shift-down`, `enter`, `space`, `tab`, `backtab`, `pgdn`, ...
    pub fn parse(spec: &str) -> Option<Key> {
        let spec = spec.trim();
        if spec.is_empty() {
            return None;
        }
        // A single character, including `-` itself.
        let mut chars = spec.chars();
        if let (Some(c), None) = (chars.next(), chars.next()) {
            return Some(Key::ch(c));
        }
        let mut mods = KeyModifiers::NONE;
        let mut rest = spec;
        loop {
            let lower = rest.to_ascii_lowercase();
            let (m, len) = if lower.starts_with("ctrl-") {
                (KeyModifiers::CONTROL, 5)
            } else if lower.starts_with("c-") {
                (KeyModifiers::CONTROL, 2)
            } else if lower.starts_with("shift-") {
                (KeyModifiers::SHIFT, 6)
            } else if lower.starts_with("s-") {
                (KeyModifiers::SHIFT, 2)
            } else if lower.starts_with("alt-") {
                (KeyModifiers::ALT, 4)
            } else if lower.starts_with("a-") || lower.starts_with("m-") {
                (KeyModifiers::ALT, 2)
            } else {
                break;
            };
            mods |= m;
            rest = &rest[len..];
        }
        let mut chars = rest.chars();
        let code = match (chars.next(), chars.next()) {
            (Some(c), None) => {
                if mods.contains(KeyModifiers::SHIFT) && c.is_ascii_alphabetic() {
                    mods.remove(KeyModifiers::SHIFT);
                    KeyCode::Char(c.to_ascii_uppercase())
                } else if mods.contains(KeyModifiers::CONTROL) {
                    KeyCode::Char(c.to_ascii_lowercase())
                } else {
                    KeyCode::Char(c)
                }
            }
            (None, _) => return None,
            _ => match rest.to_ascii_lowercase().as_str() {
                "enter" | "return" | "cr" => KeyCode::Enter,
                "esc" | "escape" => KeyCode::Esc,
                "tab" => KeyCode::Tab,
                "backtab" => KeyCode::BackTab,
                "space" => KeyCode::Char(' '),
                "backspace" | "bs" => KeyCode::Backspace,
                "delete" | "del" => KeyCode::Delete,
                "up" => KeyCode::Up,
                "down" => KeyCode::Down,
                "left" => KeyCode::Left,
                "right" => KeyCode::Right,
                "home" => KeyCode::Home,
                "end" => KeyCode::End,
                "pgup" | "pageup" => KeyCode::PageUp,
                "pgdn" | "pagedown" => KeyCode::PageDown,
                f if f.starts_with('f') => {
                    KeyCode::F(f[1..].parse().ok().filter(|n| (1..=12).contains(n))?)
                }
                _ => return None,
            },
        };
        if code == KeyCode::Tab && mods == KeyModifiers::SHIFT {
            return Some(Key::plain(KeyCode::BackTab));
        }
        Some(Key { code, mods })
    }

    /// How the key is shown in the footer and help.
    pub fn label(&self) -> String {
        let base = match self.code {
            KeyCode::Char(' ') => "Space".to_string(),
            KeyCode::Char(c) => c.to_string(),
            KeyCode::Enter => "Enter".into(),
            KeyCode::Esc => "Esc".into(),
            KeyCode::Tab => "Tab".into(),
            KeyCode::BackTab => "Shift-Tab".into(),
            KeyCode::Backspace => "Backspace".into(),
            KeyCode::Delete => "Del".into(),
            KeyCode::Up => "Up".into(),
            KeyCode::Down => "Down".into(),
            KeyCode::Left => "Left".into(),
            KeyCode::Right => "Right".into(),
            KeyCode::Home => "Home".into(),
            KeyCode::End => "End".into(),
            KeyCode::PageUp => "PgUp".into(),
            KeyCode::PageDown => "PgDn".into(),
            KeyCode::F(n) => format!("F{n}"),
            other => format!("{other:?}"),
        };
        let mut out = String::new();
        if self.mods.contains(KeyModifiers::CONTROL) {
            out.push_str("Ctrl-");
        }
        if self.mods.contains(KeyModifiers::ALT) {
            out.push_str("Alt-");
        }
        if self.mods.contains(KeyModifiers::SHIFT) {
            out.push_str("Shift-");
        }
        out.push_str(&base);
        out
    }
}

/// The default bindings (design D7, the `tui` keyboard requirement).
pub fn defaults() -> Vec<(Action, Vec<Key>)> {
    use KeyCode::*;
    let mut v = vec![
        (Action::MoveDown, vec![Key::ch('j'), Key::plain(Down)]),
        (Action::MoveUp, vec![Key::ch('k'), Key::plain(Up)]),
        (
            Action::Back,
            vec![Key::ch('h'), Key::plain(Left), Key::plain(Backspace)],
        ),
        (
            Action::Open,
            vec![Key::ch('l'), Key::plain(Right), Key::plain(Enter)],
        ),
        (Action::Top, vec![Key::ch('g'), Key::plain(Home)]),
        (Action::Bottom, vec![Key::ch('G'), Key::plain(End)]),
        (Action::PageDown, vec![Key::ctrl('d'), Key::plain(PageDown)]),
        (Action::PageUp, vec![Key::ctrl('u'), Key::plain(PageUp)]),
        (Action::PreviewDown, vec![Key::ch('J'), Key::shift(Down)]),
        (Action::PreviewUp, vec![Key::ch('K'), Key::shift(Up)]),
        (Action::NextSection, vec![Key::plain(Tab)]),
        (Action::PrevSection, vec![Key::plain(BackTab)]),
        (Action::Filter, vec![Key::ch('/')]),
        (Action::NextMatch, vec![Key::ch('n')]),
        (Action::PrevMatch, vec![Key::ch('N')]),
        (Action::Command, vec![Key::ch(':')]),
        (Action::Menu, vec![Key::ch('.')]),
        (Action::Help, vec![Key::ch('?')]),
        (Action::Quit, vec![Key::ch('q'), Key::plain(Esc)]),
        (Action::Tick, vec![Key::ch(' ')]),
        (Action::Skip, vec![Key::ch('s')]),
        (Action::Check, vec![Key::ch('c')]),
        (Action::Refresh, vec![Key::ch('r')]),
        (Action::RefreshAll, vec![Key::ctrl('r')]),
        (Action::Apply, vec![Key::ch('a')]),
        (Action::Upgrade, vec![Key::ch('u')]),
        (Action::Diff, vec![Key::ch('d')]),
        (Action::Edit, vec![Key::ch('e')]),
        (Action::Adopt, vec![Key::ch('A')]),
        (Action::Pager, vec![Key::ch('p')]),
        (Action::OpenLink, vec![Key::ch('o')]),
    ];
    for n in 0..9u8 {
        v.push((Action::View(n), vec![Key::ch(char::from(b'1' + n))]));
    }
    v
}

#[derive(Debug, Clone)]
pub struct Keymap {
    /// Per action, its keys (first one is shown in the footer).
    bindings: Vec<(Action, Vec<Key>)>,
    /// Problems with the overrides, for display; the defaults stay in place for those.
    pub errors: Vec<String>,
}

impl Default for Keymap {
    fn default() -> Keymap {
        Keymap {
            bindings: defaults(),
            errors: Vec::new(),
        }
    }
}

impl Keymap {
    /// The defaults with `[keys]` overrides (`action = "key"`, several keys separated by spaces).
    /// An override replaces the action's keys and takes them away from any other action.
    pub fn with_overrides(overrides: &[(String, String)]) -> Keymap {
        let mut map = Keymap::default();
        for (name, spec) in overrides {
            let Some(action) = Action::from_name(name.trim()) else {
                map.errors.push(format!(
                    "[keys]: there is no action named `{name}` (see `?` for the list); ignored"
                ));
                continue;
            };
            let mut keys = Vec::new();
            let mut bad = None;
            for part in spec.split_whitespace() {
                match Key::parse(part) {
                    Some(k) => keys.push(k),
                    None => bad = Some(part.to_string()),
                }
            }
            if spec.trim().is_empty() {
                bad = Some(String::new());
            }
            if let Some(b) = bad {
                map.errors.push(format!(
                    "[keys]: `{b}` is not a key (for {name}); the default is kept"
                ));
                continue;
            }
            for (a, ks) in &mut map.bindings {
                if *a != action {
                    ks.retain(|k| !keys.contains(k));
                }
            }
            if let Some((_, ks)) = map.bindings.iter_mut().find(|(a, _)| *a == action) {
                *ks = keys;
            }
        }
        map
    }

    pub fn lookup(&self, key: Key) -> Option<Action> {
        self.bindings
            .iter()
            .find(|(_, ks)| ks.contains(&key))
            .map(|(a, _)| *a)
    }

    pub fn action_for(&self, ev: &KeyEvent) -> Option<Action> {
        if ev.kind == KeyEventKind::Release {
            return None;
        }
        self.lookup(Key::from_event(ev))
    }

    pub fn keys(&self, action: Action) -> &[Key] {
        self.bindings
            .iter()
            .find(|(a, _)| *a == action)
            .map_or(&[], |(_, ks)| ks.as_slice())
    }

    /// The first key of an action, as shown (`""` when unbound).
    pub fn label(&self, action: Action) -> String {
        self.keys(action)
            .first()
            .map(Key::label)
            .unwrap_or_default()
    }

    /// All keys of an action, as shown in help (`j Down`).
    pub fn labels(&self, action: Action) -> String {
        self.keys(action)
            .iter()
            .map(Key::label)
            .collect::<Vec<_>>()
            .join(" ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, mods)
    }

    #[test]
    fn arrows_and_vim_keys_are_the_same() {
        let k = Keymap::default();
        assert_eq!(
            k.action_for(&ev(KeyCode::Char('j'), KeyModifiers::NONE)),
            Some(Action::MoveDown)
        );
        assert_eq!(
            k.action_for(&ev(KeyCode::Down, KeyModifiers::NONE)),
            Some(Action::MoveDown)
        );
        assert_eq!(
            k.action_for(&ev(KeyCode::Char('G'), KeyModifiers::SHIFT)),
            Some(Action::Bottom)
        );
        assert_eq!(
            k.action_for(&ev(KeyCode::Down, KeyModifiers::SHIFT)),
            Some(Action::PreviewDown)
        );
        assert_eq!(
            k.action_for(&ev(KeyCode::BackTab, KeyModifiers::SHIFT)),
            Some(Action::PrevSection)
        );
        assert_eq!(
            k.action_for(&ev(KeyCode::Char('r'), KeyModifiers::CONTROL)),
            Some(Action::RefreshAll)
        );
        assert_eq!(
            k.action_for(&ev(KeyCode::Char('3'), KeyModifiers::NONE)),
            Some(Action::View(2))
        );
    }

    #[test]
    fn every_action_has_a_unique_name() {
        let names: std::collections::HashSet<String> =
            Action::ALL.iter().map(|a| a.name()).collect();
        assert_eq!(names.len(), Action::ALL.len());
        for a in Action::ALL {
            assert_eq!(Action::from_name(&a.name()), Some(a));
        }
    }

    #[test]
    fn rebinding_tick() {
        let k = Keymap::with_overrides(&[("tick".into(), "x".into())]);
        assert!(k.errors.is_empty(), "{:?}", k.errors);
        assert_eq!(k.lookup(Key::ch('x')), Some(Action::Tick));
        assert_eq!(k.lookup(Key::ch(' ')), None);
        assert_eq!(k.label(Action::Tick), "x");
    }

    #[test]
    fn a_rebound_key_leaves_its_old_action() {
        let k = Keymap::with_overrides(&[
            ("quit".into(), "x ctrl-c".into()),
            ("refresh".into(), "q".into()),
        ]);
        assert_eq!(k.lookup(Key::ch('q')), Some(Action::Refresh));
        assert_eq!(k.lookup(Key::ctrl('c')), Some(Action::Quit));
        assert_eq!(k.keys(Action::Quit), &[Key::ch('x'), Key::ctrl('c')]);
    }

    #[test]
    fn bad_overrides_are_reported_and_defaults_kept() {
        let k = Keymap::with_overrides(&[
            ("tickle".into(), "x".into()),
            ("tick".into(), "ctrl-".into()),
            ("skip".into(), "hyper-s".into()),
        ]);
        assert_eq!(k.errors.len(), 3, "{:?}", k.errors);
        assert!(k.errors[0].contains("tickle"));
        assert!(k.errors[1].contains("ctrl-"));
        assert_eq!(k.lookup(Key::ch(' ')), Some(Action::Tick));
        assert_eq!(k.lookup(Key::ch('s')), Some(Action::Skip));
    }

    #[test]
    fn key_specs() {
        assert_eq!(Key::parse("ctrl-r"), Some(Key::ctrl('r')));
        assert_eq!(Key::parse("C-R"), Some(Key::ctrl('r')));
        assert_eq!(Key::parse("shift-down"), Some(Key::shift(KeyCode::Down)));
        assert_eq!(Key::parse("shift-tab"), Some(Key::plain(KeyCode::BackTab)));
        assert_eq!(Key::parse("shift-g"), Some(Key::ch('G')));
        assert_eq!(Key::parse("space"), Some(Key::ch(' ')));
        assert_eq!(Key::parse("-"), Some(Key::ch('-')));
        assert_eq!(Key::parse("pgdn"), Some(Key::plain(KeyCode::PageDown)));
        assert_eq!(Key::parse("f5"), Some(Key::plain(KeyCode::F(5))));
        assert_eq!(Key::parse("f99"), None);
        assert_eq!(Key::parse("banana"), None);
        assert_eq!(Key::ctrl('r').label(), "Ctrl-r");
        assert_eq!(Key::shift(KeyCode::Down).label(), "Shift-Down");
    }
}
