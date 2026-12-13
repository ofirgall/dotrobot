//! The TUI's state and input handling. Drawing is in `draw.rs`; the terminal loop in `lib.rs`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use dots_core::Report;

use crate::backend::Backend;
use crate::cmdline::{self, Kind};
use crate::draw::BodyLines;
use crate::hit::{Hit, HitMap};
use crate::keymap::{Action, Keymap};
use crate::loader::{Argv, Cache, Job, Msg, Pool, Slot};
use crate::model::{Body, Line, Pane, Row, RowAction, Section, Span};
use crate::nav::{Node, ViewId};
use crate::options::TuiOptions;
use crate::panels::{self, Ctx, Panel};
use crate::preview::Previewer;
use crate::snapshot::Snapshots;
use crate::theme::{Palette, Tok};

/// Double-click window (design D7).
pub const DOUBLE_CLICK: Duration = Duration::from_millis(400);
/// Rows the wheel moves.
const WHEEL: usize = 3;

/// Per-column state: the highlighted row (by key, so it survives refreshes) and the scroll.
#[derive(Debug, Clone, Default)]
pub struct ViewState {
    pub cursor: usize,
    pub key: Option<String>,
    pub scroll: usize,
    /// The user put the cursor here (or acted on the row): it follows that row when the list
    /// changes. Until then it stays on the first rows as data arrives.
    pub chosen: bool,
}

/// What has the keyboard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Filter {
        input: String,
    },
    Command {
        input: String,
    },
    Menu {
        title: String,
        items: Vec<RowAction>,
        cursor: usize,
    },
    Confirm {
        action: RowAction,
        yes: bool,
    },
    Help {
        scroll: usize,
    },
    /// `a`/`u`: the plan, then a confirmation (default no) before the terminal is handed over.
    /// `queries` are tried in order (`upgrade --dry-run`, then `plan`).
    Plan {
        action: RowAction,
        queries: Vec<Argv>,
        yes: bool,
        scroll: usize,
    },
}

/// What gets the terminal for a while.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalJob {
    /// A `dots` command (apply, upgrade, `override edit`), as a child process.
    Dots(Argv),
    /// Another program (`$EDITOR <file>`, the pager with text on its stdin).
    Program { argv: Argv, stdin: Option<String> },
}

impl TerminalJob {
    /// The command line as typed in a shell.
    pub fn command_line(&self) -> String {
        match self {
            TerminalJob::Dots(a) => format!("dots {}", cmdline::display(a)),
            TerminalJob::Program { argv, .. } => cmdline::display(argv),
        }
    }

    /// Wait for a key before coming back, so the output can be read (not after an editor or a
    /// pager, which leave nothing to read).
    pub fn waits(&self) -> bool {
        matches!(self, TerminalJob::Dots(_))
    }
}

/// The status bar message.
#[derive(Debug, Clone)]
pub struct Status {
    pub line: Line,
    pub at: SystemTime,
}

/// One column of the drill-down chain, as last built.
#[derive(Debug, Clone)]
pub struct Column {
    pub key: String,
    /// `None` for a text preview (a row without a target).
    pub node: Option<Node>,
    pub pane: Pane,
}

pub type Clock = Arc<dyn Fn() -> SystemTime + Send + Sync>;

pub struct App {
    pub(crate) pool: Pool,
    pub cache: Cache,
    pub(crate) panels: Vec<Box<dyn Panel>>,
    pub stack: Vec<Node>,
    pub(crate) states: HashMap<String, ViewState>,
    pub(crate) filters: HashMap<String, String>,
    pub keymap: Keymap,
    pub(crate) palette: Palette,
    pub(crate) ascii: bool,
    pub mode: Mode,
    pub status: Option<Status>,
    pub quit: bool,
    pub(crate) clock: Clock,
    pub(crate) hits: HitMap,
    /// The chain drawn last (for mouse hits): column keys and nodes.
    pub(crate) drawn: Vec<(String, Option<Node>)>,
    pub(crate) body_height: usize,
    last_click: Option<(Instant, Hit)>,
    mouse: bool,
    pending_terminal: Option<TerminalJob>,
    pub(crate) previewer: Previewer,
    /// Collapsed groups the user opened.
    pub(crate) expanded: HashSet<String>,
    /// Rows acted on in this session (see [`Ctx::touched`]).
    pub(crate) touched: HashSet<String>,
    utc_offset: i64,
    editor_words: Option<Vec<String>>,
    home: Option<std::path::PathBuf>,
    /// The pager's words (`less -R` when unset).
    pager: Vec<String>,
    backend: Arc<dyn Backend>,
    /// A `:` query whose headline goes to the status bar when it arrives.
    awaiting: Option<Argv>,
    /// Actions submitted and not finished yet.
    acting: usize,
    /// `r`/`Ctrl-r`: what is being refreshed (for the status bar), and whether its queries
    /// were seen loading yet.
    refreshing: Option<(Refresh, bool)>,
    pub(crate) dirty: bool,
    /// The launch snapshot this session reads and keeps up to date.
    snapshots: Option<Snapshots>,
    /// Queries whose results go into the snapshot (what the panels and their rows show, not
    /// `:` commands or plans).
    persist: HashSet<Argv>,
    detail_delay: Duration,
    /// When the cursor last moved (details wait for it to rest).
    last_move: Option<Instant>,
    /// When the details skipped while the cursor moved are due.
    detail_due: Option<Instant>,
}

/// How a query is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum How {
    /// A column on screen.
    Visible,
    /// The highlighted row's details in a column's slot; whether it replaces what that slot
    /// still waits for.
    Detail(Slot, bool),
    /// A panel not on screen.
    Prefetch,
}

/// What `r` or `Ctrl-r` refreshes.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Refresh {
    Panel(String),
    Everything,
}

impl App {
    pub fn new(backend: Arc<dyn Backend>, opts: &TuiOptions) -> App {
        App::with_clock(backend, opts, Arc::new(SystemTime::now))
    }

