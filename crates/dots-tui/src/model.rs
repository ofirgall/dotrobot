//! What a panel hands the layout: a [`Pane`] of headline lines and sections of rows. Panels build
//! panes from report data only; the layout draws them (alignment, truncation, focus, scrolling).

use std::time::SystemTime;

use dots_core::State;

use crate::keymap::Action;
use crate::nav::Node;
use crate::theme::{Tok, state_symbol};

/// A piece of styled text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub tok: Tok,
    pub bold: bool,
    /// What a cell shows instead when its column is too narrow for `text` (a run's relative
    /// time without the date). Cells shrink to it before other cells give way.
    pub short: Option<String>,
    /// A cell the layout keeps whole (a category): the last cell, not this one, is cut when
    /// the line is short.
    pub keep: bool,
}

impl Span {
    pub fn new(text: impl Into<String>, tok: Tok) -> Span {
        Span {
            text: text.into(),
            tok,
            bold: false,
            short: None,
            keep: false,
        }
    }
    /// The layout cuts the last cell before it cuts this one.
    pub fn keep(mut self) -> Span {
        self.keep = true;
        self
    }
    /// The text to show when the cell is too narrow for the whole of it.
    pub fn or_short(mut self, text: impl Into<String>) -> Span {
        self.short = Some(text.into());
        self
    }
    /// The narrowest this cell gets before it is cut.
    pub fn min_width(&self) -> usize {
        self.short.as_deref().map_or_else(
            || self.width(),
            |s| unicode_width::UnicodeWidthStr::width(s).min(self.width()),
        )
    }
    pub fn plain(text: impl Into<String>) -> Span {
        Span::new(text, Tok::Text)
    }
    pub fn muted(text: impl Into<String>) -> Span {
        Span::new(text, Tok::Muted)
    }
    pub fn accent(text: impl Into<String>) -> Span {
        Span::new(text, Tok::Accent)
    }
    pub fn hint(text: impl Into<String>) -> Span {
        Span::new(text, Tok::Hint)
    }
    pub fn bold(mut self) -> Span {
        self.bold = true;
        self
    }
    /// Symbol and word in the state's color (never color alone). Lists use the short word
    /// (`restart` for `pending-restart`), the same one everywhere.
    pub fn state(s: State, ascii: bool) -> Span {
        Span::new(
            format!("{} {}", state_symbol(s, ascii), crate::theme::short_word(s)),
            s.tone().into(),
        )
    }
    pub fn width(&self) -> usize {
        unicode_width::UnicodeWidthStr::width(self.text.as_str())
    }
}

/// One line of styled text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Line {
    pub spans: Vec<Span>,
}

impl Line {
    pub fn new(spans: Vec<Span>) -> Line {
        Line { spans }
    }
    pub fn plain(text: impl Into<String>) -> Line {
        Line::new(vec![Span::plain(text)])
    }
    pub fn muted(text: impl Into<String>) -> Line {
        Line::new(vec![Span::muted(text)])
    }
    pub fn blank() -> Line {
        Line::default()
    }
    pub fn text(&self) -> String {
        self.spans.iter().map(|s| s.text.as_str()).collect()
    }
}

impl From<Span> for Line {
    fn from(s: Span) -> Line {
        Line::new(vec![s])
    }
}

/// An action offered for a row (or a whole pane). It is always a `dots` command (parity rule).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowAction {
    /// The key-bound action that triggers it directly (`Space` for tick), if any. Actions
    /// without one are only in the `.` menu and on the `:` command line.
    pub action: Option<Action>,
    pub label: String,
    pub argv: Vec<String>,
    /// Ask first, with "no" as the default (undo, remove, adopt over repo content).
    pub confirm: bool,
    /// Needs the terminal (apply, upgrade, `$EDITOR`): the TUI suspends and runs a child `dots`.
    pub terminal: bool,
    /// `argv` is another program (`$EDITOR <file>`), not a `dots` command. With `terminal` it
    /// gets the terminal; without it, it is started in the background (`open <url>`).
    pub program: bool,
    /// Text for the program's stdin (the pager).
    pub stdin: Option<String>,
}

