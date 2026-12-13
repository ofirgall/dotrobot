//! Panels: one per view. A panel says which queries a node needs and builds its [`Pane`] from
//! the cached reports. It never runs anything itself; the app loads the queries in the
//! background and rebuilds the pane when results arrive.
//!
//! To add a panel: implement [`Panel`] (its list is `Node::View(id)`; claim the item nodes it
//! draws with `owns`) and add it to [`registry`].

use std::collections::HashSet;
use std::time::SystemTime;

use dots_core::{Report, State};
use serde_json::Value;

use crate::loader::{Argv, Cache};
use crate::model::{Line, Pane, Span};
use crate::nav::{Node, ViewId};
use crate::theme::Tok;

mod bundles;
mod command;
mod files;
pub(crate) mod folders;
mod history;
mod home;
mod machine;
mod overrides;
mod packages;
pub mod plan;
pub(crate) mod sources;
mod todo;

pub use command::command_pane;
pub use home::context_line as home_context;

pub trait Panel: Send + Sync {
    fn view(&self) -> ViewId;

    /// Whether this panel draws `node`: its own list, plus the item nodes it owns.
    fn owns(&self, node: &Node) -> bool {
        *node == Node::View(self.view())
    }

    /// The commands whose reports `node`'s pane is built from.
    fn queries(&self, node: &Node) -> Vec<Argv>;

    /// Queries that depend on what the first ones returned (a file's package details).
    fn queries_after(&self, _node: &Node, _cx: &Ctx) -> Vec<Argv> {
        Vec::new()
    }

    fn pane(&self, node: &Node, cx: &Ctx) -> Pane;

    /// How many items need attention (shown in the views column; 0 is not shown).
    fn attention(&self, _cx: &Ctx) -> usize {
        0
    }
}

/// Every panel, in the order of the views column.
pub fn registry() -> Vec<Box<dyn Panel>> {
    vec![
        Box::new(home::Home),
        Box::new(bundles::Bundles),
        Box::new(packages::Packages),
        Box::new(files::Files),
        Box::new(todo::Todo),
        Box::new(history::History),
        Box::new(sources::Sources),
        Box::new(machine::Machine),
        Box::new(overrides::Overrides),
    ]
}

pub fn argv(words: &[&str]) -> Argv {
    words.iter().map(|s| s.to_string()).collect()
}

/// The inventory most panels read.
pub fn status_all() -> Argv {
    argv(&["status", "--all"])
}

/// Read access to the cache while building panes.
pub struct Ctx<'a> {
    pub cache: &'a Cache,
    pub now: SystemTime,
    pub ascii: bool,
    /// Collapsed groups the user opened (`Enter` on their header row).
    pub expanded: &'a HashSet<String>,
    /// Rows acted on in this session: they stay visible in a collapsed group, so the highlight
    /// can follow them.
    pub touched: &'a HashSet<String>,
    /// Seconds east of UTC, for absolute times.
    pub utc_offset: i64,
    /// What `~` stands for in the paths reports print.
    pub home: Option<&'a std::path::Path>,
    /// `$EDITOR`, split into words (no edit actions without it).
    pub editor: Option<&'a [String]>,
    /// The pager's words.
    pub pager: &'a [String],
    /// The filter typed on each node (`/`), by node key.
    pub filters: &'a std::collections::HashMap<String, String>,
}

/// A query's result, as a pane sees it.
pub enum Data<'a> {
    Ready(&'a Value, &'a Report),
    /// The command failed: its errors as sentences, with the code and location as detail.
    Failed(Vec<Line>, &'a Report),
    Loading,
}

impl<'a> Ctx<'a> {
    pub fn report(&self, argv: &[String]) -> Option<&'a Report> {
        self.cache.get(argv)?.report.as_deref()
    }

    pub fn data(&self, argv: &[String]) -> Data<'a> {
        match self.report(argv) {
            None => Data::Loading,
            Some(r) => {
                let empty = match &r.data {
                    Value::Null => true,
                    Value::Object(m) => m.is_empty(),
                    _ => false,
                };
                if !r.errors.is_empty() && empty {
                    Data::Failed(error_lines(r, self.ascii), r)
                } else {
                    Data::Ready(&r.data, r)
                }
            }
        }
    }

    /// What the user typed after `/` on `node`, when it is not empty.
    pub fn filter(&self, node: &Node) -> Option<&'a str> {
        self.filters
            .get(&node.key())
            .map(String::as_str)
            .filter(|f| !f.is_empty())
    }

    pub fn state(&self, s: State) -> Span {
        Span::state(s, self.ascii)
    }

    pub fn state_word(&self, word: &str) -> Span {
        match State::from_word(word) {
            Some(s) => self.state(s),
            None => Span::plain(word),
        }
    }

    pub fn ago(&self, ts: &str) -> String {
        crate::util::parse_time(ts)
            .map_or_else(|| ts.to_string(), |t| crate::util::ago(t, self.now))
    }
}