    pub fn with_clock(backend: Arc<dyn Backend>, opts: &TuiOptions, clock: Clock) -> App {
        let keymap = Keymap::with_overrides(&opts.keys);
        let mut app = App {
            pool: Pool::new(backend.clone(), 4),
            previewer: Previewer::new(&opts.previewer),
            expanded: HashSet::new(),
            touched: HashSet::new(),
            utc_offset: opts.utc_offset,
            editor_words: opts
                .editor
                .as_deref()
                .and_then(shlex::split)
                .filter(|a| !a.is_empty()),
            home: opts.home.clone(),
            pager: opts
                .pager
                .as_deref()
                .and_then(shlex::split)
                .filter(|a| !a.is_empty())
                .unwrap_or_else(|| vec!["less".into(), "-R".into()]),
            backend,
            cache: Cache::default(),
            panels: panels::registry(),
            stack: vec![Node::Views, Node::View(ViewId::Home)],
            states: HashMap::new(),
            filters: HashMap::new(),
            keymap,
            palette: Palette::new(opts.color, opts.theme),
            ascii: opts.ascii,
            mode: Mode::Normal,
            status: None,
            quit: false,
            clock,
            hits: HitMap::default(),
            drawn: Vec::new(),
            body_height: 20,
            last_click: None,
            mouse: opts.mouse,
            pending_terminal: None,
            awaiting: None,
            acting: 0,
            refreshing: None,
            dirty: true,
            snapshots: opts.snapshot.clone().map(Snapshots::new),
            persist: HashSet::new(),
            detail_delay: opts.detail_delay,
            last_move: None,
            detail_due: None,
        };
        // The last results of the startup queries, drawn at once and marked stale: the first
        // frame asks for all of them again.
        if let Some(snap) = &app.snapshots {
            for saved in snap.load_all() {
                let e = app.cache.entry(&saved.argv);
                e.report = Some(Arc::new(saved.report));
                e.fetched = Some(saved.fetched);
                e.stale = true;
            }
        }
        let problems: Vec<String> = opts
            .config_errors
            .iter()
            .chain(app.keymap.errors.iter())
            .cloned()
            .collect();
        if let Some(first) = problems.first() {
            let more = problems.len() - 1;
            let text = if more > 0 {
                format!("ui.toml {first} (and {more} more; see ? for all)")
            } else {
                format!("ui.toml {first}")
            };
            app.say(Line::new(vec![Span::new(text, Tok::Warn)]));
        }
        app.select_view_row(ViewId::Home);
        app
    }

    pub fn now(&self) -> SystemTime {
        (self.clock)()
    }

