//! `dots watch [--list]`: bump the timestamp of poke links when their source changes.
//!
//! Some applications watch their config folder without following symlinks, so an edit behind a
//! `link` goes unseen. `dots watch` reads the owned `link` records that carry `poke` from
//! `<state>/files.json`, watches their resolved sources, and sets the access and modification
//! times of the link itself (lutimes). It takes no dots lock and never writes the ledger.
//!
//! The core is pure (the watch set, [`is_ignored`], [`affected`] and [`Batcher`]) so it is tested
//! without file system events; [`run`] is the loop around `notify`.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use dots_core::{Block, Cell, Diagnostic, ExitCode, Lead, Report, Row, Section, Table, Tone};
use dots_files::{Ledger, Mode};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde_json::json;

use crate::app::Context;

/// How long the sources must be quiet before the pending links are poked.
pub const QUIET_WINDOW: Duration = Duration::from_millis(200);

/// The longest the loop sleeps, so a stop request is noticed promptly.
const TICK: Duration = Duration::from_millis(100);

/// One poke link and the source it points at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The link dots owns.
    pub dst: PathBuf,
    /// Its fully resolved source (through `<state>/active`).
    pub src: PathBuf,
    /// Whether the source exists now; a missing one is not watched.
    pub exists: bool,
}

/// The watch set: every owned `link` record with `poke`, sorted by destination.
pub fn watch_set(state: &Path) -> Vec<Entry> {
    let mut out: Vec<Entry> = Ledger::load(state)
        .owned
        .values()
        .filter(|r| r.mode == Mode::Link && r.poke)
        .filter_map(|r| {
            let target = r.link_target.as_ref()?;
            let (src, exists) = match std::fs::canonicalize(target) {
                Ok(p) => (p, true),
                Err(_) => (target.clone(), false),
            };
            Some(Entry {
                dst: r.dst.clone(),
                src,
                exists,
            })
        })
        .collect();
    out.sort_by(|a, b| a.dst.cmp(&b.dst));
    out
}

/// Editor temporary files and git internals never poke anything.
pub fn is_ignored(path: &Path) -> bool {
    if path
        .components()
        .any(|c| c.as_os_str() == OsStr::new(".git"))
    {
        return true;
    }
    let Some(name) = path.file_name().and_then(OsStr::to_str) else {
        return false;
    };
    name.ends_with('~')
        || name.ends_with(".swp")
        || name.ends_with(".swx")
        || name.ends_with(".tmp")
        || name.starts_with(".#")
        || name == "4913"
        || name == ".DS_Store"
}

/// The links to poke for a change at `path`: every existing entry whose source is `path` or an
/// ancestor of it (nested entries are all poked).
pub fn affected<'a>(set: &'a [Entry], path: &Path) -> Vec<&'a Path> {
    set.iter()
        .filter(|e| e.exists && path.starts_with(&e.src))
        .map(|e| e.dst.as_path())
        .collect()
}

/// Groups links to poke: each is poked once, [`QUIET_WINDOW`] after the last event. Time is
/// passed in, so tests need no clock.
#[derive(Debug)]
pub struct Batcher {
    window: Duration,
    pending: BTreeSet<PathBuf>,
    deadline: Option<Instant>,
}

impl Batcher {
    /// A batcher with the given quiet window.
    pub fn new(window: Duration) -> Self {
        Batcher {
            window,
            pending: BTreeSet::new(),
            deadline: None,
        }
    }