impl RowAction {
    pub fn new(action: Option<Action>, label: impl Into<String>, argv: &[&str]) -> RowAction {
        RowAction {
            action,
            label: label.into(),
            argv: argv.iter().map(|s| s.to_string()).collect(),
            confirm: false,
            terminal: false,
            program: false,
            stdin: None,
        }
    }
    /// Another program, given the terminal (an editor).
    pub fn program(
        action: Option<Action>,
        label: impl Into<String>,
        argv: Vec<String>,
    ) -> RowAction {
        RowAction {
            action,
            label: label.into(),
            argv,
            confirm: false,
            terminal: true,
            program: true,
            stdin: None,
        }
    }
    /// Another program, started in the background (`open <url>`).
    pub fn detached(
        action: Option<Action>,
        label: impl Into<String>,
        argv: Vec<String>,
    ) -> RowAction {
        RowAction {
            terminal: false,
            ..RowAction::program(action, label, argv)
        }
    }
    /// Feed `text` to the program's stdin.
    pub fn stdin(mut self, text: String) -> RowAction {
        self.stdin = Some(text);
        self
    }
    pub fn confirm(mut self) -> RowAction {
        self.confirm = true;
        self
    }
    pub fn terminal(mut self) -> RowAction {
        self.terminal = true;
        self
    }
    /// The command this runs, as typed in a shell (`dots todo done x`).
    pub fn command_line(&self) -> String {
        if self.program {
            crate::cmdline::display(&self.argv)
        } else {
            format!("dots {}", crate::cmdline::display(&self.argv))
        }
    }
}

/// Where a "N more" row leads: a view, optionally with its list filtered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Jump {
    pub view: crate::nav::ViewId,
    pub filter: Option<String>,
    /// Open this item in the view (a failed run from Home opens in History).
    pub open: Option<Node>,
}

/// A selectable row.
#[derive(Debug, Clone, Default)]
pub struct Row {
    /// Stable identity inside the pane: the highlight follows it across refreshes.
    pub key: String,
    /// Cells, aligned with the other rows of the section.
    pub cells: Vec<Span>,
    /// Opening the row pushes this node (and the next column shows it).
    pub target: Option<Node>,
    /// Shown in the next column when there is no target.
    pub preview: Vec<Line>,
    pub actions: Vec<RowAction>,
    /// Drawn muted (a collapsed or inactive entry).
    pub dim: bool,
    /// The last cell (and the tail) wraps onto more lines instead of being cut.
    pub wrap: bool,
    /// Spans that follow the last cell (only drawn by wrapping rows).
    pub tail: Vec<Span>,
    /// Opening this row expands or collapses the group with this key.
    pub toggle: Option<String>,
    /// Opening this row goes to another view.
    pub jump: Option<Jump>,
}

impl Row {
    pub fn new(key: impl Into<String>, cells: Vec<Span>) -> Row {
        Row {
            key: key.into(),
            cells,
            ..Row::default()
        }
    }
    pub fn target(mut self, node: Node) -> Row {
        self.target = Some(node);
        self
    }
    pub fn preview(mut self, lines: Vec<Line>) -> Row {
        self.preview = lines;
        self
    }
    pub fn action(mut self, a: RowAction) -> Row {
        self.actions.push(a);
        self
    }
    pub fn dim(mut self) -> Row {
        self.dim = true;
        self
    }
    pub fn wrap(mut self) -> Row {
        self.wrap = true;
        self
    }
    /// Spans after the last cell; the row wraps.
    pub fn tail(mut self, spans: Vec<Span>) -> Row {
        self.tail = spans;
        self.wrap = true;
        self
    }
    pub fn toggle(mut self, key: impl Into<String>) -> Row {
        self.toggle = Some(key.into());
        self
    }
    pub fn jump(mut self, view: crate::nav::ViewId, filter: Option<&str>) -> Row {
        self.jump = Some(Jump {
            view,
            filter: filter.map(str::to_string),
            open: None,
        });
        self
    }
    /// Opening this row goes to `view` and opens `node` there (the row's `target` still fills
    /// the next column while it is highlighted).
    pub fn open_in(mut self, view: crate::nav::ViewId, node: Node) -> Row {
        self.jump = Some(Jump {
            view,
            filter: None,
            open: Some(node),
        });
        self
    }
    /// What `/` matches against.
    pub fn search_text(&self) -> String {
        self.cells
            .iter()
            .chain(self.tail.iter())
            .map(|c| c.text.as_str())
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    }
}