    pub(crate) fn ctx(&self) -> Ctx<'_> {
        Ctx {
            cache: &self.cache,
            now: self.now(),
            ascii: self.ascii,
            expanded: &self.expanded,
            touched: &self.touched,
            utc_offset: self.utc_offset,
            home: self.home.as_deref(),
            editor: self.editor_words.as_deref(),
            pager: &self.pager,
            filters: &self.filters,
        }
    }

    /// A body's lines for a width: the external previewer's once ready, the built-in ones
    /// until then.
    pub(crate) fn body_lines(&mut self, body: &Body, width: usize) -> BodyLines {
        match self.previewer.lines(body, width) {
            Some(l) => BodyLines::Raw(l),
            None => BodyLines::Wrapped(body.lines.clone()),
        }
    }

    fn say(&mut self, line: Line) {
        self.status = Some(Status {
            line,
            at: self.now(),
        });
        self.dirty = true;
    }

    fn say_plain(&mut self, text: impl Into<String>) {
        self.say(Line::plain(text));
    }

    pub fn take_terminal_request(&mut self) -> Option<TerminalJob> {
        self.pending_terminal.take()
    }

    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    pub fn top(&self) -> usize {
        self.stack.len() - 1
    }

    pub fn focused_node(&self) -> &Node {
        &self.stack[self.top()]
    }

    // ------------------------------------------------------------------ panes and the chain

    fn panel_for(&self, node: &Node) -> Option<&dyn Panel> {
        self.panels
            .iter()
            .find(|p| p.owns(node))
            .map(|p| p.as_ref())
    }

    pub(crate) fn queries_for(&self, node: &Node) -> Vec<Argv> {
        match node {
            Node::Views => self
                .panels
                .iter()
                .flat_map(|p| p.queries(&Node::View(p.view())))
                .collect(),
            Node::Command(argv) => vec![argv.clone()],
            n => match self.panel_for(n) {
                Some(p) => {
                    let mut v = p.queries(n);
                    v.extend(p.queries_after(n, &self.ctx()));
                    v
                }
                None => Vec::new(),
            },
        }
    }

    fn views_pane(&self) -> Pane {
        let cx = self.ctx();
        let mut sec = Section::new("");
        for (i, p) in self.panels.iter().enumerate() {
            let n = p.attention(&cx);
            let mut cells = vec![
                Span::muted(format!("{}", i + 1)),
                Span::plain(p.view().title()),
            ];
            cells.push(if n > 0 {
                Span::new(n.to_string(), Tok::Warn)
            } else {
                Span::muted("")
            });
            sec.push(Row::new(p.view().title(), cells).target(Node::View(p.view())));
        }
        Pane::new("Views").section(sec)
    }

    /// Build the pane for a node, with its data age and staleness.
    pub(crate) fn pane_for(&self, node: &Node) -> Pane {
        let cx = self.ctx();
        let mut pane = match node {
            Node::Views => self.views_pane(),
            Node::Command(argv) => panels::command_pane(argv, &cx),
            n => match self.panel_for(n) {
                Some(p) => p.pane(n, &cx),
                None => Pane::text(n.crumb(), vec![Line::muted("Nothing to show here yet.")]),
            },
        };
        if *node != Node::Views {
            let queries = self.queries_for(node);
            let mut oldest: Option<SystemTime> = None;
            let mut stale = false;
            for q in &queries {
                if let Some(e) = self.cache.get(q) {
                    // How old the data is: what the report says it was checked at (a cached
                    // inventory), else when it was fetched.
                    let checked = e
                        .report
                        .as_deref()
                        .and_then(|r| checked_at(&r.data))
                        .or(e.fetched);
                    if let Some(t) = checked {
                        oldest = Some(oldest.map_or(t, |o| o.min(t)));
                    }
                    stale |= e.report.is_some() && (e.loading || e.stale);
                }
            }
            pane.checked = oldest;
            pane.stale = stale;
            pane.queries = queries;
        }
        if let Some(f) = self.filters.get(&node.key()).filter(|f| !f.is_empty()) {
            pane = pane.filtered(f);
        }
        pane
    }

    /// The highlighted row index of a column, following its key.
    pub(crate) fn cursor_of(&mut self, key: &str, pane: &Pane) -> usize {
        let n = pane.row_count();
        let st = self.states.entry(key.to_string()).or_default();
        if n == 0 {
            st.cursor = 0;
            return 0;
        }
        if st.chosen
            && let Some(k) = &st.key
            // The row under the cursor when it still is that key (two rows may share a key),
            // else wherever the key moved to.
            && let Some(i) = pane
                .row(st.cursor)
                .filter(|r| &r.key == k)
                .map(|_| st.cursor)
                .or_else(|| pane.rows().position(|(_, r)| &r.key == k))
        {
            st.cursor = i;
            return i;
        }
        st.cursor = st.cursor.min(n - 1);
        st.key = pane.row(st.cursor).map(|r| r.key.clone());
        st.cursor
    }

    fn set_cursor(&mut self, key: &str, pane: &Pane, i: usize) {
        let n = pane.row_count();
        let st = self.states.entry(key.to_string()).or_default();
        if n == 0 {
            return;
        }
        st.cursor = i.min(n - 1);
        st.key = pane.row(st.cursor).map(|r| r.key.clone());
        st.chosen = true;
        self.dirty = true;
        self.last_move = Some(Instant::now());
    }

    fn column(&self, node: &Node) -> Column {
        Column {
            key: node.key(),
            node: Some(node.clone()),
            pane: self.pane_for(node),
        }
    }

    /// The column after `col`: its highlighted row's target, or that row's preview text.
    fn child(&mut self, col: &Column) -> Option<Column> {
        let i = self.cursor_of(&col.key, &col.pane);
        let row = col.pane.row(i)?;
        if let Some(t) = &row.target {
            return Some(self.column(t));
        }
        if let Some(j) = &row.jump {
            // "N more": the view it opens, filtered as it will be.
            let node = Node::View(j.view);
            let mut pane = self.pane_for(&node);
            if let Some(f) = &j.filter {
                pane = pane.filtered(f);
            }
            return Some(Column {
                key: format!("{}#{}", col.key, row.key),
                node: None,
                pane,
            });
        }
        if row.preview.is_empty() {
            return None;
        }
        let title = row
            .cells
            .iter()
            .find(|c| c.tok == Tok::Accent)
            .or(row.cells.get(1))
            .or(row.cells.first())
            .map_or_else(String::new, |c| c.text.clone());
        Some(Column {
            key: format!("{}#{}", col.key, row.key),
            node: None,
            pane: Pane::text(title, row.preview.clone()),
        })
    }

    /// The visible columns for `ncols`, with the chain index of the first one, and the number
    /// of derived (not yet opened) columns after the focused one.
    pub(crate) fn window(&mut self, ncols: usize) -> (usize, Vec<Column>) {
        let top = self.top();
        // Two columns or fewer: the focused list and what is under it; wider: its parent too.
        let start = if ncols <= 2 {
            top
        } else {
            top.saturating_sub(1)
        };
        let mut cols: Vec<Column> = self.stack[start..=top]
            .iter()
            .map(|n| self.column(n))
            .collect();
        // Make sure every stacked column's cursor sits on the next node (after a jump).
        while cols.len() < ncols {
            let Some(next) = self.child(cols.last().expect("at least the focused column")) else {
                break;
            };
            cols.push(next);
        }
        cols.truncate(ncols.max(1));
        // Nothing to preview under a leaf (a todo) on a two-column terminal: its list stays on
        // screen next to it rather than the leaf taking the whole width.
        let mut start = start;
        while cols.len() < ncols.min(2) && start > 0 {
            start -= 1;
            let parent = self.column(&self.stack[start].clone());
            cols.insert(0, parent);
        }
        (start, cols)
    }

    /// Request the queries of the visible columns that are missing or stale, then prefetch the
    /// ones behind the other panels (their attention counts, and their lists for when they are
    /// opened). The highlighted row's details wait until the cursor rests (`detail_delay`), so
    /// scrolling does not ask for every row it passes.
    pub(crate) fn ensure_loaded(&mut self, start: usize, cols: &[Column]) {
        let top = self.top();
        let resting = self
            .last_move
            .is_none_or(|t| t.elapsed() >= self.detail_delay);
        // A column's queries replace what an earlier column in the same slot still waits for,
        // but not each other.
        let mut replaced: HashSet<Slot> = HashSet::new();
        for (i, c) in cols.iter().enumerate() {
            let chain = start + i;
            let slot = (chain > top).then(|| (chain - top) as Slot);
            if slot.is_some() && !resting {
                self.detail_due = self.last_move.map(|t| t + self.detail_delay);
                continue;
            }
            let keep = !matches!(c.node, Some(Node::Command(_)));
            for q in &c.pane.queries {
                if keep {
                    self.persist.insert(q.clone());
                }
                let how = match slot {
                    None => How::Visible,
                    Some(s) => How::Detail(s, !replaced.contains(&s)),
                };
                if self.request(q, how) {
                    replaced.extend(slot);
                }
            }
        }
        let lists: Vec<Argv> = self
            .panels
            .iter()
            .flat_map(|p| p.queries(&Node::View(p.view())))
            .collect();
        for q in lists {
            self.persist.insert(q.clone());
            self.request(&q, How::Prefetch);
        }
    }

    /// Queue `q` when it is missing or stale; whether it was queued.
    fn request(&mut self, q: &[String], how: How) -> bool {
        let e = self.cache.entry(q);
        if e.loading {
            if how == How::Visible {
                self.pool.promote(q);
            }
            return false;
        }
        if e.report.is_some() && !e.stale {
            return false;
        }
        e.loading = true;
        e.stale = false;
        let run = if std::mem::take(&mut e.force) {
            cmdline::with_refresh(q)
        } else {
            q.to_vec()
        };
        let job = Job::Query {
            key: q.to_vec(),
            run,
        };
        let dropped = match how {
            How::Visible => self.pool.submit(None, job),
            How::Prefetch => {
                self.pool.prefetch(job);
                Vec::new()
            }
            How::Detail(slot, false) => {
                self.pool.submit_also(Some(slot), job);
                Vec::new()
            }
            How::Detail(slot, true) => self.pool.submit(Some(slot), job),
        };
        for d in dropped {
            // Not fetched after all: asked again the next time it is shown.
            let e = self.cache.entry(&d);
            e.loading = false;
            e.stale |= e.report.is_some();
        }
        true
    }

    // ------------------------------------------------------------------ worker results

    /// Take in finished queries and actions. Returns whether anything changed.
    pub fn pump(&mut self) -> bool {
        let mut any = false;
        if self.detail_due.is_some_and(|t| Instant::now() >= t) {
            // The cursor rested: the next frame asks for the row's details.
            self.detail_due = None;
            self.dirty = true;
            any = true;
        }
        if let Some((_, started)) = &mut self.refreshing {
            *started |= self.cache.loading().next().is_some();
        }
        while let Some(m) = self.pool.try_recv() {
            self.on_msg(m);
            any = true;
        }
        if let Some((what, true)) = &self.refreshing
            && self.cache.loading().next().is_none()
        {
            let line = match what {
                Refresh::Panel(title) => format!(
                    "Refreshed {title} (installed versions from the cache; {} asks again)",
                    self.keymap.label(Action::RefreshAll)
                ),
                Refresh::Everything => "Refreshed everything.".to_string(),
            };
            self.refreshing = None;
            self.say_plain(line);
            any = true;
        }
        let (rendered, msgs) = self.previewer.pump();
        if rendered {
            self.dirty = true;
            any = true;
        }
        for m in msgs {
            self.say(Line::new(vec![Span::new(m, Tok::Warn)]));
        }
        any
    }

    /// Wait up to `d` for one result (tests and idle loops).
    pub fn pump_wait(&mut self, d: Duration) -> bool {
        if let Some(t) = self.detail_due
            && self.cache.loading().next().is_none()
        {
            std::thread::sleep(t.saturating_duration_since(Instant::now()).min(d));
            return self.pump();
        }
        if self.previewer.busy() && self.cache.loading().next().is_none() {
            std::thread::sleep(d.min(Duration::from_millis(20)));
            return self.pump();
        }
        match self.pool.recv_timeout(d) {
            Some(m) => {
                self.on_msg(m);
                self.pump();
                true
            }
            None => self.pump(),
        }
    }

    fn on_msg(&mut self, m: Msg) {
        self.dirty = true;
        match m {
            Msg::Loaded { key, report } => {
                if self.awaiting.as_ref() == Some(&key) {
                    self.awaiting = None;
                    let line = ran_line(&key, Some(&report), self.ascii);
                    self.say(line);
                }
                let now = self.now();
                if let Some(snap) = &self.snapshots
                    && self.persist.contains(&key)
                {
                    snap.save(&key, &report, now);
                }
                self.cache.store(key, report, now);
            }
            Msg::Acted { argv, report } => {
                self.acting = self.acting.saturating_sub(1);
                let line = ran_line(&argv, Some(&report), self.ascii);
                self.say(line);
                self.cache.invalidate_all(false);
            }
        }
    }

    /// Something is still loading.
    pub fn busy(&self) -> bool {
        self.acting > 0
            || self.cache.loading().next().is_some()
            || self.previewer.busy()
            || self.detail_due.is_some()
    }

    /// After a child had the terminal: say what ran, and fetch everything again.
    pub fn after_terminal(&mut self, job: &TerminalJob, code: i32) {
        let mut spans = vec![Span::muted("ran: "), Span::hint(job.command_line())];
        spans.push(if code == 0 {
            Span::new("  exit 0", Tok::Ok)
        } else {
            Span::new(format!("  exit {code}"), Tok::Err)
        });
        self.say(Line::new(spans));
        self.cache.invalidate_all(false);
        self.dirty = true;
    }

    // ------------------------------------------------------------------ input

    pub fn handle_event(&mut self, ev: Event) {
        match ev {
            Event::Key(k) => self.handle_key(k),
            Event::Mouse(m) => self.handle_mouse(m, Instant::now()),
            Event::Resize(..) => self.dirty = true,
            _ => {}
        }
    }

    pub fn handle_key(&mut self, k: KeyEvent) {
        if k.kind == KeyEventKind::Release {
            return;
        }
        self.dirty = true;
        match self.mode.clone() {
            Mode::Help { scroll } => match k.code {
                KeyCode::Char('j') | KeyCode::Down => self.mode = Mode::Help { scroll: scroll + 1 },
                KeyCode::Char('k') | KeyCode::Up => {
                    self.mode = Mode::Help {
                        scroll: scroll.saturating_sub(1),
                    }
                }
                _ => self.mode = Mode::Normal,
            },
            Mode::Menu {
                title,
                items,
                cursor,
            } => match k.code {
                KeyCode::Char('j') | KeyCode::Down | KeyCode::Tab => {
                    self.mode = Mode::Menu {
                        title,
                        cursor: (cursor + 1).min(items.len().saturating_sub(1)),
                        items,
                    }
                }
                KeyCode::Char('k') | KeyCode::Up | KeyCode::BackTab => {
                    self.mode = Mode::Menu {
                        title,
                        items,
                        cursor: cursor.saturating_sub(1),
                    }
                }
                KeyCode::Enter | KeyCode::Char('l') | KeyCode::Right => {
                    self.mode = Mode::Normal;
                    if let Some(a) = items.get(cursor).cloned() {
                        self.trigger(a);
                    }
                }
                _ => self.mode = Mode::Normal,
            },
            Mode::Plan {
                action,
                queries,
                yes,
                scroll,
            } => match k.code {
                KeyCode::Char('y') | KeyCode::Char('Y') => {
                    self.mode = Mode::Normal;
                    self.execute(plan_confirmed(action));
                }
                KeyCode::Enter => {
                    self.mode = Mode::Normal;
                    if yes {
                        self.execute(plan_confirmed(action));
                    } else {
                        self.say_plain("Cancelled.");
                    }
                }
                KeyCode::Char('j') | KeyCode::Down | KeyCode::Char('k') | KeyCode::Up => {
                    let down = matches!(k.code, KeyCode::Char('j') | KeyCode::Down);
                    self.mode = Mode::Plan {
                        action,
                        queries,
                        yes,
                        scroll: if down {
                            scroll + 1
                        } else {
                            scroll.saturating_sub(1)
                        },
                    };
                }
                KeyCode::Left
                | KeyCode::Right
                | KeyCode::Tab
                | KeyCode::BackTab
                | KeyCode::Char('h')
                | KeyCode::Char('l') => {
                    self.mode = Mode::Plan {
                        action,
                        queries,
                        yes: !yes,
                        scroll,
                    }
                }
                _ => {
                    self.mode = Mode::Normal;
                    self.say_plain("Cancelled.");
                }
            },
            Mode::Confirm { action, yes } => match k.code {
                KeyCode::Char('y') | KeyCode::Char('Y') => {
                    self.mode = Mode::Normal;
                    self.execute(action);
                }
                KeyCode::Enter => {
                    self.mode = Mode::Normal;
                    if yes {
                        self.execute(action);
                    } else {
                        self.say_plain("Cancelled.");
                    }
                }
                KeyCode::Left
                | KeyCode::Right
                | KeyCode::Tab
                | KeyCode::BackTab
                | KeyCode::Char('h')
                | KeyCode::Char('l') => self.mode = Mode::Confirm { action, yes: !yes },
                _ => {
                    self.mode = Mode::Normal;
                    self.say_plain("Cancelled.");
                }
            },
            Mode::Filter { mut input } => match k.code {
                KeyCode::Enter => self.mode = Mode::Normal,
                KeyCode::Esc => {
                    self.mode = Mode::Normal;
                    let key = self.focused_node().key();
                    self.filters.remove(&key);
                }
                KeyCode::Backspace => {
                    input.pop();
                    self.set_filter(&input);
                    self.mode = Mode::Filter { input };
                }
                KeyCode::Char(c) if !k.modifiers.contains(KeyModifiers::CONTROL) => {
                    input.push(c);
                    self.set_filter(&input);
                    self.mode = Mode::Filter { input };
                }
                _ => {}
            },
            Mode::Command { mut input } => match k.code {
                KeyCode::Enter => {
                    self.mode = Mode::Normal;
                    self.run_line(&input);
                }
                KeyCode::Esc => self.mode = Mode::Normal,
                KeyCode::Backspace => {
                    if input.pop().is_none() {
                        self.mode = Mode::Normal;
                    } else {
                        self.mode = Mode::Command { input };
                    }
                }
                KeyCode::Char(c) if !k.modifiers.contains(KeyModifiers::CONTROL) => {
                    input.push(c);
                    self.mode = Mode::Command { input };
                }
                _ => {}
            },
            Mode::Normal => {
                if k.code == KeyCode::Char('c') && k.modifiers.contains(KeyModifiers::CONTROL) {
                    self.quit = true;
                    return;
                }
                let action = self.keymap.action_for(&k);
                if k.code == KeyCode::Esc && action == Some(Action::Quit) {
                    // Esc steps out first: the filter, then the drill-down, then to Home, and
                    // quits only from Home itself.
                    let key = self.focused_node().key();
                    if self.filters.remove(&key).is_some() {
                        return;
                    }
                    if self.stack.len() > 2 {
                        self.perform(Action::Back);
                        return;
                    }
                    if self.stack.len() == 2 && self.stack[1] != Node::View(ViewId::Home) {
                        self.perform(Action::View(0));
                        return;
                    }
                }
                if let Some(a) = action {
                    self.perform(a);
                }
            }
        }
    }

    fn set_filter(&mut self, text: &str) {
        let key = self.focused_node().key();
        self.filters.insert(key, text.to_string());
    }

    fn focused_column(&self) -> Column {
        self.column(self.focused_node())
    }

    /// The key of the highlighted row in the focused column (tests and scripts).
    pub fn selected_key(&mut self) -> Option<String> {
        self.selected_row().map(|r| r.key)
    }

    fn selected_row(&mut self) -> Option<Row> {
        let col = self.focused_column();
        let i = self.cursor_of(&col.key, &col.pane);
        col.pane.row(i).cloned()
    }

    fn move_cursor(&mut self, delta: isize) {
        let col = self.focused_column();
        let n = col.pane.row_count();
        if n == 0 {
            // A text pane: scroll it instead.
            self.scroll_key(&col.key, delta);
            return;
        }
        let cur = self.cursor_of(&col.key, &col.pane) as isize;
        let next = (cur + delta).clamp(0, n as isize - 1) as usize;
        self.set_cursor(&col.key, &col.pane, next);
    }

    fn scroll_key(&mut self, key: &str, delta: isize) {
        let st = self.states.entry(key.to_string()).or_default();
        st.scroll = (st.scroll as isize + delta).max(0) as usize;
        self.dirty = true;
    }

    /// The rightmost visible column (`J`/`K` scroll it).
    fn preview_key(&self) -> Option<String> {
        self.drawn.last().map(|(k, _)| k.clone())
    }

    pub fn perform(&mut self, a: Action) {
        self.dirty = true;
        let half = (self.body_height / 2).max(1) as isize;
        match a {
            Action::MoveDown => self.move_cursor(1),
            Action::MoveUp => self.move_cursor(-1),
            Action::Top => self.move_cursor(isize::MIN / 2),
            Action::Bottom => self.move_cursor(isize::MAX / 2),
            Action::PageDown => self.move_cursor(half),
            Action::PageUp => self.move_cursor(-half),
            Action::Back => {
                if self.stack.len() > 1 {
                    self.stack.pop();
                }
            }
            Action::Open => {
                let Some(row) = self.selected_row() else {
                    return;
                };
                if let Some(j) = &row.jump
                    && let Some(open) = &j.open
                {
                    // Opened where it lives: the view, highlighted there, then the item.
                    self.stack = vec![Node::Views, Node::View(j.view), open.clone()];
                    self.select_view_row(j.view);
                    let key = Node::View(j.view).key();
                    self.filters.remove(&key);
                    let st = self.states.entry(key).or_default();
                    st.key = Some(open.crumb());
                    st.chosen = true;
                } else if let Some(t) = row.target {
                    self.stack.push(t);
                } else if let Some(g) = row.toggle {
                    if !self.expanded.remove(&g) {
                        self.expanded.insert(g);
                    }
                } else if let Some(j) = row.jump {
                    self.stack = vec![Node::Views, Node::View(j.view)];
                    self.select_view_row(j.view);
                    let key = Node::View(j.view).key();
                    match j.filter {
                        Some(f) => {
                            self.filters.insert(key.clone(), f);
                        }
                        None => {
                            self.filters.remove(&key);
                        }
                    }
                    if let Some(st) = self.states.get_mut(&key) {
                        st.cursor = 0;
                        st.chosen = false;
                    }
                }
            }
            Action::PreviewDown | Action::PreviewUp => {
                if let Some(k) = self.preview_key() {
                    self.scroll_key(&k, if a == Action::PreviewDown { 3 } else { -3 });
                }
            }
            Action::NextSection | Action::PrevSection => {
                self.jump_section(a == Action::NextSection)
            }
            Action::Filter => {
                let key = self.focused_node().key();
                let input = self.filters.get(&key).cloned().unwrap_or_default();
                self.mode = Mode::Filter { input };
            }
            Action::NextMatch | Action::PrevMatch => {
                let key = self.focused_node().key();
                if self.filters.get(&key).is_none_or(|f| f.is_empty()) {
                    let k = self.keymap.label(Action::Filter);
                    self.say_plain(format!("No filter. Press {k} to filter this list."));
                    return;
                }
                // The list only holds matches: step through them, wrapping around.
                let col = self.focused_column();
                let n = col.pane.row_count();
                if n > 0 {
                    let cur = self.cursor_of(&col.key, &col.pane);
                    let next = if a == Action::NextMatch {
                        (cur + 1) % n
                    } else {
                        (cur + n - 1) % n
                    };
                    self.set_cursor(&col.key, &col.pane, next);
                }
            }
            Action::Command => {
                self.mode = Mode::Command {
                    input: String::new(),
                }
            }
            Action::Menu => self.open_menu(),
            Action::Help => self.mode = Mode::Help { scroll: 0 },
            Action::Quit => self.quit = true,
            Action::Refresh => {
                let col = self.focused_column();
                for q in &col.pane.queries {
                    self.cache.entry(q).stale = true;
                }
                self.say_plain(format!("Refreshing {}…", col.pane.title));
                self.refreshing = Some((Refresh::Panel(col.pane.title.clone()), false));
            }
            Action::RefreshAll => {
                self.cache.invalidate_all(true);
                self.say_plain("Refreshing everything (installed and latest versions too)…");
                self.refreshing = Some((Refresh::Everything, false));
            }
            Action::View(n) => {
                if let Some(v) = ViewId::ALL.get(n as usize) {
                    self.stack = vec![Node::Views, Node::View(*v)];
                    self.select_view_row(*v);
                }
            }
            Action::Tick
            | Action::Skip
            | Action::Check
            | Action::Apply
            | Action::Upgrade
            | Action::Diff
            | Action::Edit
            | Action::OpenLink
            | Action::Adopt => self.bound_action(a),
            Action::Pager => self.page_preview(),
        }
    }

    /// The plan overlay's title and lines: the first of `queries` that answers (a usage error
    /// means the command does not take those arguments yet: the next one is asked).
    pub(crate) fn plan_lines(
        &mut self,
        action: &RowAction,
        queries: &[Argv],
    ) -> (String, Vec<Line>) {
        let title = format!("Before {}", action.command_line());
        for (i, q) in queries.iter().enumerate() {
            let usage = match self.cache.get(q).and_then(|e| e.report.clone()) {
                Some(r) if !e_stale(&self.cache, q) => {
                    // A failure without data (usage error, not implemented): ask the next one.
                    let failed =
                        !r.errors.is_empty() && r.data.as_object().is_none_or(|m| m.is_empty());
                    if failed && i + 1 < queries.len() {
                        true
                    } else {
                        let fallback = action.argv.first().is_some_and(|c| c == "upgrade")
                            && q.first().is_some_and(|c| c == "plan");
                        let cx = self.ctx();
                        return (title, panels::plan::lines(&r, &cx, fallback));
                    }
                }
                _ => false,
            };
            if !usage {
                self.request(q, How::Visible);
                return (
                    title,
                    vec![Line::muted(format!(
                        "Asking `dots {}`…",
                        cmdline::display(q)
                    ))],
                );
            }
        }
        (title, Vec::new())
    }

    /// `p`: the rightmost column's text in the pager.
    fn page_preview(&mut self) {
        let Some(key) = self.preview_key() else {
            return;
        };
        let idx = self.drawn.len() - 1;
        let pane = match self.drawn.get(idx).and_then(|(_, n)| n.clone()) {
            Some(n) => self.pane_for(&n),
            None => {
                // A text preview: rebuild it from the column before it.
                let prev = self
                    .drawn
                    .get(idx.wrapping_sub(1))
                    .and_then(|(_, n)| n.clone());
                match prev {
                    Some(n) => {
                        let col = self.column(&n);
                        match self.child(&col) {
                            Some(c) if c.key == key => c.pane,
                            _ => return,
                        }
                    }
                    None => return,
                }
            }
        };
        let text = pane_text(&pane);
        let argv = self.pager.clone();
        self.pending_terminal = Some(TerminalJob::Program {
            argv,
            stdin: Some(text),
        });
    }

    fn select_view_row(&mut self, v: ViewId) {
        let st = self.states.entry(Node::Views.key()).or_default();
        st.key = Some(v.title().to_string());
        st.cursor = v.index();
        st.chosen = true;
    }

    fn jump_section(&mut self, forward: bool) {
        let col = self.focused_column();
        let cur = self.cursor_of(&col.key, &col.pane);
        let starts: Vec<usize> = {
            let mut v = Vec::new();
            let mut i = 0;
            for s in &col.pane.sections {
                if !s.rows.is_empty() {
                    v.push(i);
                }
                i += s.rows.len();
            }
            v
        };
        if starts.is_empty() {
            return;
        }
        let next = if forward {
            starts
                .iter()
                .copied()
                .find(|&s| s > cur)
                .unwrap_or(starts[0])
        } else {
            let this = starts.iter().copied().rfind(|&s| s <= cur).unwrap_or(0);
            if this < cur {
                this
            } else {
                starts
                    .iter()
                    .copied()
                    .rfind(|&s| s < cur)
                    .unwrap_or(*starts.last().expect("not empty"))
            }
        };
        self.set_cursor(&col.key, &col.pane, next);
    }

    /// The actions for the highlighted row, then the focused pane's own.
    pub(crate) fn available_actions(&mut self) -> Vec<RowAction> {
        let col = self.focused_column();
        let row = self.selected_row();
        let mut v: Vec<RowAction> = row.as_ref().map(|r| r.actions.clone()).unwrap_or_default();
        // What the highlighted item's own pane offers (a todo's links, editing a package's
        // source), then the focused pane's.
        let target = row
            .and_then(|r| r.target)
            .map(|t| self.pane_for(&t).actions)
            .unwrap_or_default();
        for a in target.into_iter().chain(col.pane.actions) {
            if !v.iter().any(|x| x.argv == a.argv) {
                v.push(a);
            }
        }
        v
    }

    fn bound_action(&mut self, a: Action) {
        let mut all: Vec<RowAction> = self
            .available_actions()
            .into_iter()
            .filter(|x| x.action == Some(a))
            .collect();
        // Several links: pick one.
        if all.len() > 1 && a == Action::OpenLink {
            self.mode = Mode::Menu {
                title: "Open a link".into(),
                items: all,
                cursor: 0,
            };
            return;
        }
        let found = (!all.is_empty()).then(|| all.remove(0));
        // `a` and `u` without a package apply or upgrade everything.
        let found = found.or_else(|| match a {
            Action::Apply => {
                Some(RowAction::new(Some(a), "Apply everything", &["apply"]).terminal())
            }
            Action::Upgrade => Some(
                RowAction::new(Some(a), "Upgrade everything", &["upgrade", "--all"]).terminal(),
            ),
            _ => None,
        });
        match found {
            Some(x) => self.trigger(x),
            None if a == Action::Edit && self.editor_argv().is_none() => {
                self.say_plain("Set $EDITOR to edit sources from here.")
            }
            None => self.say_plain(format!("Nothing to {} here.", a.name().replace('_', " "))),
        }
    }

    /// `$VISUAL`/`$EDITOR`, split like a shell.
    pub(crate) fn editor_argv(&self) -> Option<Vec<String>> {
        self.editor_words.clone()
    }

    fn open_menu(&mut self) {
        let items = self.available_actions();
        if items.is_empty() {
            self.say_plain("No actions for this item.");
            return;
        }
        let title = self
            .selected_row()
            .map(|r| r.key)
            .unwrap_or_else(|| self.focused_node().crumb());
        self.mode = Mode::Menu {
            title,
            items,
            cursor: 0,
        };
    }

    /// Run an action, asking first when it is destructive.
    pub fn trigger(&mut self, a: RowAction) {
        if a.terminal
            && !a.program
            && let Some(queries) = plan_queries(&a.argv)
        {
            for q in &queries {
                self.cache.entry(q).stale = true;
            }
            self.mode = Mode::Plan {
                action: a,
                queries,
                yes: false,
                scroll: 0,
            };
            return;
        }
        if a.confirm {
            self.mode = Mode::Confirm {
                action: a,
                yes: false,
            };
        } else {
            self.execute(a);
        }
    }

    /// Moves the highlight of the focused column to the nearest other row that can still be
    /// ticked done (below first, then above). Leaves it alone when there is none.
    fn highlight_next_open_todo(&mut self) {
        let col = self.focused_column();
        let cur = self.cursor_of(&col.key, &col.pane);
        let open = |r: &Row| {
            r.actions
                .iter()
                .any(|x| x.argv.get(1).is_some_and(|w| w == "done"))
        };
        let rows: Vec<&Row> = col.pane.rows().map(|(_, r)| r).collect();
        let next = rows
            .iter()
            .enumerate()
            .skip(cur + 1)
            .chain(rows.iter().enumerate().take(cur).rev())
            .find(|(_, r)| open(r))
            .map(|(i, r)| (i, r.key.clone()));
        if let Some((i, k)) = next {
            let st = self.states.entry(col.key).or_default();
            st.cursor = i;
            st.key = Some(k);
            st.chosen = true;
            self.dirty = true;
        }
    }

    fn execute(&mut self, a: RowAction) {
        // Keep the acted-on row highlighted when the action moves it.
        let key = self.focused_node().key();
        self.states.entry(key).or_default().chosen = true;
        if let Some(k) = self.selected_key() {
            self.touched.insert(k);
        }
        // Closing a todo (done or skip) moves it out of the open list: go on to the next open
        // one (or the one before it, when it was the last) instead of following it.
        if matches!(
            a.argv.iter().map(String::as_str).collect::<Vec<_>>()[..],
            ["todo", "done" | "skip", _]
        ) {
            self.highlight_next_open_todo();
        }
        match (a.program, a.terminal) {
            (true, true) => {
                self.pending_terminal = Some(TerminalJob::Program {
                    argv: a.argv,
                    stdin: a.stdin,
                })
            }
            (true, false) => {
                let line = a.command_line();
                if self.backend.spawn_detached(&a.argv) {
                    self.say(Line::new(vec![Span::muted("opened: "), Span::hint(line)]));
                } else {
                    self.say(Line::new(vec![Span::new(
                        format!("Could not run {line}"),
                        Tok::Err,
                    )]));
                }
            }
            (false, true) => self.pending_terminal = Some(TerminalJob::Dots(a.argv)),
            (false, false) => self.run_argv(a.argv),
        }
    }

    /// The `:` command line.
    fn run_line(&mut self, line: &str) {
        match cmdline::split(line) {
            None => self.say(Line::new(vec![Span::new(
                "The command has an unclosed quote.",
                Tok::Err,
            )])),
            Some(argv) if argv.is_empty() => {}
            Some(argv) => self.run_argv(argv),
        }
    }

    pub fn run_argv(&mut self, argv: Argv) {
        if argv.first().is_some_and(|c| c == "ui") {
            self.say_plain("This is dots ui already.");
            return;
        }
        match cmdline::kind(&argv) {
            Kind::Terminal => self.pending_terminal = Some(TerminalJob::Dots(argv)),
            Kind::Query => {
                // Opens as a column; asked again even when cached.
                self.cache.entry(&argv).stale = true;
                self.awaiting = Some(argv.clone());
                self.say(ran_line(&argv, None, self.ascii));
                self.stack.push(Node::Command(argv));
            }
            Kind::Action => {
                self.say(Line::new(vec![
                    Span::muted("running: "),
                    Span::hint(format!("dots {}", cmdline::display(&argv))),
                ]));
                self.acting += 1;
                self.pool.submit(None, Job::Action { argv });
            }
        }
    }

    // ------------------------------------------------------------------ mouse

    pub fn handle_mouse(&mut self, m: MouseEvent, at: Instant) {
        if !self.mouse {
            return;
        }
        let hit = self.hits.at(m.column, m.row);
        match m.kind {
            MouseEventKind::Down(button) => {
                self.dirty = true;
                self.click(hit, button, at);
            }
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
                self.dirty = true;
                let down = m.kind == MouseEventKind::ScrollDown;
                let col = self.hits.column_at(m.column, m.row);
                if let (Mode::Normal, Some(c)) = (&self.mode, col) {
                    self.wheel(c, down);
                } else if let Mode::Help { scroll } | Mode::Plan { scroll, .. } = &mut self.mode {
                    *scroll = if down {
                        *scroll + WHEEL
                    } else {
                        scroll.saturating_sub(WHEEL)
                    };
                }
            }
            _ => {}
        }
    }

    fn click(&mut self, hit: Option<Hit>, button: MouseButton, at: Instant) {
        // Overlays take the click first.
        match (&self.mode, &hit) {
            (Mode::Menu { items, .. }, Some(Hit::MenuItem(i))) => {
                let a = items.get(*i).cloned();
                self.mode = Mode::Normal;
                if let Some(a) = a {
                    self.trigger(a);
                }
                return;
            }
            (Mode::Confirm { action, .. } | Mode::Plan { action, .. }, Some(Hit::Confirm(yes))) => {
                let (a, yes) = (action.clone(), *yes);
                self.mode = Mode::Normal;
                if yes {
                    self.execute(a);
                } else {
                    self.say_plain("Cancelled.");
                }
                return;
            }
            (Mode::Normal, _) => {}
            (Mode::Filter { .. } | Mode::Command { .. }, _) => self.mode = Mode::Normal,
            _ => {
                self.mode = Mode::Normal;
                return;
            }
        }
        let Some(hit) = hit else { return };
        let double = self
            .last_click
            .as_ref()
            .is_some_and(|(t, h)| *h == hit && at.duration_since(*t) <= DOUBLE_CLICK);
        self.last_click = Some((at, hit.clone()));
        match hit {
            Hit::Row { col, row } => {
                self.select_at(col, row);
                if button == MouseButton::Right {
                    self.open_menu();
                } else if double && button == MouseButton::Left {
                    self.last_click = None;
                    self.perform(Action::Open);
                }
            }
            Hit::Footer(a) if button == MouseButton::Left => self.perform(a),
            Hit::Age if button == MouseButton::Left => self.perform(Action::Refresh),
            _ => {}
        }
    }

    /// Focus column `col` of the drawn chain (popping or opening as needed) and select `row`.
    fn select_at(&mut self, col: usize, row: usize) {
        let top = self.top();
        if col < top {
            self.stack.truncate(col + 1);
        } else if col > top {
            for i in top + 1..=col {
                match self
                    .drawn
                    .get(i - self.drawn_start())
                    .and_then(|(_, n)| n.clone())
                {
                    Some(n) => self.stack.push(n),
                    None => return, // a text preview: nothing to focus
                }
            }
        }
        let c = self.focused_column();
        self.set_cursor(&c.key, &c.pane, row);
    }

    /// The chain index of the first drawn column.
    fn drawn_start(&self) -> usize {
        self.hits.start
    }

    fn wheel(&mut self, col: usize, down: bool) {
        let delta = if down {
            WHEEL as isize
        } else {
            -(WHEEL as isize)
        };
        if col == self.top() {
            self.move_cursor(delta);
            return;
        }
        // Another column scrolls without taking the focus.
        if let Some((key, _)) = self
            .drawn
            .get(col.wrapping_sub(self.drawn_start()))
            .cloned()
        {
            self.scroll_key(&key, delta);
        }
    }
}