    /// Note that these links need a poke; the quiet window restarts at `now`.
    pub fn add<'a>(&mut self, now: Instant, dsts: impl IntoIterator<Item = &'a Path>) {
        let mut any = false;
        for d in dsts {
            self.pending.insert(d.to_path_buf());
            any = true;
        }
        if any {
            self.deadline = Some(now + self.window);
        }
    }

    /// When the pending links are due, if any are pending.
    pub fn deadline(&self) -> Option<Instant> {
        self.deadline
    }

    /// The links due at `now` (empty before the deadline); they are no longer pending.
    pub fn take_due(&mut self, now: Instant) -> Vec<PathBuf> {
        match self.deadline {
            Some(d) if now >= d => {
                self.deadline = None;
                std::mem::take(&mut self.pending).into_iter().collect()
            }
            _ => Vec::new(),
        }
    }

    /// Keep only the pending links `keep` accepts (after a reload).
    pub fn retain(&mut self, mut keep: impl FnMut(&Path) -> bool) {
        self.pending.retain(|p| keep(p));
        if self.pending.is_empty() {
            self.deadline = None;
        }
    }
}

/// What to register with `notify` for a set: a directory source recursively, a file source
/// through its parent directory (an editor that replaces the file would orphan a watch on the
/// file itself). Paths shared by entries take the widest mode.
fn wanted_watches(set: &[Entry]) -> BTreeMap<PathBuf, RecursiveMode> {
    let mut out: BTreeMap<PathBuf, RecursiveMode> = BTreeMap::new();
    for e in set.iter().filter(|e| e.exists) {
        let (path, mode) = if e.src.is_dir() {
            (e.src.clone(), RecursiveMode::Recursive)
        } else {
            match e.src.parent() {
                Some(p) => (p.to_path_buf(), RecursiveMode::NonRecursive),
                None => continue,
            }
        };
        let slot = out.entry(path).or_insert(mode);
        if mode == RecursiveMode::Recursive {
            *slot = RecursiveMode::Recursive;
        }
    }
    out
}

/// Whether a change at `path` is the ledger or the active root changing.
fn is_state_change(state: &Path, path: &Path) -> bool {
    path.parent() == Some(state)
        && matches!(
            path.file_name().and_then(OsStr::to_str),
            Some("files.json" | "active")
        )
}