/// A titled group of rows (`Tab` moves between sections).
#[derive(Debug, Clone, Default)]
pub struct Section {
    pub title: String,
    /// Short summary after the title (`3 outdated`).
    pub summary: Vec<Span>,
    /// Lines between the title and the rows (not selectable).
    pub lines: Vec<Line>,
    pub rows: Vec<Row>,
}

impl Section {
    pub fn new(title: impl Into<String>) -> Section {
        Section {
            title: title.into(),
            ..Section::default()
        }
    }
    pub fn summary(mut self, spans: Vec<Span>) -> Section {
        self.summary = spans;
        self
    }
    pub fn line(mut self, l: impl Into<Line>) -> Section {
        self.lines.push(l.into());
        self
    }
    pub fn row(mut self, r: Row) -> Section {
        self.rows.push(r);
        self
    }
    pub fn push(&mut self, r: Row) {
        self.rows.push(r);
    }
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty() && self.lines.is_empty()
    }
}

/// Whether the data behind a pane is there.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Load {
    #[default]
    Ready,
    /// Nothing cached yet; a query is running.
    Loading,
}

/// What kind of text a [`Body`] is: it picks the external previewer (`ui.toml` `[previewer]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BodyKind {
    Markdown,
    Diff,
}

/// A long text under the headline (a todo's markdown, a file's difference). The layout draws it
/// with the external previewer when one is set, at the column's width, and with the built-in
/// rendering until that is ready, or when it fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Body {
    pub kind: BodyKind,
    /// Identity for the previewer's cache (an id and its revision).
    pub key: String,
    /// What the external previewer gets on stdin.
    pub text: String,
    /// The built-in rendering.
    pub lines: Vec<Line>,
}

/// What one column draws.
#[derive(Debug, Clone, Default)]
pub struct Pane {
    pub title: String,
    /// Lines at the top: the answer first (wrapped, not selectable).
    pub headline: Vec<Line>,
    /// Long text after the headline.
    pub body: Option<Body>,
    pub sections: Vec<Section>,
    /// Actions that are not about one row (`c` checks every todo).
    pub actions: Vec<RowAction>,
    pub load: Load,
    /// The data is being refreshed or is older than wanted: drawn muted.
    pub stale: bool,
    /// When the oldest data in this pane was checked.
    pub checked: Option<SystemTime>,
    /// The argvs this pane was built from (`r` refreshes them).
    pub queries: Vec<Vec<String>>,
}

impl Pane {
    pub fn new(title: impl Into<String>) -> Pane {
        Pane {
            title: title.into(),
            ..Pane::default()
        }
    }
    /// A text-only pane (previews).
    pub fn text(title: impl Into<String>, lines: Vec<Line>) -> Pane {
        Pane {
            title: title.into(),
            headline: lines,
            ..Pane::default()
        }
    }
    pub fn line(mut self, l: impl Into<Line>) -> Pane {
        self.headline.push(l.into());
        self
    }
    pub fn section(mut self, s: Section) -> Pane {
        if !s.is_empty() {
            self.sections.push(s);
        }
        self
    }
    pub fn push_section(&mut self, s: Section) {
        if !s.is_empty() {
            self.sections.push(s);
        }
    }

    /// Every row, in display order, with its section index.
    pub fn rows(&self) -> impl Iterator<Item = (usize, &Row)> {
        self.sections
            .iter()
            .enumerate()
            .flat_map(|(i, s)| s.rows.iter().map(move |r| (i, r)))
    }

    pub fn row_count(&self) -> usize {
        self.sections.iter().map(|s| s.rows.len()).sum()
    }

    pub fn row(&self, flat: usize) -> Option<&Row> {
        self.rows().nth(flat).map(|(_, r)| r)
    }

    /// Keep only the rows that match `filter` (case-insensitive); sections that end up empty go.
    pub fn filtered(mut self, filter: &str) -> Pane {
        if filter.is_empty() {
            return self;
        }
        let f = filter.to_lowercase();
        for s in &mut self.sections {
            s.rows.retain(|r| r.search_text().contains(&f));
            s.lines.clear();
        }
        self.sections.retain(|s| !s.rows.is_empty());
        self
    }
}