/// What to show before an apply or upgrade hands the terminal over, in order of preference:
/// `apply [pkg…]` shows `plan [pkg…]`; `upgrade [pkg…|--all]` shows `upgrade --dry-run`, or
/// the plan when that fails (it does not exist yet). `None` for anything else.
/// The plan was confirmed in the view: `apply` does not ask the same question again on the
/// terminal (`--yes`). Its other prompts (sudo, interactive steps) still come up there.
fn plan_confirmed(mut a: RowAction) -> RowAction {
    if a.argv.first().is_some_and(|c| c == "apply") && !a.argv.iter().any(|w| w == "--yes") {
        a.argv.push("--yes".into());
    }
    a
}

pub fn plan_queries(argv: &[String]) -> Option<Vec<Argv>> {
    let (cmd, rest) = argv.split_first()?;
    let pkgs: Vec<String> = rest
        .iter()
        .filter(|a| !a.starts_with('-'))
        .cloned()
        .collect();
    let mut plan = vec!["plan".to_string()];
    plan.extend(pkgs);
    match cmd.as_str() {
        "apply" => Some(vec![plan]),
        "upgrade" => {
            let mut dry = vec!["upgrade".to_string()];
            dry.extend(rest.iter().cloned());
            dry.push("--dry-run".into());
            Some(vec![dry, plan])
        }
        _ => None,
    }
}