/// Set the link's own access and modification times to now, only if it is still a symlink.
/// Returns whether it was poked.
fn poke(dst: &Path) -> std::io::Result<bool> {
    use rustix::fs::{AtFlags, CWD, Timespec, Timestamps, utimensat};
    if !std::fs::symlink_metadata(dst)?.file_type().is_symlink() {
        return Ok(false);
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let ts = Timespec {
        tv_sec: now.as_secs() as _,
        tv_nsec: now.subsec_nanos() as _,
    };
    utimensat(
        CWD,
        dst,
        &Timestamps {
            last_access: ts,
            last_modification: ts,
        },
        AtFlags::SYMLINK_NOFOLLOW,
    )
    .map_err(std::io::Error::from)?;
    Ok(true)
}

/// `dots watch [--list]`.
pub fn run(ctx: &Context, list: bool) -> Report {
    if ctx.opts.json && !list {
        let d = Diagnostic::from_code(
            "usage-error",
            &[
                (
                    "detail",
                    "`--json` needs `--list`: `dots watch` itself runs until it is stopped",
                ),
                ("help", "dots watch --help"),
            ],
        );
        return Report::failure("watch", ExitCode::Usage, vec![d]);
    }
    if list {
        return list_cmd(ctx);
    }
    watch_loop(ctx)
}

fn list_cmd(ctx: &Context) -> Report {
    let set = watch_set(&ctx.dirs.state);
    let entries: Vec<_> = set
        .iter()
        .map(|e| {
            json!({
                "dst": e.dst.display().to_string(),
                "src": e.src.display().to_string(),
                "exists": e.exists,
            })
        })
        .collect();
    let n = set.len();
    let mut r = Report::ok("watch", json!({ "entries": entries })).with_headline(
        Tone::Info,
        if n == 0 {
            "No poke links to watch".to_string()
        } else {
            format!("{n} poke link{}", if n == 1 { "" } else { "s" })
        },
    );
    if n > 0 {
        let mut t = Table::new().column("link", 6).column("source", 5);
        for e in &set {
            let lead = if e.exists {
                Lead::None
            } else {
                Lead::State(dots_core::State::Dangling)
            };
            t.push(
                Row::named(
                    lead,
                    Cell::path(crate::inspect::tilde(&e.dst, &ctx.dirs.home)),
                )
                .cell(Cell::path(crate::inspect::tilde(&e.src, &ctx.dirs.home))),
            );
        }
        r.push(Block::Section(Section::new("WATCH SET").block(t)));
    }
    r
}

/// Messages from the `notify` callback.
enum Msg {
    Event(Event),
    Error(notify::Error),
}

/// The live watches and the set they were made for.
struct Watching {
    watcher: RecommendedWatcher,
    set: Vec<Entry>,
    active: BTreeMap<PathBuf, RecursiveMode>,
    hinted: bool,
}

impl Watching {
    /// Reload the set from the ledger: unwatch what left, watch what is new, warn about missing
    /// sources. Prints the size of the set when `announce` or when it changed.
    fn reload(&mut self, state: &Path, announce: bool) {
        let new_set = watch_set(state);
        for e in new_set.iter().filter(|e| !e.exists) {
            eprintln!(
                "dots watch: source of {} does not exist: {}",
                e.dst.display(),
                e.src.display()
            );
        }
        let wanted = wanted_watches(&new_set);
        let gone: Vec<PathBuf> = self
            .active
            .iter()
            .filter(|(p, m)| wanted.get(*p) != Some(*m))
            .map(|(p, _)| p.clone())
            .collect();
        for p in gone {
            let _ = self.watcher.unwatch(&p);
            self.active.remove(&p);
        }
        for (p, m) in &wanted {
            if self.active.contains_key(p) {
                continue;
            }
            match self.watcher.watch(p, *m) {
                Ok(()) => {
                    self.active.insert(p.clone(), *m);
                }
                Err(e) => self.report_watch_error(Some(p), &e),
            }
        }
        let changed = new_set != self.set;
        self.set = new_set;
        if announce || changed {
            let n = self.set.iter().filter(|e| e.exists).count();
            eprintln!(
                "dots watch: watching {n} link{}",
                if n == 1 { "" } else { "s" }
            );
        }
    }

    /// One line per failure; the inotify limit gets a hint, once.
    fn report_watch_error(&mut self, path: Option<&Path>, e: &notify::Error) {
        if matches!(e.kind, notify::ErrorKind::MaxFilesWatch) {
            if !self.hinted {
                self.hinted = true;
                eprintln!(
                    "dots watch: out of file watches: raise fs.inotify.max_user_watches \
                     (sysctl) to watch more; watching what fits"
                );
            }
        } else if let Some(p) = path {
            eprintln!("dots watch: cannot watch {}: {e}", p.display());
        } else {
            eprintln!("dots watch: {e}");
        }
    }
}

fn watch_loop(ctx: &Context) -> Report {
    let verbose = ctx.opts.verbose > 0;
    let quiet = ctx.opts.quiet;
    let stop = crate::reconcile::stop_flag();
    let (tx, rx) = mpsc::channel::<Msg>();
    let state = std::fs::canonicalize(&ctx.dirs.state).unwrap_or_else(|_| ctx.dirs.state.clone());
    let watcher = notify::recommended_watcher(move |res: notify::Result<Event>| {
        let _ = tx.send(match res {
            Ok(ev) => Msg::Event(ev),
            Err(e) => Msg::Error(e),
        });
    });
    let watcher = match watcher {
        Ok(w) => w,
        Err(e) => {
            let mut d = Diagnostic::from_code("not-implemented", &[("command", "watch")]);
            d.message = format!("`dots watch` cannot start the file watcher: {e}");
            d.hint = "Check the system's file watch limits.".to_string();
            return Report::failure("watch", ExitCode::Error, vec![d]);
        }
    };
    let mut w = Watching {
        watcher,
        set: Vec::new(),
        active: BTreeMap::new(),
        hinted: false,
    };
    if let Err(e) = w.watcher.watch(&state, RecursiveMode::NonRecursive) {
        w.report_watch_error(Some(&state), &e);
    }
    w.reload(&state, true);

    let mut batcher = Batcher::new(QUIET_WINDOW);
    let mut reload_due: Option<Instant> = None;
    while !stop.load(Ordering::SeqCst) {
        let now = Instant::now();
        let wait = [batcher.deadline(), reload_due]
            .into_iter()
            .flatten()
            .min()
            .map_or(TICK, |d| d.saturating_duration_since(now).min(TICK));
        match rx.recv_timeout(wait) {
            Ok(Msg::Event(ev)) => {
                // Reads by the app itself must not poke its own link.
                if !matches!(ev.kind, EventKind::Access(_)) {
                    let now = Instant::now();
                    for path in &ev.paths {
                        if is_state_change(&state, path) {
                            reload_due = Some(now + QUIET_WINDOW);
                        } else if !is_ignored(path) {
                            batcher.add(now, affected(&w.set, path));
                        }
                    }
                }
            }
            Ok(Msg::Error(e)) => w.report_watch_error(None, &e),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        let now = Instant::now();
        if reload_due.is_some_and(|d| now >= d) {
            reload_due = None;
            w.reload(&state, false);
            batcher.retain(|p| w.set.iter().any(|e| e.exists && e.dst == p));
        }
        let due = batcher.take_due(now);
        if due.is_empty() {
            continue;
        }
        let mut poked = 0usize;
        for dst in &due {
            match poke(dst) {
                Ok(true) => {
                    poked += 1;
                    if verbose && !quiet {
                        eprintln!("dots watch: poked {}", dst.display());
                    }
                }
                Ok(false) => {}
                Err(e) => eprintln!("dots watch: cannot poke {}: {e}", dst.display()),
            }
        }
        if poked > 0 && !quiet {
            eprintln!(
                "dots watch: poked {poked} link{}",
                if poked == 1 { "" } else { "s" }
            );
        }
    }
    Report::ok("watch", serde_json::Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(dst: &str, src: &str) -> Entry {
        Entry {
            dst: dst.into(),
            src: src.into(),
            exists: true,
        }
    }

    #[test]
    fn ignore_list() {
        for p in [
            "/r/p/.git/index",
            "/r/p/.git",
            "/r/p/a/.git/objects/x",
            "/r/p/config~",
            "/r/p/.config.toml.swp",
            "/r/p/x.swx",
            "/r/p/x.tmp",
            "/r/p/.#x",
            "/r/p/4913",
            "/r/p/.DS_Store",
        ] {
            assert!(is_ignored(Path::new(p)), "{p}");
        }
        for p in [
            "/r/p/config.toml",
            "/r/p/.gitignore",
            "/r/p/dir.git/x",
            "/r/p/49130",
        ] {
            assert!(!is_ignored(Path::new(p)), "{p}");
        }
    }

    #[test]
    fn a_file_entry_matches_only_its_file_and_a_dir_entry_everything_under_it() {
        let set = vec![
            entry("/h/cfg.toml", "/r/p/cfg.toml"),
            entry("/h/dir", "/r/p/dir"),
        ];
        assert_eq!(
            affected(&set, Path::new("/r/p/cfg.toml")),
            [Path::new("/h/cfg.toml")]
        );
        assert!(affected(&set, Path::new("/r/p/other.toml")).is_empty());
        assert!(affected(&set, Path::new("/r/p/cfg.toml.bak")).is_empty());
        assert_eq!(affected(&set, Path::new("/r/p/dir")), [Path::new("/h/dir")]);
        assert_eq!(
            affected(&set, Path::new("/r/p/dir/themes/dark.toml")),
            [Path::new("/h/dir")]
        );
        assert!(affected(&set, Path::new("/r/p/dirx/a")).is_empty());
    }

    #[test]
    fn nested_entries_are_all_poked_and_missing_sources_never() {
        let mut gone = entry("/h/gone", "/r/p/dir/gone");
        gone.exists = false;
        let set = vec![
            entry("/h/dir", "/r/p/dir"),
            entry("/h/dir/sub", "/r/p/dir/sub"),
            gone,
        ];
        assert_eq!(
            affected(&set, Path::new("/r/p/dir/sub/x")),
            [Path::new("/h/dir"), Path::new("/h/dir/sub")]
        );
        assert_eq!(
            affected(&set, Path::new("/r/p/dir/a")),
            [Path::new("/h/dir")]
        );
        assert_eq!(
            affected(&set, Path::new("/r/p/dir/gone")),
            [Path::new("/h/dir")]
        );
    }

    #[test]
    fn a_burst_is_one_poke_after_the_quiet_window() {
        let t0 = Instant::now();
        let mut b = Batcher::new(QUIET_WINDOW);
        let l = Path::new("/h/dir");
        b.add(t0, [l]);
        b.add(t0 + Duration::from_millis(20), [l]);
        b.add(t0 + Duration::from_millis(50), [l]);
        // Not due 200 ms after the first event: the last one was 150 ms ago.
        assert!(b.take_due(t0 + Duration::from_millis(200)).is_empty());
        assert_eq!(b.deadline(), Some(t0 + Duration::from_millis(250)));
        assert_eq!(b.take_due(t0 + Duration::from_millis(250)), [l]);
        assert!(b.take_due(t0 + Duration::from_secs(5)).is_empty());
        assert_eq!(b.deadline(), None);
    }

    #[test]
    fn an_event_without_links_starts_no_window() {
        let t0 = Instant::now();
        let mut b = Batcher::new(QUIET_WINDOW);
        b.add(t0, std::iter::empty());
        assert_eq!(b.deadline(), None);
    }

    #[test]
    fn two_windows_make_two_pokes() {
        let t0 = Instant::now();
        let mut b = Batcher::new(QUIET_WINDOW);
        let (a, c) = (Path::new("/h/a"), Path::new("/h/c"));
        b.add(t0, [a]);
        assert_eq!(b.take_due(t0 + QUIET_WINDOW), [a]);
        let t1 = t0 + Duration::from_secs(1);
        b.add(t1, [a, c]);
        assert_eq!(b.take_due(t1 + QUIET_WINDOW), [a, c]);
    }

    #[test]
    fn retain_drops_links_that_left_the_set() {
        let t0 = Instant::now();
        let mut b = Batcher::new(QUIET_WINDOW);
        b.add(t0, [Path::new("/h/a"), Path::new("/h/c")]);
        b.retain(|p| p == Path::new("/h/c"));
        assert_eq!(b.take_due(t0 + QUIET_WINDOW), [Path::new("/h/c")]);
        b.add(t0, [Path::new("/h/a")]);
        b.retain(|_| false);
        assert_eq!(b.deadline(), None);
    }

    #[test]
    fn state_changes_are_the_ledger_and_the_active_link() {
        let s = Path::new("/s");
        assert!(is_state_change(s, Path::new("/s/files.json")));
        assert!(is_state_change(s, Path::new("/s/active")));
        assert!(!is_state_change(s, Path::new("/s/journal.jsonl")));
        assert!(!is_state_change(s, Path::new("/s/gen/files.json")));
    }

    #[test]
    fn file_sources_are_watched_through_their_parent() {
        let dir = tempfile::tempdir().unwrap();
        let d = std::fs::canonicalize(dir.path()).unwrap();
        std::fs::create_dir_all(d.join("p/sub")).unwrap();
        std::fs::write(d.join("p/f"), "").unwrap();
        let set = vec![
            entry("/h/f", d.join("p/f").to_str().unwrap()),
            entry("/h/sub", d.join("p/sub").to_str().unwrap()),
        ];
        let w = wanted_watches(&set);
        assert_eq!(w.get(&d.join("p")), Some(&RecursiveMode::NonRecursive));
        assert_eq!(w.get(&d.join("p/sub")), Some(&RecursiveMode::Recursive));
    }
}