/// `path` (`~/…` or absolute) as an absolute path, when `~` is known.
pub fn expand(path: &str, home: Option<&std::path::Path>) -> Option<String> {
    if let Some(rest) = path.strip_prefix("~/") {
        return home.map(|h| join_rel(h, rest).to_string_lossy().into_owned());
    }
    (path.starts_with('/') || std::path::Path::new(path).is_absolute()).then(|| path.to_string())
}

/// `base` plus a `/`-separated relative path, one component at a time so the result uses the
/// host's separator throughout.
fn join_rel(base: &std::path::Path, rel: &str) -> std::path::PathBuf {
    let mut p = base.to_path_buf();
    p.extend(rel.split('/').filter(|c| !c.is_empty()));
    p
}

/// `e` on a package or a file: its source in the repo (`rel` is relative to the repo root)
/// in `$EDITOR`. `None` without an editor or before the repo root is known.
pub fn edit_action(cx: &Ctx, rel: &str, label: &str) -> Option<crate::model::RowAction> {
    let editor = cx.editor?;
    let root = match cx.data(&status_all()) {
        Data::Ready(d, _) => d.get("header").map(|h| crate::util::s(h, "root"))?,
        _ => return None,
    };
    let root = expand(root, cx.home)?;
    let path = join_rel(std::path::Path::new(&root), rel);
    let mut argv = editor.to_vec();
    argv.push(path.to_string_lossy().into_owned());
    Some(crate::model::RowAction::program(
        Some(crate::keymap::Action::Edit),
        label,
        argv,
    ))
}

/// `show <pkg> --effective`: where the package and its files are defined.
pub fn show_argv(pkg: &str) -> Argv {
    argv(&["show", pkg, "--effective"])
}

/// The package's definition file, relative to the repo root (`packages/git/package.toml`).
pub fn definition_file(cx: &Ctx, pkg: &str) -> Option<String> {
    let Data::Ready(d, _) = cx.data(&show_argv(pkg)) else {
        return None;
    };
    crate::util::arr(d, "provenance")
        .iter()
        .find(|p| crate::util::s(p, "scope") == "definition")
        .or_else(|| crate::util::arr(d, "provenance").first())
        .and_then(|p| crate::util::opt(p, "file"))
        .map(str::to_string)
}

/// A managed file's source in the repo, relative to the root (`packages/git/gitconfig`).
pub fn file_source(cx: &Ctx, pkg: &str, dst: &str) -> Option<String> {
    let def = definition_file(cx, pkg)?;
    let Data::Ready(d, _) = cx.data(&show_argv(pkg)) else {
        return None;
    };
    let files = d.get("value").map(|v| crate::util::arr(v, "files"))?;
    let src = files
        .iter()
        .find(|f| crate::util::s(f, "dst") == dst)
        .and_then(|f| crate::util::opt(f, "src"))?;
    let dir = std::path::Path::new(&def).parent()?;
    Some(dir.join(src).to_string_lossy().into_owned())
}

/// Errors as sentences: the message, then muted detail (code, file and line), then the hint.
pub fn error_lines(r: &Report, ascii: bool) -> Vec<Line> {
    let mut out = Vec::new();
    for d in &r.errors {
        out.push(Line::new(vec![
            Span::new(
                format!("{} ", crate::theme::state_symbol(State::Failed, ascii)),
                Tok::Err,
            ),
            Span::plain(sentence(&d.message)),
        ]));
        let mut detail = vec![d.code.clone()];
        for p in &d.provenance {
            if let Some(f) = &p.file {
                detail.push(match p.line {
                    Some(l) => format!("{f}:{l}"),
                    None => f.clone(),
                });
            }
        }
        out.push(Line::muted(format!("  {}", detail.join(" · "))));
        if !d.hint.is_empty() {
            out.push(Line::new(vec![
                Span::hint(format!("  {} ", crate::theme::arrow(ascii))),
                Span::hint(d.hint.clone()),
            ]));
        }
    }
    out
}

/// Capitalized, as a sentence.
pub fn sentence(text: &str) -> String {
    let mut c = text.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// The pane shown while the first result is on its way.
pub fn loading(title: impl Into<String>, what: &str) -> Pane {
    let mut p = Pane::new(title).line(Line::muted(format!("Loading {what}…")));
    p.load = crate::model::Load::Loading;
    p
}

/// A pane that only says why it has no content.
pub fn failed(title: impl Into<String>, lines: Vec<Line>) -> Pane {
    Pane::text(title, lines)
}

/// States that need someone to act.
pub fn needs_attention(state: &str) -> bool {
    !matches!(
        state,
        "ok" | "n/a" | "unmanaged" | "excluded" | "skipped" | "done" | "auto" | "unknown"
    )
}

/// Sort key: the most urgent states first.
pub fn urgency(state: &str) -> u8 {
    match state {
        "failed" | "missing" | "conflict" | "tampered" | "dangling" | "foreign-entries"
        | "blocked-by-policy" => 0,
        "drift" | "modified" | "stale" => 1,
        "pending-restart" | "pending" => 2,
        "outdated" => 3,
        "ok" | "done" => 5,
        "auto" | "skipped" => 6,
        "n/a" | "excluded" => 7,
        "unmanaged" | "orphan" => 8,
        _ => 4,
    }
}