/// When a report's data was checked, from its `checked_at`: a time, or one per area
/// (`{"installed": …, "latest": …}`), where the installed state is what the panels show (latest
/// versions have their own, longer TTL).
pub fn checked_at(data: &serde_json::Value) -> Option<SystemTime> {
    let c = data.get("checked_at")?;
    let ts = match c {
        serde_json::Value::String(s) => s.as_str(),
        serde_json::Value::Object(m) => m.get("installed")?.as_str()?,
        _ => return None,
    };
    crate::util::parse_time(ts)
}

/// Whether a cached query waits to be fetched again (its report is old).
fn e_stale(cache: &Cache, q: &[String]) -> bool {
    cache.get(q).is_some_and(|e| e.stale || e.loading)
}

/// A pane as plain text (for the pager).
pub fn pane_text(p: &Pane) -> String {
    let mut out = Vec::new();
    for l in &p.headline {
        out.push(l.text());
    }
    if let Some(b) = &p.body {
        out.extend(b.lines.iter().map(Line::text));
    }
    for s in &p.sections {
        out.push(String::new());
        if !s.title.is_empty() {
            out.push(s.title.clone());
        }
        out.extend(s.lines.iter().map(Line::text));
        for r in &s.rows {
            let mut cells: Vec<&str> = r
                .cells
                .iter()
                .chain(r.tail.iter())
                .map(|c| c.text.as_str())
                .filter(|t| !t.is_empty())
                .collect();
            if cells.is_empty() {
                cells.push("");
            }
            out.push(format!("  {}", cells.join("  ")));
        }
    }
    let mut text = out.join("\n");
    text.push('\n');
    text
}

/// `ran: dots todo done x — Done.` with the report's headline (or its first error).
pub fn ran_line(argv: &[String], report: Option<&Report>, ascii: bool) -> Line {
    let mut spans = vec![
        Span::muted("ran: "),
        Span::hint(format!("dots {}", cmdline::display(argv))),
    ];
    if let Some(r) = report {
        if let Some(e) = r.errors.first() {
            spans.push(Span::muted("  "));
            spans.push(Span::new(
                format!(
                    "{} {}",
                    crate::theme::state_symbol(dots_core::State::Failed, ascii),
                    panels::sentence(&e.message)
                ),
                Tok::Err,
            ));
        } else if let Some(h) = &r.headline {
            spans.push(Span::muted("  "));
            spans.push(Span::plain(h.clone()));
        } else {
            spans.push(Span::new("  done", Tok::Ok));
        }
    }
    Line::new(spans)
}
