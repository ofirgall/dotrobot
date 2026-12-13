//! The TUI against a fake backend: layout snapshots per width, navigation, the keymap, the
//! command line, confirmations, the mouse and monochrome output.
//!
//! Snapshots are text files under `tests/snapshots/`; `DOTS_UPDATE_GOLDEN=1` rewrites them.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use dots_core::Report;
use dots_tui::app::{Clock, Mode};
use dots_tui::nav::{Node, ViewId};
use dots_tui::{
    App, ColorMode, FakeBackend, SnapshotKey, TerminalJob, TuiOptions, render_to_string,
};
use serde_json::Value;

/// 2026-06-01T12:00:00Z: the fixtures' "now".
fn clock() -> Clock {
    Arc::new(|| SystemTime::UNIX_EPOCH + Duration::from_secs(1_780_315_200))
}

fn fixture_named(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn fixture() -> Value {
    fixture_named("world.json")
}

/// A backend answering every query in `world.json` (keys are argv joined by spaces).
fn backend() -> FakeBackend {
    backend_of("world.json")
}

fn backend_of(fixture: &str) -> FakeBackend {
    let mut b = FakeBackend::new();
    if let Value::Object(m) = fixture_named(fixture) {
        for (k, v) in m {
            let argv: Vec<&str> = k.split(' ').collect();
            b = b.with_data(&argv, v);
        }
    }
    b.with(&["sources"], Report::not_implemented("sources"))
}

fn app_with(b: Arc<FakeBackend>, opts: TuiOptions) -> App {
    App::with_clock(b, &opts, clock())
}

fn app() -> (App, Arc<FakeBackend>) {
    let b = Arc::new(backend());
    (app_with(b.clone(), TuiOptions::default()), b)
}

/// Draw and wait for the queries the frame asked for, until nothing is loading.
fn settle(app: &mut App, w: u16, h: u16) -> String {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let screen = render_to_string(app, w, h);
        if !app.busy() {
            return screen;
        }
        assert!(Instant::now() < deadline, "still loading:\n{screen}");
        app.pump_wait(Duration::from_millis(100));
    }
}

fn press(app: &mut App, code: KeyCode) {
    app.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn ctrl(app: &mut App, c: char) {
    app.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL));
}

fn typ(app: &mut App, text: &str) {
    for c in text.chars() {
        press(app, KeyCode::Char(c));
    }
}

fn snapshot(name: &str, text: &str) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/snapshots");
    dots_testkit::Golden::new("unused", &dir).compare(&dir.join(format!("{name}.txt")), text);
}

/// Move down in the focused column until the highlighted row is `key`.
fn select(app: &mut App, key: &str) {
    for _ in 0..40 {
        if app.selected_key().as_deref() == Some(key) {
            return;
        }
        press(app, KeyCode::Char('j'));
    }
    panic!("no row {key} (at {:?})", app.selected_key());
}

/// The cell of the first `text` at or right of column `min_x` on screen.
fn find(screen: &str, text: &str, min_x: usize) -> (u16, u16) {
    for (y, line) in screen.lines().enumerate() {
        let chars: Vec<char> = line.chars().collect();
        let needle: Vec<char> = text.chars().collect();
        for x in min_x..chars.len().saturating_sub(needle.len() - 1) {
            if chars[x..x + needle.len()] == needle[..] {
                return (x as u16, y as u16);
            }
        }
    }
    panic!("{text:?} is not on screen:\n{screen}");
}

fn mouse(app: &mut App, kind: MouseEventKind, (x, y): (u16, u16), at: Instant) {
    app.handle_mouse(
        MouseEvent {
            kind,
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        },
        at,
    );
}

// ------------------------------------------------------------------ layout

#[test]
fn home_at_each_width() {
    for (w, h) in [(160, 45), (120, 40), (80, 30), (50, 24)] {
        let (mut app, _) = app();
        let screen = settle(&mut app, w, h);
        snapshot(&format!("home-{w}"), &screen);
    }
}

#[test]
fn a_package_at_each_width() {
    for (w, h) in [(160, 45), (120, 40), (80, 30), (50, 24)] {
        let (mut app, _) = app();
        settle(&mut app, w, h);
        press(&mut app, KeyCode::Char('3'));
        settle(&mut app, w, h);
        select(&mut app, "fd");
        press(&mut app, KeyCode::Char('l'));
        let screen = settle(&mut app, w, h);
        assert_eq!(app.stack.last(), Some(&Node::Package("fd".into())));
        snapshot(&format!("package-{w}"), &screen);
    }
}

#[test]
fn the_first_frame_draws_before_any_data() {
    let b = Arc::new(backend().with_delay(Duration::from_secs(3)));
    let mut app = app_with(b, TuiOptions::default());
    let screen = render_to_string(&mut app, 120, 20);
    assert!(screen.contains("Loading"), "{screen}");
    snapshot("loading-120", &screen);
}

#[test]
fn the_views_count_what_needs_attention() {
    let (mut app, _) = app();
    let screen = settle(&mut app, 160, 45);
    let line = |name: &str| {
        let l = screen.lines().find(|l| l.contains(name)).unwrap();
        l.chars().take(18).collect::<String>()
    };
    // Home 6 (5 from status plus the failed run), Packages 3 (outdated, drift, missing), Todo 2, History 1.
    assert!(line("1  Home").contains(" 6"), "{screen}");
    assert!(screen.contains("6 things need attention"), "{screen}");
    assert!(line("3  Packages").contains(" 3"), "{screen}");
    assert!(line("5  Todo").contains(" 2"), "{screen}");
    assert!(line("6  History").contains(" 1"), "{screen}");
    // Zero is left out.
    assert!(
        !line("8  Machine")
            .chars()
            .any(|c| c.is_ascii_digit() && c != '8'),
        "{screen}"
    );
}

// ------------------------------------------------------------------ responsiveness and refresh

#[test]
fn keys_work_while_a_slow_query_runs() {
    let b = Arc::new(backend().delay_for(&["status", "--all"], Duration::from_secs(3)));
    let mut app = app_with(b, TuiOptions::default());
    render_to_string(&mut app, 120, 30);
    assert!(app.busy());
    let t = Instant::now();
    press(&mut app, KeyCode::Char('5'));
    render_to_string(&mut app, 120, 30);
    press(&mut app, KeyCode::Char('j'));
    let screen = render_to_string(&mut app, 120, 30);
    assert!(
        t.elapsed() < Duration::from_millis(500),
        "input waited for the query"
    );
    assert_eq!(app.stack.last(), Some(&Node::View(ViewId::Todo)));
    assert!(app.busy(), "the slow query is still running");
    assert!(screen.contains("Todo"), "{screen}");
}

#[test]
fn ctrl_r_refreshes_everything_and_passes_refresh_to_status() {
    let b = Arc::new(backend());
    let all = fixture()["status --all"].clone();
    b.set(&["status", "--all", "--refresh"], Report::ok("status", all));
    let mut app = app_with(b.clone(), TuiOptions::default());
    settle(&mut app, 160, 45);
    assert_eq!(b.count(&["status", "--all"]), 1);
    assert_eq!(b.count(&["log"]), 1);
    ctrl(&mut app, 'r');
    let screen = render_to_string(&mut app, 160, 45);
    assert!(screen.contains("Refreshing everything"), "{screen}");
    let screen = settle(&mut app, 160, 45);
    assert_eq!(b.count(&["status", "--all", "--refresh"]), 1);
    assert_eq!(b.count(&["log"]), 2, "every query runs again");
    // The status bar says when it is done.
    app.pump();
    let screen2 = render_to_string(&mut app, 160, 45);
    assert!(
        screen2.contains("Refreshed everything."),
        "{screen}\n{screen2}"
    );
    // `r` refreshes only the focused column, without --refresh.
    press(&mut app, KeyCode::Char('8'));
    settle(&mut app, 160, 45);
    let facts = b.count(&["facts"]);
    let logs = b.count(&["log"]);
    press(&mut app, KeyCode::Char('r'));
    settle(&mut app, 160, 45);
    assert_eq!(b.count(&["facts"]), facts + 1);
    assert_eq!(b.count(&["log"]), logs);
    app.pump();
    let screen = render_to_string(&mut app, 160, 45);
    assert!(
        screen.contains("Refreshed Machine (installed versions from the cache; Ctrl-r asks again)"),
        "{screen}"
    );
}

// ------------------------------------------------------------------ navigation

#[test]
fn walking_from_a_bundle_to_a_dependency_and_back() {
    let (mut app, _) = app();
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('2'));
    settle(&mut app, 160, 45);
    select(&mut app, "base");
    press(&mut app, KeyCode::Char('l'));
    settle(&mut app, 160, 45);
    assert_eq!(app.stack.last(), Some(&Node::Bundle("base".into())));
    select(&mut app, "pkg-fd");
    press(&mut app, KeyCode::Enter);
    settle(&mut app, 160, 45);
    assert_eq!(app.stack.last(), Some(&Node::Package("fd".into())));
    select(&mut app, "dep-0-ripgrep");
    press(&mut app, KeyCode::Right);
    let screen = settle(&mut app, 160, 45);
    assert_eq!(app.stack.last(), Some(&Node::Package("ripgrep".into())));
    assert!(screen.contains("Bundles › base › fd › ripgrep"), "{screen}");
    for _ in 0..3 {
        press(&mut app, KeyCode::Char('h'));
    }
    settle(&mut app, 160, 45);
    assert_eq!(app.stack.last(), Some(&Node::View(ViewId::Bundles)));
    assert_eq!(
        app.selected_key().as_deref(),
        Some("base"),
        "the cursor is where it was"
    );
}

#[test]
fn tab_jumps_between_sections() {
    let (mut app, _) = app();
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('3'));
    settle(&mut app, 160, 45);
    let first = app.selected_key();
    press(&mut app, KeyCode::Tab);
    let second = app.selected_key();
    assert_ne!(first, second);
    // "Up to date" starts with bat.
    assert_eq!(second.as_deref(), Some("bat"));
    press(&mut app, KeyCode::BackTab);
    assert_eq!(app.selected_key(), first);
}

#[test]
fn filter_narrows_the_list() {
    let (mut app, _) = app();
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('3'));
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('/'));
    typ(&mut app, "rip");
    press(&mut app, KeyCode::Enter);
    let screen = settle(&mut app, 160, 45);
    assert_eq!(app.selected_key().as_deref(), Some("ripgrep"));
    assert!(!screen.contains("neovim"), "{screen}");
    assert!(screen.contains("filter: rip"), "{screen}");
}

// ------------------------------------------------------------------ keymap, command line, actions

#[test]
fn a_rebound_key_shows_in_the_footer_and_works() {
    let b = Arc::new(backend());
    let opts = TuiOptions {
        keys: vec![("tick".into(), "x".into())],
        ..TuiOptions::default()
    };
    let mut app = app_with(b.clone(), opts);
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('5'));
    let screen = settle(&mut app, 160, 45);
    let footer = screen.lines().last().unwrap();
    assert!(footer.contains("x mark done"), "{footer}");
    assert!(!footer.contains("Space"), "{footer}");
    press(&mut app, KeyCode::Char(' '));
    settle(&mut app, 160, 45);
    assert_eq!(b.count(&["todo", "done", "karabiner/permissions"]), 0);
    press(&mut app, KeyCode::Char('x'));
    settle(&mut app, 160, 45);
    assert_eq!(b.count(&["todo", "done", "karabiner/permissions"]), 1);
}

#[test]
fn bad_key_overrides_are_reported_and_the_defaults_kept() {
    let b = Arc::new(backend());
    let opts = TuiOptions {
        keys: vec![("fly".into(), "f".into()), ("tick".into(), "ctrl-".into())],
        ..TuiOptions::default()
    };
    let mut app = app_with(b, opts);
    let screen = settle(&mut app, 160, 45);
    assert!(screen.contains("ui.toml"), "{screen}");
    assert_eq!(app.keymap.errors.len(), 2);
    assert_eq!(app.keymap.label(dots_tui::keymap::Action::Tick), "Space");
}

#[test]
fn the_command_line_runs_a_query_and_says_what_ran() {
    let (mut app, b) = app();
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char(':'));
    typ(&mut app, "dots facts");
    let typing = render_to_string(&mut app, 160, 45);
    assert!(typing.contains(":dots facts"), "{typing}");
    press(&mut app, KeyCode::Enter);
    let screen = settle(&mut app, 160, 45);
    assert!(screen.contains("ran: dots facts"), "{screen}");
    assert_eq!(app.stack.last(), Some(&Node::Command(vec!["facts".into()])));
    assert!(b.count(&["facts"]) >= 1);
}

#[test]
fn undo_asks_first_and_enter_cancels() {
    let (mut app, b) = app();
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('6'));
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('.'));
    let menu = render_to_string(&mut app, 160, 45);
    assert!(menu.contains("Undo this run"), "{menu}");
    assert!(menu.contains("dots restore r-2"), "{menu}");
    press(&mut app, KeyCode::Enter);
    let confirm = render_to_string(&mut app, 160, 45);
    assert!(matches!(app.mode, Mode::Confirm { yes: false, .. }));
    assert!(
        confirm.contains("This runs `dots restore r-2`"),
        "{confirm}"
    );
    assert!(
        confirm.contains("[ No ]") && confirm.contains("[ Yes ]"),
        "{confirm}"
    );
    snapshot("confirm-80", &render_to_string(&mut app, 80, 24));
    press(&mut app, KeyCode::Enter);
    let screen = settle(&mut app, 160, 45);
    assert_eq!(app.mode, Mode::Normal);
    assert!(screen.contains("Cancelled."), "{screen}");
    assert_eq!(b.count(&["restore", "r-2"]), 0);
    assert!(b.terminal_calls().is_empty());
}

#[test]
fn apply_hands_the_terminal_over() {
    let (mut app, b) = app();
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('3'));
    settle(&mut app, 160, 45);
    select(&mut app, "fd");
    press(&mut app, KeyCode::Char('u'));
    // The plan first, with "no" highlighted: Enter cancels.
    let screen = settle(&mut app, 160, 45);
    assert!(
        matches!(app.mode, Mode::Plan { yes: false, .. }),
        "{screen}"
    );
    assert!(screen.contains("Before dots upgrade fd"), "{screen}");
    assert!(screen.contains("+ install  fd"), "{screen}");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.take_terminal_request(), None);
    press(&mut app, KeyCode::Char('u'));
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('y'));
    let job = TerminalJob::Dots(vec!["upgrade".to_string(), "fd".to_string()]);
    assert_eq!(app.take_terminal_request(), Some(job.clone()));
    app.after_terminal(&job, 0);
    let screen = settle(&mut app, 160, 45);
    assert!(screen.contains("ran: dots upgrade fd"), "{screen}");
    // Only the dry run (then the plan, since the fake has no dry run) ran in-process.
    assert!(
        b.calls()
            .iter()
            .filter(|c| c[0] == "upgrade")
            .all(|c| c.contains(&"--dry-run".to_string())),
        "the upgrade itself never runs in-process"
    );
    assert!(
        b.calls()
            .contains(&vec!["plan".to_string(), "fd".to_string()])
    );
}

#[test]
fn ticking_off_goes_on_to_the_next_open_todo_and_reopening_keeps_the_row() {
    let (mut app, b) = app();
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('5'));
    settle(&mut app, 160, 45);
    assert_eq!(app.selected_key().as_deref(), Some("karabiner/permissions"));
    let mut todo = fixture()["todo"].clone();
    todo["actions"][0]["status"] = "done".into();
    todo["pending"] = 1.into();
    b.set(&["todo"], Report::ok("todo", todo.clone()));
    press(&mut app, KeyCode::Char(' '));
    let screen = settle(&mut app, 160, 45);
    assert_eq!(b.count(&["todo", "done", "karabiner/permissions"]), 1);
    assert!(
        screen.contains("ran: dots todo done karabiner/permissions"),
        "{screen}"
    );
    // The highlight goes on to the next open todo rather than following the closed one.
    assert_eq!(app.selected_key().as_deref(), Some("git/signing"));
    // Back on the closed one (the done section is unfolded on demand), Space reopens it.
    select(&mut app, "todo:closed");
    press(&mut app, KeyCode::Enter);
    settle(&mut app, 160, 45);
    select(&mut app, "karabiner/permissions");
    todo["actions"][0]["status"] = "pending".into();
    todo["pending"] = 2.into();
    b.set(&["todo"], Report::ok("todo", todo));
    press(&mut app, KeyCode::Char(' '));
    settle(&mut app, 160, 45);
    assert_eq!(b.count(&["todo", "reopen", "karabiner/permissions"]), 1);
    assert_eq!(app.selected_key().as_deref(), Some("karabiner/permissions"));
}

#[test]
fn closing_the_last_open_todo_goes_back_to_the_one_before() {
    let (mut app, b) = app();
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('5'));
    settle(&mut app, 160, 45);
    select(&mut app, "git/signing");
    let mut todo = fixture()["todo"].clone();
    todo["actions"][1]["status"] = "skipped".into();
    todo["pending"] = 1.into();
    b.set(&["todo"], Report::ok("todo", todo));
    press(&mut app, KeyCode::Char('s'));
    settle(&mut app, 160, 45);
    assert_eq!(b.count(&["todo", "skip", "git/signing"]), 1);
    assert_eq!(app.selected_key().as_deref(), Some("karabiner/permissions"));
}

#[test]
fn help_lists_every_key_and_the_text_selection_note() {
    let (mut app, _) = app();
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('?'));
    let screen = render_to_string(&mut app, 160, 60);
    assert!(screen.contains("tick"), "{screen}");
    assert!(screen.contains("hold Shift (Option on iTerm2)"), "{screen}");
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.mode, Mode::Normal);
}

#[test]
fn esc_steps_out_and_quits_only_from_home() {
    let (mut app, _) = app();
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('3'));
    settle(&mut app, 160, 45);
    select(&mut app, "fd");
    press(&mut app, KeyCode::Enter);
    settle(&mut app, 160, 45);
    let at_fd = app.stack.clone();
    // Overlays close without leaving the package.
    for open in ['?', '.', ':', '/'] {
        press(&mut app, KeyCode::Char(open));
        assert_ne!(app.mode, Mode::Normal, "{open} opens something");
        press(&mut app, KeyCode::Esc);
        assert_eq!(app.mode, Mode::Normal, "Esc closes what {open} opened");
        assert_eq!(app.stack, at_fd, "Esc after {open} stays on fd");
        assert!(!app.quit);
    }
    // The drill-down, then the panel, then Home, then out.
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.stack.last(), Some(&Node::View(ViewId::Packages)));
    press(&mut app, KeyCode::Char('/'));
    typ(&mut app, "rip");
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Esc);
    assert_eq!(
        app.stack.last(),
        Some(&Node::View(ViewId::Packages)),
        "the filter goes first"
    );
    let screen = settle(&mut app, 160, 45);
    assert!(!screen.contains("filter: rip"), "{screen}");
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.stack.last(), Some(&Node::View(ViewId::Home)));
    assert!(!app.quit);
    press(&mut app, KeyCode::Esc);
    assert!(app.quit);
}

#[test]
fn q_quits_from_anywhere_in_normal_mode() {
    let (mut app, _) = app();
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('3'));
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Char('q'));
    assert!(app.quit);
}

// ------------------------------------------------------------------ mouse

#[test]
fn click_selects_and_double_click_opens() {
    let (mut app, _) = app();
    let screen = settle(&mut app, 160, 45);
    let todo = find(&screen, "5  Todo", 0);
    let t = Instant::now();
    mouse(&mut app, MouseEventKind::Down(MouseButton::Left), todo, t);
    assert_eq!(
        app.stack.last(),
        Some(&Node::Views),
        "the views column takes the focus"
    );
    assert_eq!(app.selected_key().as_deref(), Some("Todo"));
    let screen = settle(&mut app, 160, 45);
    assert_eq!(find(&screen, "5  Todo", 0), todo);
    mouse(
        &mut app,
        MouseEventKind::Down(MouseButton::Left),
        todo,
        t + Duration::from_millis(150),
    );
    assert_eq!(app.stack.last(), Some(&Node::View(ViewId::Todo)));
}

#[test]
fn slow_clicks_do_not_open() {
    let (mut app, _) = app();
    let screen = settle(&mut app, 160, 45);
    let todo = find(&screen, "5  Todo", 0);
    let t = Instant::now();
    mouse(&mut app, MouseEventKind::Down(MouseButton::Left), todo, t);
    settle(&mut app, 160, 45);
    mouse(
        &mut app,
        MouseEventKind::Down(MouseButton::Left),
        todo,
        t + Duration::from_millis(900),
    );
    assert_eq!(app.stack.last(), Some(&Node::Views));
}

#[test]
fn the_wheel_scrolls_the_column_under_the_pointer_without_focusing_it() {
    let (mut app, _) = app();
    settle(&mut app, 160, 45);
    // Focus the views on Packages: the package list is the column to their right.
    press(&mut app, KeyCode::Char('3'));
    press(&mut app, KeyCode::Char('h'));
    let screen = settle(&mut app, 160, 12);
    assert_eq!(app.stack, vec![Node::Views]);
    assert_eq!(app.selected_key().as_deref(), Some("Packages"));
    let (x, y) = find(&screen, "packages need attention", 19);
    mouse(&mut app, MouseEventKind::ScrollDown, (x, y), Instant::now());
    let after = settle(&mut app, 160, 12);
    assert_eq!(app.stack, vec![Node::Views], "focus stays");
    assert_eq!(
        app.selected_key().as_deref(),
        Some("Packages"),
        "the cursor stays"
    );
    assert!(
        !after.contains("packages need attention"),
        "the list scrolled:\n{after}"
    );
}

#[test]
fn right_click_opens_the_action_menu() {
    let (mut app, _) = app();
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('3'));
    let screen = settle(&mut app, 160, 45);
    let fd = find(&screen, "fd ", 20);
    mouse(
        &mut app,
        MouseEventKind::Down(MouseButton::Right),
        fd,
        Instant::now(),
    );
    assert_eq!(app.selected_key().as_deref(), Some("fd"));
    let Mode::Menu { items, .. } = &app.mode else {
        panic!("no menu: {:?}", app.mode);
    };
    let lines: Vec<String> = items.iter().map(|a| a.command_line()).collect();
    assert_eq!(lines, ["dots upgrade fd", "dots apply fd"]);
}

#[test]
fn footer_hints_and_the_age_are_clickable() {
    let (mut app, b) = app();
    let screen = settle(&mut app, 160, 45);
    let footer_y = screen.lines().count() as u16 - 1;
    let help_x = screen.lines().last().unwrap().find("? help").unwrap() as u16;
    mouse(
        &mut app,
        MouseEventKind::Down(MouseButton::Left),
        (help_x, footer_y),
        Instant::now(),
    );
    assert!(matches!(app.mode, Mode::Help { .. }));
    press(&mut app, KeyCode::Esc);
    let screen = settle(&mut app, 160, 45);
    let age = find(&screen, "checked", 0);
    let n = b.count(&["status", "--all"]);
    mouse(
        &mut app,
        MouseEventKind::Down(MouseButton::Left),
        age,
        Instant::now() + Duration::from_secs(1),
    );
    settle(&mut app, 160, 45);
    assert_eq!(b.count(&["status", "--all"]), n + 1);
}

#[test]
fn with_the_mouse_off_clicks_do_nothing() {
    let b = Arc::new(backend());
    let mut app = app_with(
        b,
        TuiOptions {
            mouse: false,
            ..TuiOptions::default()
        },
    );
    let screen = settle(&mut app, 160, 45);
    let todo = find(&screen, "5  Todo", 0);
    mouse(
        &mut app,
        MouseEventKind::Down(MouseButton::Left),
        todo,
        Instant::now(),
    );
    assert_eq!(app.stack.last(), Some(&Node::View(ViewId::Home)));
}

// ------------------------------------------------------------------ color

#[test]
fn no_color_draws_without_colors_and_keeps_the_words() {
    let b = Arc::new(backend());
    let mut app = app_with(
        b,
        TuiOptions {
            color: ColorMode::None,
            ..TuiOptions::default()
        },
    );
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('3'));
    settle(&mut app, 160, 45);
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 45)).unwrap();
    term.draw(|f| app.draw(f)).unwrap();
    let buf = term.backend().buffer().clone();
    for cell in buf.content() {
        assert_eq!(
            cell.fg,
            ratatui::style::Color::Reset,
            "a colored cell: {cell:?}"
        );
        assert_eq!(
            cell.bg,
            ratatui::style::Color::Reset,
            "a colored cell: {cell:?}"
        );
    }
    let text = dots_tui::buffer_text(&buf);
    for word in ["outdated", "drift", "missing", "ok"] {
        assert!(text.contains(word), "{word} is missing:\n{text}");
    }
}

// ------------------------------------------------------------------ panels (tasks 3.x)

/// The package `fd` detail, focused.
fn open_fd(app: &mut App) -> String {
    settle(app, 160, 45);
    press(app, KeyCode::Char('3'));
    settle(app, 160, 45);
    select(app, "fd");
    press(app, KeyCode::Char('l'));
    settle(app, 160, 45)
}

#[test]
fn home_groups_show_six_rows_then_a_row_that_opens_the_filtered_list() {
    let mut world = fixture();
    let items = world["status --all"]["items"].as_array_mut().unwrap();
    for n in 0..8 {
        items.push(serde_json::json!({
            "area": "packages", "name": format!("tool{n}"), "package": format!("tool{n}"),
            "provider": "brew", "state": "outdated", "have": "1.0", "latest": "2.0",
            "detail": "", "hints": []
        }));
    }
    items.push(serde_json::json!({
        "area": "bins", "name": "bt", "package": "brotab", "provider": null, "state": "drift",
        "detail": "2 different copies on PATH", "hints": ["dots which bt"]
    }));
    let b = backend().with_data(&["status", "--all"], world["status --all"].clone());
    let mut app = app_with(Arc::new(b), TuiOptions::default());
    let screen = settle(&mut app, 160, 45);
    // The context line is in the top bar only.
    assert_eq!(
        screen.matches("main @ 1a2b3c4").count(),
        1,
        "only in the top bar:\n{screen}"
    );
    assert!(screen.contains("Needs attention  3"), "{screen}");
    assert!(
        screen.contains("2 different copies on PATH"),
        "bins count too:\n{screen}"
    );
    assert!(screen.contains("and 3 more → Packages"), "{screen}");
    let updates = screen
        .lines()
        .filter(|l| {
            l.split('│')
                .nth(1)
                .is_some_and(|c| c.contains("↑ outdated"))
        })
        .count();
    assert_eq!(updates, 6, "{screen}");
    select(&mut app, "more-updates");
    press(&mut app, KeyCode::Enter);
    let screen = settle(&mut app, 160, 45);
    assert_eq!(app.stack.last(), Some(&Node::View(ViewId::Packages)));
    assert!(screen.contains("tool7"), "{screen}");
    assert!(!screen.contains("neovim"), "filtered to updates:\n{screen}");
}

#[test]
fn conditions_read_as_sentences_with_their_source() {
    let (mut app, _) = app();
    let screen = open_fd(&mut app);
    assert!(
        screen.contains("✓  only on macOS — this machine: yes   (from the package)"),
        "{screen}"
    );
    assert!(
        screen.contains("✗  only on machines tagged remote (this machine: work)"),
        "{screen}"
    );
    assert!(screen.contains("(from bundle cli)"), "{screen}");
}

#[test]
fn history_rows_show_when_what_and_how_it_went() {
    let (mut app, _) = app();
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('6'));
    let screen = settle(&mut app, 160, 45);
    let row = screen
        .lines()
        .find(|l| l.contains("✗  Jun  1 10:00 · 2h ago"))
        .unwrap_or_else(|| panic!("{screen}"));
    assert!(row.contains("✗"), "failed runs are marked: {row}");
    assert!(row.contains("apply"), "{row}");
    assert!(row.contains("2 changes · 1 failed"), "{row}");
    // Without a recorded command (an older journal): labelled as such.
    assert!(screen.contains("apply (older run)"), "{screen}");
    // The run's details: failures first.
    let failed = find(&screen, "Failed  1", 60).1;
    let changes = find(&screen, "Changes", 60).1;
    assert!(failed < changes, "{screen}");
}

#[test]
fn a_bundle_member_that_does_not_apply_says_why_in_full() {
    let (mut app, _) = app();
    settle(&mut app, 120, 40);
    press(&mut app, KeyCode::Char('2'));
    settle(&mut app, 120, 40);
    select(&mut app, "dev");
    press(&mut app, KeyCode::Char('l'));
    let screen = settle(&mut app, 120, 40);
    let text: String = screen
        .lines()
        .map(|l| l.split('│').nth(1).unwrap_or(""))
        .collect::<Vec<_>>()
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        text.contains(
            "only on Linux and on machines tagged desktop or laptop (this machine: work)"
        ),
        "{screen}"
    );
}

#[test]
fn s_skips_the_highlighted_todo() {
    let (mut app, b) = app();
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('5'));
    settle(&mut app, 160, 45);
    assert_eq!(app.selected_key().as_deref(), Some("karabiner/permissions"));
    press(&mut app, KeyCode::Char('s'));
    let screen = settle(&mut app, 160, 45);
    assert_eq!(b.count(&["todo", "skip", "karabiner/permissions"]), 1);
    assert!(
        screen.contains("ran: dots todo skip karabiner/permissions"),
        "{screen}"
    );
}

#[test]
fn tab_moves_between_the_sections_of_a_package() {
    let (mut app, _) = app();
    open_fd(&mut app);
    assert_eq!(app.selected_key().as_deref(), Some("path-0"));
    press(&mut app, KeyCode::Tab);
    assert_eq!(app.selected_key().as_deref(), Some("cond-0"));
    press(&mut app, KeyCode::Tab);
    assert_eq!(app.selected_key().as_deref(), Some("provider-brew"));
    press(&mut app, KeyCode::BackTab);
    assert_eq!(app.selected_key().as_deref(), Some("cond-0"));
}

#[test]
fn a_typed_upgrade_runs_the_same_command_in_the_terminal() {
    let (mut app, _) = app();
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char(':'));
    typ(&mut app, "upgrade bottom");
    press(&mut app, KeyCode::Enter);
    let job = TerminalJob::Dots(vec!["upgrade".into(), "bottom".into()]);
    assert_eq!(app.take_terminal_request(), Some(job.clone()));
    app.after_terminal(&job, 0);
    let screen = settle(&mut app, 160, 45);
    assert!(
        screen.contains("ran: dots upgrade bottom  exit 0"),
        "{screen}"
    );
}

#[test]
fn bundle_rows_line_up_across_sections() {
    let (mut app, _) = app();
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('2'));
    let screen = settle(&mut app, 160, 45);
    let list = column(&screen, 1);
    let at = |name: &str| {
        let line = list
            .lines()
            .find(|l| l.contains(&format!("{name} ")))
            .unwrap_or_else(|| panic!("no {name}:\n{screen}"));
        line.chars().count() - line[line.find("package").expect(&screen)..].chars().count()
    };
    assert_eq!(at("base"), at("linux-desktop"), "{screen}");
}

#[test]
fn an_opened_todo_keeps_its_list_beside_it_at_80_columns() {
    let (mut app, _) = app();
    settle(&mut app, 80, 24);
    press(&mut app, KeyCode::Char('5'));
    settle(&mut app, 80, 24);
    select(&mut app, "karabiner/permissions");
    press(&mut app, KeyCode::Enter);
    let screen = settle(&mut app, 80, 24);
    assert_eq!(
        app.stack.last(),
        Some(&Node::Todo("karabiner/permissions".into()))
    );
    // Two columns: the Todo list, then the opened action.
    assert!(column(&screen, 0).contains("left"), "{screen}");
    assert!(
        column(&screen, 1).contains("karabiner/permissions"),
        "{screen}"
    );
}

#[test]
fn closed_todos_stay_folded_until_opened() {
    let (mut app, _) = app();
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('5'));
    let screen = settle(&mut app, 160, 45);
    assert!(
        screen.contains("1 done, skipped or closed automatically"),
        "{screen}"
    );
    assert!(!screen.contains("Pick the terminal font"), "{screen}");
    select(&mut app, "todo:closed");
    press(&mut app, KeyCode::Enter);
    let screen = settle(&mut app, 160, 45);
    assert!(screen.contains("Pick the terminal font"), "{screen}");
    press(&mut app, KeyCode::Enter);
    let screen = settle(&mut app, 160, 45);
    assert!(!screen.contains("Pick the terminal font"), "{screen}");
}

#[test]
fn o_opens_a_todo_link_and_asks_which_when_there_are_several() {
    let (mut app, b) = app();
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('5'));
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('o'));
    let screen = settle(&mut app, 160, 45);
    assert!(matches!(app.mode, Mode::Menu { .. }), "{screen}");
    assert!(screen.contains("Open a link"), "{screen}");
    press(&mut app, KeyCode::Char('j'));
    press(&mut app, KeyCode::Enter);
    let opened = b.programs();
    assert_eq!(opened.len(), 1, "{opened:?}");
    assert_eq!(
        opened[0].0.last().map(String::as_str),
        Some("https://karabiner-elements.pqrs.org/docs/getting-started/")
    );
}

#[test]
fn c_runs_the_todo_self_checks() {
    let (mut app, b) = app();
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('5'));
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('c'));
    settle(&mut app, 160, 45);
    assert_eq!(b.count(&["todo", "check"]), 1);
}

fn previewing(cmd: &str) -> (App, String) {
    let opts = TuiOptions {
        previewer: dots_tui::Previewers {
            markdown: Some(cmd.to_string()),
            ..Default::default()
        },
        ..TuiOptions::default()
    };
    let mut app = app_with(Arc::new(backend()), opts);
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('5'));
    let screen = settle(&mut app, 160, 45);
    (app, screen)
}

#[test]
fn an_external_previewer_renders_the_todo_body() {
    // Upper-cases the body and colors it, so the screen shows it ran.
    let (_, screen) = previewing("sh -c 'printf \"\\033[1;32m\"; tr a-z A-Z'");
    assert!(
        screen.contains("OPEN **SYSTEM SETTINGS** AND ALLOW:"),
        "{screen}"
    );
}

#[test]
fn a_missing_previewer_falls_back_and_says_so() {
    let (_, screen) = previewing("no-such-previewer -w {width}");
    assert!(screen.contains("System Settings and allow:"), "{screen}");
    assert!(
        screen.contains("previewer not found: no-such-previewer"),
        "{screen}"
    );
}

#[test]
fn a_file_shows_how_it_differs_and_d_pages_it() {
    let (mut app, b) = app();
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('4'));
    settle(&mut app, 160, 45);
    select(&mut app, "~/.gitconfig");
    press(&mut app, KeyCode::Char('l'));
    let screen = settle(&mut app, 160, 45);
    assert!(screen.contains("What differs"), "{screen}");
    assert!(screen.contains("-   email = me@work.example"), "{screen}");
    assert!(screen.contains("+   email = me@example.com"), "{screen}");
    press(&mut app, KeyCode::Char('d'));
    let job = app.take_terminal_request().expect("the pager");
    let TerminalJob::Program { argv, stdin } = job else {
        panic!("{job:?}")
    };
    assert_eq!(argv, vec!["less", "-R"]);
    assert!(stdin.unwrap().contains("-   email = me@work.example"));
    assert!(b.terminal_calls().is_empty());
}

#[test]
fn e_edits_the_package_source_in_the_editor() {
    let opts = TuiOptions {
        editor: Some("nvim -p".into()),
        home: Some(PathBuf::from("/home/me")),
        ..TuiOptions::default()
    };
    let mut app = app_with(Arc::new(backend()), opts);
    open_fd(&mut app);
    press(&mut app, KeyCode::Char('e'));
    assert_eq!(
        app.take_terminal_request(),
        Some(TerminalJob::Program {
            argv: vec![
                "nvim".into(),
                "-p".into(),
                PathBuf::from("/home/me")
                    .join("dotfiles")
                    .join("packages")
                    .join("fd")
                    .join("package.toml")
                    .to_string_lossy()
                    .into_owned()
            ],
            stdin: None
        })
    );
}

#[test]
fn e_without_an_editor_says_how_to_set_one() {
    let (mut app, _) = app();
    open_fd(&mut app);
    press(&mut app, KeyCode::Char('e'));
    let screen = settle(&mut app, 160, 45);
    assert_eq!(app.take_terminal_request(), None);
    assert!(screen.contains("Set $EDITOR"), "{screen}");
}

#[test]
fn p_pages_the_preview() {
    let (mut app, _) = app();
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('5'));
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('p'));
    let Some(TerminalJob::Program { stdin, .. }) = app.take_terminal_request() else {
        panic!("no pager")
    };
    assert!(stdin.unwrap().contains("Grant Karabiner Input Monitoring"));
}

#[test]
fn apply_from_the_tui_does_not_ask_twice() {
    let (mut app, _) = app();
    open_fd(&mut app);
    press(&mut app, KeyCode::Char('a'));
    let screen = settle(&mut app, 160, 45);
    assert!(matches!(app.mode, Mode::Plan { .. }), "{screen}");
    press(&mut app, KeyCode::Char('y'));
    // Confirmed here: the child gets `--yes` (sudo and interactive steps still prompt there).
    let job = TerminalJob::Dots(["apply", "fd", "--yes"].map(String::from).to_vec());
    assert_eq!(app.take_terminal_request(), Some(job.clone()));
    app.after_terminal(&job, 0);
    let screen = settle(&mut app, 160, 45);
    assert!(
        screen.contains("ran: dots apply fd --yes  exit 0"),
        "{screen}"
    );
}

#[test]
fn a_without_a_package_plans_everything_first() {
    let (mut app, _) = app();
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('5'));
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('a'));
    let screen = settle(&mut app, 160, 45);
    assert!(matches!(app.mode, Mode::Plan { .. }), "{screen}");
    assert!(screen.contains("Before dots apply"), "{screen}");
    press(&mut app, KeyCode::Esc);
    assert!(matches!(app.mode, Mode::Normal));
    assert_eq!(app.take_terminal_request(), None);
}

// ------------------------------------------------------------------ wave 3: spec scenarios

/// A report as the CLI's `--json` envelope describes it (`ok`, `data`, `errors`, `warnings`).
fn report_from(cmd: &str, env: &Value) -> Report {
    let diags = |k: &str| -> Vec<dots_core::Diagnostic> {
        serde_json::from_value(env[k].clone()).unwrap_or_default()
    };
    let mut r = if env["ok"] == true {
        Report::ok(cmd, env["data"].clone())
    } else {
        let mut r = Report::failure(cmd, dots_core::ExitCode::Error, Vec::new());
        r.data = env["data"].clone();
        r
    };
    r.errors = diags("errors");
    r.warnings = diags("warnings");
    r
}

/// `b` plus the envelopes captured from a sandbox repo in `tests/fixtures/<name>`.
fn with_envelopes(mut b: FakeBackend, name: &str) -> FakeBackend {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    let doc: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    for (k, env) in doc.as_object().unwrap() {
        let argv: Vec<&str> = k.split(' ').collect();
        b = b.with(&argv, report_from(argv[0], env));
    }
    b
}

/// The text of column `n` (0 is the first drawn column), one line per screen line.
fn column(screen: &str, n: usize) -> String {
    screen
        .lines()
        .map(|l| l.split('│').nth(n).unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
}

fn words(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn stale_override() {
    // Captured from a sandbox: a repo override of a file entry that was renamed (stale), a
    // machine override that changes nothing (redundant), and one that changes two values.
    let b = Arc::new(with_envelopes(backend(), "overrides.json"));
    let mut app = app_with(b.clone(), TuiOptions::default());
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('9'));
    let screen = settle(&mut app, 160, 45);
    let list = column(&screen, 1);
    assert!(list.contains("3 overrides · 1 stale"), "{screen}");
    assert!(list.contains("In the repo (overrides)"), "{screen}");
    assert!(
        list.contains("On this machine (~/.config/dots/overrides)"),
        "{screen}"
    );
    assert!(list.contains("≈ stale  pkg:ghostty  files"), "{screen}");
    assert!(
        list.contains("≡ redundant  pkg:delta    version"),
        "{screen}"
    );
    assert!(
        list.contains("✓ ok         pkg:ghostty  settings, version"),
        "{screen}"
    );
    assert!(
        screen.lines().any(|l| l.contains("9  Overrides  2")),
        "stale and redundant count as attention:\n{screen}"
    );

    // The stale one: the lint message is its reason, with the file and line.
    assert_eq!(app.selected_key().as_deref(), Some("repo pkg:ghostty"));
    press(&mut app, KeyCode::Enter);
    let screen = settle(&mut app, 160, 45);
    snapshot("override-stale-160", &screen);
    let text = words(&column(&screen, 1));
    assert!(
        text.contains(
            "≈ stale Override `pkg:ghostty/file:~/.config/ghostty/old` refers to something that no longer exists"
        ),
        "{screen}"
    );
    assert!(
        text.contains("stale-override · overrides/packages/ghostty/override.toml:2"),
        "{screen}"
    );
    assert!(
        text.contains("Did you mean `pkg:ghostty/file:~/.config/ghostty/config`?"),
        "{screen}"
    );
    // Its own changes only: the machine override's values are not listed here.
    assert!(!text.contains("1.1"), "{screen}");

    // A live one: each value before and after, and the line that sets it.
    press(&mut app, KeyCode::Char('h'));
    select(&mut app, "machine pkg:ghostty");
    press(&mut app, KeyCode::Enter);
    let screen = settle(&mut app, 160, 45);
    assert!(
        screen.contains("settings.font_size.default  13   →  14"),
        "{screen}"
    );
    assert!(
        screen.contains("version                     1.1  →  1.2"),
        "{screen}"
    );
    // (The preview wraps long paths anywhere: compare without the spaces.)
    let preview: String = column(&screen, 2).split_whitespace().collect();
    assert!(
        preview.contains("setin~/.config/dots/overrides/packages/ghostty/override.toml:4"),
        "{screen}"
    );

    // Actions: edit (a child `dots` with the terminal) and diff (a query, opened as a column).
    press(&mut app, KeyCode::Char('e'));
    assert_eq!(
        app.take_terminal_request(),
        Some(TerminalJob::Dots(
            ["override", "edit", "pkg:ghostty", "--machine"]
                .map(String::from)
                .to_vec()
        ))
    );
    press(&mut app, KeyCode::Char('d'));
    settle(&mut app, 160, 45);
    assert_eq!(
        app.stack.last(),
        Some(&Node::Command(
            ["override", "diff", "pkg:ghostty"]
                .map(String::from)
                .to_vec()
        ))
    );

    // The redundant one says why, with its file and line.
    press(&mut app, KeyCode::Char('9'));
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('g'));
    select(&mut app, "machine pkg:delta");
    press(&mut app, KeyCode::Enter);
    let screen = settle(&mut app, 160, 45);
    assert!(
        words(&screen).contains(
            "redundant-override · ~/.config/dots/overrides/packages/delta/override.toml:2"
        ),
        "{screen}"
    );
}

#[test]
fn sources_not_implemented() {
    let (mut app, _) = app();
    let home = settle(&mut app, 160, 45);
    assert!(!home.contains("Bundle updates"), "{home}");
    press(&mut app, KeyCode::Char('7'));
    let screen = settle(&mut app, 160, 45);
    snapshot(
        "sources-not-implemented-120",
        &render_to_string(&mut app, 120, 20),
    );
    assert!(screen.contains("Sharing is not available yet."), "{screen}");
    assert!(
        !screen.contains("not-implemented"),
        "no error code:\n{screen}"
    );
    assert!(
        !column(&screen, 1).contains('✗'),
        "no error mark:\n{screen}"
    );

    // Once `dots sources` exists, Home lists the bundles behind their source.
    let b = backend().with_data(
        &["sources"],
        serde_json::json!({ "sources": [
            { "name": "team", "url": "https://example.com/team.git", "behind": 3 },
            { "name": "mine", "url": "https://example.com/mine.git", "behind": 0 }
        ]}),
    );
    let mut app = app_with(Arc::new(b), TuiOptions::default());
    let home = settle(&mut app, 160, 45);
    assert!(home.contains("Bundle updates  1"), "{home}");
    assert!(home.contains("team  3 commits behind"), "{home}");
    assert!(!home.contains("mine  "), "{home}");
}

#[test]
fn healthy_machine() {
    let status = serde_json::json!({
        "view": "all",
        "attention": 0,
        "header": { "root": "~/dotfiles", "branch": "main", "commit": "1a2b3c4",
                    "machine": "laptop", "os": "macos", "arch": "aarch64", "tags": [] },
        "checked_at": { "installed": "2026-06-01T11:58:00Z", "latest": null },
        "counts": { "packages": { "ok": 3 }, "files": { "ok": 2 } },
        "items": [
            { "area": "packages", "name": "fd", "package": "fd", "provider": "brew",
              "state": "ok", "detail": "", "hints": [] },
            { "area": "packages", "name": "bat", "package": "bat", "provider": "brew",
              "state": "ok", "detail": "", "hints": [] },
            { "area": "packages", "name": "git", "package": "git", "provider": "brew",
              "state": "ok", "detail": "", "hints": [] },
            { "area": "files", "name": "~/.zshrc", "package": "zsh", "provider": "link",
              "state": "ok", "detail": "", "hints": [] },
            { "area": "files", "name": "~/.gitconfig", "package": "git", "provider": "link",
              "state": "ok", "detail": "", "hints": [] }
        ],
        "bundles": []
    });
    let b = backend()
        .with_data(&["status", "--all"], status)
        .with_data(
            &["doctor"],
            serde_json::json!({ "checks": [], "summary": { "ok": 5 } }),
        )
        .with_data(&["log"], serde_json::json!({ "entries": [], "runs": [] }))
        .with_data(&["lint"], serde_json::json!({ "errors": 0, "warnings": 0 }))
        .with_data(
            &["todo"],
            serde_json::json!({ "actions": [], "pending": 0 }),
        );
    let mut app = app_with(Arc::new(b), TuiOptions::default());
    let screen = settle(&mut app, 120, 20);
    snapshot("home-healthy-120", &screen);
    let home = column(&screen, 1);
    let lines: Vec<&str> = home
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    assert_eq!(
        lines,
        vec!["Home", "✓ All good", "✓ 3 packages · 2 files ok"],
        "{screen}"
    );
}

#[test]
fn failure_in_the_last_apply() {
    let mut world = fixture();
    world["log"]["entries"][0]["pkg"] = "herdr".into();
    world["log"]["entries"][0]["op"] = "install".into();
    world["log"]["entries"][0]["to"] = "0.3.0".into();
    let b = backend().with_data(&["log"], world["log"].clone());
    let mut app = app_with(Arc::new(b), TuiOptions::default());
    let screen = settle(&mut app, 160, 45);
    let home = column(&screen, 1);
    let problems = home.find("Problems").expect("a Problems section");
    let herdr = home
        .find("herdr  install 0.3.0 failed in the last run")
        .unwrap_or_else(|| panic!("{screen}"));
    assert!(problems < herdr, "{screen}");
    assert!(home.find("Needs attention").unwrap() > herdr, "{screen}");
    // Highlighted, the run's details are next to it; opened, they open in History.
    select(&mut app, "run-r-2-0");
    let screen = settle(&mut app, 160, 45);
    assert!(column(&screen, 2).contains("dots apply"), "{screen}");
    press(&mut app, KeyCode::Enter);
    let screen = settle(&mut app, 160, 45);
    assert_eq!(
        app.stack,
        vec![
            Node::Views,
            Node::View(ViewId::History),
            Node::Run("r-2".into())
        ]
    );
    assert!(screen.contains("History › r-2"), "{screen}");
    let run = column(&screen, 1);
    assert!(run.contains("dots apply"), "{screen}");
    assert!(run.contains("✗ failed  herdr  install  0.3.0"), "{screen}");
    // Back: the History list, on that run.
    press(&mut app, KeyCode::Char('h'));
    settle(&mut app, 160, 45);
    assert_eq!(app.stack.last(), Some(&Node::View(ViewId::History)));
    assert_eq!(app.selected_key().as_deref(), Some("r-2"));
}

#[test]
fn file_changed_by_an_app() {
    let mut world = fixture();
    let items = world["status --all"]["items"].as_array_mut().unwrap();
    items.push(serde_json::json!({
        "area": "files", "name": "~/.claude/settings.json", "package": "claude",
        "provider": "copy", "state": "modified", "detail": "changed since dots wrote it",
        "hints": ["dots adopt ~/.claude/settings.json"]
    }));
    items.push(serde_json::json!({
        "area": "files", "name": "~/.bashrc", "package": "bash", "provider": "link",
        "state": "ok", "detail": "", "hints": []
    }));
    let b = Arc::new(backend().with_data(&["status", "--all"], world["status --all"].clone()));
    let mut app = app_with(b.clone(), TuiOptions::default());
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('4'));
    let screen = settle(&mut app, 160, 45);
    // Listed first (before the ok ~/.bashrc, which sorts earlier by name).
    assert_eq!(
        app.selected_key().as_deref(),
        Some("~/.claude/settings.json")
    );
    let list = column(&screen, 1);
    let rows: Vec<&str> = list.lines().filter(|l| l.contains("~/.")).collect();
    assert!(
        rows[0].contains("✎ modified  ~/.claude/settings.json"),
        "{screen}"
    );
    // `A` asks first, with "no" as the default: Enter cancels.
    press(&mut app, KeyCode::Char('A'));
    let confirm = render_to_string(&mut app, 160, 45);
    assert!(
        matches!(app.mode, Mode::Confirm { yes: false, .. }),
        "{confirm}"
    );
    assert!(
        confirm.contains("This runs `dots adopt ~/.claude/settings.json`"),
        "{confirm}"
    );
    press(&mut app, KeyCode::Enter);
    settle(&mut app, 160, 45);
    assert_eq!(b.count(&["adopt", "~/.claude/settings.json"]), 0);
    // `y` confirms: the command runs, and the status bar says so.
    press(&mut app, KeyCode::Char('A'));
    press(&mut app, KeyCode::Char('y'));
    let screen = settle(&mut app, 160, 45);
    assert_eq!(b.count(&["adopt", "~/.claude/settings.json"]), 1);
    assert!(
        screen.contains("dots adopt ~/.claude/settings.json"),
        "{screen}"
    );
}

#[test]
fn opening_with_a_warm_cache() {
    // The inventory was checked 10 minutes ago (`checked_at`) and answers at once; doctor is
    // still running.
    let b = Arc::new(backend().delay_for(&["doctor"], Duration::from_secs(3)));
    let mut app = app_with(b, TuiOptions::default());
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut screen = render_to_string(&mut app, 120, 30);
    while !screen.contains("need attention") {
        assert!(Instant::now() < deadline, "{screen}");
        app.pump_wait(Duration::from_millis(50));
        screen = render_to_string(&mut app, 120, 30);
    }
    assert!(app.busy(), "doctor is still running");
    assert!(screen.contains("neovim"), "{screen}");
    assert!(screen.contains("checked 10m ago"), "{screen}");
}

#[test]
fn unknown_package_in_a_bundle() {
    // Captured from a sandbox whose `bundles/all.toml` lists `nope` on line 3.
    let b = with_envelopes(FakeBackend::new(), "broken.json")
        .with(&["sources"], Report::not_implemented("sources"));
    let mut app = app_with(Arc::new(b), TuiOptions::default());
    let screen = settle(&mut app, 120, 20);
    snapshot("broken-home-120", &screen);
    assert_eq!(app.stack.last(), Some(&Node::View(ViewId::Home)));
    let home = column(&screen, 1);
    assert!(home.contains("1 thing needs attention"), "{screen}");
    assert!(
        home.contains("✗ failed  Unknown package `nope`  bundles/all.toml:3"),
        "{screen}"
    );
    // Panels that need the model show the error instead of their content.
    for (key, title) in [('3', "Packages"), ('4', "Files"), ('5', "Todo")] {
        press(&mut app, KeyCode::Char(key));
        let screen = settle(&mut app, 120, 20);
        let col = column(&screen, 1);
        assert!(col.contains(title), "{screen}");
        assert!(col.contains("✗ Unknown package `nope`"), "{screen}");
        assert!(
            col.contains("unknown-package · bundles/all.toml:3"),
            "{screen}"
        );
    }
}

#[test]
fn home_groups_shorten_state_words_the_same_way_at_80_columns() {
    let mut world = fixture();
    let items = world["status --all"]["items"].as_array_mut().unwrap();
    for n in 0..3 {
        items.push(serde_json::json!({
            "area": "packages", "name": format!("a-rather-long-package-{n}"),
            "package": format!("a-rather-long-package-{n}"), "provider": "brew",
            "state": "outdated", "have": "1.0.0", "latest": "2.0.0",
            "detail": "1.0.0 → 2.0.0", "hints": []
        }));
    }
    let b = backend().with_data(&["status", "--all"], world["status --all"].clone());
    let mut app = app_with(Arc::new(b), TuiOptions::default());
    let screen = settle(&mut app, 80, 30);
    snapshot("home-80-long-names", &screen);
    let home = column(&screen, 0);
    // Every state cell in the pane is its symbol alone, or every one keeps its word.
    let rows: Vec<String> = home
        .lines()
        .map(|l| l.trim_start_matches(['›', ' ']).to_string())
        .filter(|l| l.starts_with(['✗', '≠', '↑', '○', '✎']))
        .collect();
    assert!(rows.len() >= 6, "{screen}");
    let with_word = rows
        .iter()
        .filter(|r| {
            let rest: String = r.chars().skip(2).collect();
            ["failed", "missing", "drift", "outdated"]
                .iter()
                .any(|w| rest.starts_with(w))
        })
        .count();
    assert!(
        with_word == 0 || with_word == rows.len(),
        "mixed state cells:\n{screen}"
    );
}

#[test]
fn history_rows_keep_the_relative_time_when_narrow() {
    let (mut app, _) = app();
    settle(&mut app, 80, 30);
    press(&mut app, KeyCode::Char('6'));
    let screen = settle(&mut app, 80, 30);
    let list = column(&screen, 0);
    let row = list
        .lines()
        .find(|l| l.contains("2h ago"))
        .unwrap_or_else(|| panic!("{screen}"));
    assert!(!row.contains("Jun"), "the date goes first: {row}");
    assert!(row.contains("apply"), "the command stays: {row}");
    assert!(!row.contains("2h a…"), "{row}");
    // Wide: date and relative time.
    let screen = settle(&mut app, 160, 45);
    assert!(screen.contains("Jun  1 10:00 · 2h ago"), "{screen}");
}

#[test]
fn runs_without_a_recorded_command_are_labelled() {
    let log = serde_json::json!({
        "entries": [
            { "kind": "journal", "run": "r-3", "ts": "2026-06-01T11:00:00Z", "op": "adopt",
              "pkg": "jq", "to": "1.7", "exit": 0 },
            { "kind": "journal", "run": "r-3", "ts": "2026-06-01T11:00:00Z", "op": "link",
              "pkg": "jq", "to": "~/.jq", "exit": 0 },
            { "kind": "journal", "run": "r-2", "ts": "2026-06-01T10:00:00Z", "op": "link",
              "pkg": "fd", "to": "~/.fdignore", "exit": 0 },
            { "kind": "journal", "run": "r-2", "ts": "2026-06-01T10:00:00Z",
              "op": "hook-post_install", "pkg": "fd", "exit": 0 },
            { "kind": "journal", "run": "r-1", "ts": "2026-05-30T08:00:00Z", "op": "adopt",
              "pkg": "bat", "to": "0.24.0", "exit": 0 }
        ],
        "runs": [
            { "run": "r-3", "ts": "2026-06-01T11:00:00Z", "command": null,
              "changes": 2, "failures": 0 },
            { "run": "r-2", "ts": "2026-06-01T10:00:00Z", "command": null,
              "changes": 2, "failures": 0 },
            { "run": "r-1", "ts": "2026-05-30T08:00:00Z", "command": null,
              "changes": 1, "failures": 0 }
        ]
    });
    let b = backend().with_data(&["log"], log);
    let mut app = app_with(Arc::new(b), TuiOptions::default());
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('6'));
    let screen = settle(&mut app, 160, 45);
    let list = column(&screen, 1);
    let row = |ago: &str| {
        list.lines()
            .find(|l| l.contains(ago))
            .unwrap_or_else(|| panic!("{screen}"))
            .to_string()
    };
    assert!(
        row("1h ago").contains("  run  "),
        "mixed: {}",
        row("1h ago")
    );
    assert!(row("2h ago").contains("apply (older run)"), "{screen}");
    assert!(row("2d ago").contains("adopt (older run)"), "{screen}");
    assert!(!list.contains("link 1"), "not the first op:\n{screen}");
    // The run's own heading says the same.
    assert!(column(&screen, 2).contains(" run  "), "{screen}");
}

#[test]
fn a_column_gets_all_its_queries_while_the_workers_are_busy() {
    // After an action everything is fetched again. Every worker is busy with a slow query when
    // the file's details ask for theirs (its package's status and definition, in the same
    // column): neither may replace the other, or the old difference would stay on screen.
    let mut b = backend();
    for q in [
        &["doctor"][..],
        &["log"],
        &["lint"],
        &["sources"],
        &["todo"],
    ] {
        b = b.delay_for(q, Duration::from_millis(400));
    }
    let b = Arc::new(b);
    let mut app = app_with(b.clone(), TuiOptions::default());
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('4'));
    let screen = settle(&mut app, 160, 45);
    assert_eq!(app.selected_key().as_deref(), Some("~/.gitconfig"));
    assert!(screen.contains("What differs"), "{screen}");
    // Adopted: the package's status has no difference any more.
    let mut git = fixture()["status git"].clone();
    for f in git["files"].as_array_mut().unwrap() {
        f["state"] = "ok".into();
        f["diff"] = Value::Null;
    }
    b.set(&["status", "git"], Report::ok("status", git));
    press(&mut app, KeyCode::Char('A'));
    press(&mut app, KeyCode::Char('y'));
    let screen = settle(&mut app, 160, 45);
    assert_eq!(b.count(&["status", "git"]), 2, "{screen}");
    assert!(!screen.contains("What differs"), "{screen}");
}

#[test]
fn a_files_only_package_has_no_provider_or_versions() {
    let mut status = fixture()["status git"].clone();
    status["detail"] = "files only".into();
    status["provider"] = Value::Null;
    status["versions"] = serde_json::json!({ "wanted": "latest" });
    let b = backend();
    b.set(&["status", "git"], Report::ok("status", status));
    let mut app = app_with(Arc::new(b), TuiOptions::default());
    settle(&mut app, 160, 45);
    app.stack = vec![
        Node::Views,
        Node::View(ViewId::Packages),
        Node::Package("git".into()),
    ];
    let screen = settle(&mut app, 160, 45);
    assert!(screen.contains("~/.gitconfig"), "{screen}");
    assert!(!screen.contains("Versions"), "{screen}");
    assert!(!screen.contains("Provider"), "{screen}");
}

#[test]
fn needed_by_lists_packages_and_bundles_apart_and_opens_them() {
    let (mut app, _) = app();
    settle(&mut app, 160, 45);
    app.stack = vec![
        Node::Views,
        Node::View(ViewId::Packages),
        Node::Package("ripgrep".into()),
    ];
    let screen = settle(&mut app, 160, 45);
    let details = column(&screen, 1);
    let pkgs = details.find("Needed by packages").expect(&screen);
    let bundles = details.find("Needed by bundles").expect(&screen);
    assert!(details[pkgs..bundles].contains("fd"), "{screen}");
    assert!(details[bundles..].contains("base"), "{screen}");
    select(&mut app, "needed-pkg-0-fd");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.stack.last(), Some(&Node::Package("fd".into())));
    press(&mut app, KeyCode::Char('h'));
    settle(&mut app, 160, 45);
    select(&mut app, "needed-bundle-0-base");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.stack.last(), Some(&Node::Bundle("base".into())));
}

#[test]
fn a_setting_says_where_it_was_set() {
    let b = backend();
    let setting = |key: &str, value: &str, scope: Value| serde_json::json!({ "package": "fd", "key": key, "value": value, "scope": scope });
    b.set(
        &["config", "list"],
        Report::ok(
            "config",
            serde_json::json!({ "settings": [
                setting("github_user", "octocat", "machine".into()),
                setting("theme", "dark", "bundle".into()),
                setting("hidden", "true", Value::Null),
            ] }),
        ),
    );
    let mut app = app_with(Arc::new(b), TuiOptions::default());
    settle(&mut app, 160, 45);
    app.stack = vec![
        Node::Views,
        Node::View(ViewId::Packages),
        Node::Package("fd".into()),
    ];
    let screen = settle(&mut app, 160, 45);
    let line = |k: &str| {
        screen
            .lines()
            .find(|l| l.contains(k))
            .unwrap_or_else(|| panic!("no {k}:\n{screen}"))
            .to_string()
    };
    assert!(screen.contains("Configuration"), "{screen}");
    assert!(line("github_user").contains("octocat"), "{screen}");
    assert!(
        line("github_user").contains("set in machine.toml"),
        "{screen}"
    );
    assert!(line("theme").contains("set by a bundle"), "{screen}");
    assert!(line("hidden").contains("default"), "{screen}");
}

#[test]
fn files_show_their_mode() {
    let mut all = fixture()["status --all"].clone();
    for i in all["items"].as_array_mut().unwrap() {
        if i["area"] == "files" {
            i["provider"] = "link".into();
            i["detail"] = "".into();
            if i["name"] == "~/.gitconfig" {
                // As long as real ones get, with a long package name.
                i["name"] = "~/Library/Application Support/bottom/bottom-full.toml".into();
                i["package"] = "a-rather-long-pkg-name".into();
            }
        }
    }
    let b = backend();
    b.set(&["status", "--all"], Report::ok("status", all));
    let mut app = app_with(Arc::new(b), TuiOptions::default());
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('4'));
    for w in [160, 120, 80] {
        let screen = settle(&mut app, w, 45);
        let list = column(&screen, if w >= 100 { 1 } else { 0 });
        for path in ["~/.zshrc", "~/Library"] {
            let row = list.lines().find(|l| l.contains(path)).expect(&screen);
            assert!(row.trim_end().ends_with("link"), "{w}: {screen}");
        }
    }
}

#[test]
fn the_machine_lists_bundles_active_and_skipped_here() {
    let (mut app, _) = app();
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('8'));
    let screen = settle(&mut app, 160, 45);
    let list = column(&screen, 1);
    let here = list.find("Bundles here").expect(&screen);
    let skipped = list.find("Skipped here").expect(&screen);
    assert!(here < skipped, "{screen}");
    assert!(list[here..skipped].contains("base"), "{screen}");
    assert!(
        list[here..skipped].contains("Everyday command-line tools"),
        "{screen}"
    );
    assert!(!list[here..skipped].contains("linux-desktop"), "{screen}");
    assert!(list[skipped..].contains("only on linux"), "{screen}");
    select(&mut app, "bundle-base");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.stack.last(), Some(&Node::Bundle("base".into())));
}

// ------------------------------------------------------------------ the launch snapshot

/// A fresh cache directory per test, removed when dropped.
struct TempCache(PathBuf);

impl TempCache {
    fn new(name: &str) -> TempCache {
        let dir = std::env::temp_dir().join(format!(
            "dots-tui-snapshot-{name}-{}-{:?}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        TempCache(dir)
    }

    fn key(&self, repo: &str) -> SnapshotKey {
        SnapshotKey {
            dir: self.0.join("tui"),
            repo: repo.into(),
            machine: "laptop ~/.config/dots/machine.toml".into(),
            home: "/home/me".into(),
            version: "1.0.0".into(),
        }
    }

    /// Every snapshot file written.
    fn files(&self) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for d in std::fs::read_dir(self.0.join("tui"))
            .into_iter()
            .flatten()
            .flatten()
        {
            for f in std::fs::read_dir(d.path()).into_iter().flatten().flatten() {
                out.push(f.path());
            }
        }
        out
    }
}

impl Drop for TempCache {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn with_snapshot(key: SnapshotKey) -> TuiOptions {
    TuiOptions {
        snapshot: Some(key),
        ..TuiOptions::default()
    }
}

/// A first launch that loads everything (and so writes the snapshot).
fn first_launch(key: SnapshotKey) {
    let mut app = app_with(Arc::new(backend()), with_snapshot(key));
    settle(&mut app, 160, 45);
}

#[test]
fn a_second_launch_draws_home_from_the_snapshot_before_any_query_returns() {
    let cache = TempCache::new("warm");
    first_launch(cache.key("/home/me/dotfiles"));
    assert!(!cache.files().is_empty());
    // Every query takes seconds now, and the status changed in the meantime.
    let mut status = fixture()["status --all"].clone();
    status["items"]
        .as_array_mut()
        .unwrap()
        .retain(|i| i["name"] != "neovim");
    let b = backend().with_delay(Duration::from_millis(600));
    b.set(&["status", "--all"], Report::ok("status", status));
    let b = Arc::new(b);
    let mut app = app_with(b.clone(), with_snapshot(cache.key("/home/me/dotfiles")));
    let screen = render_to_string(&mut app, 160, 45);
    // Drawn from the snapshot, muted, and asked again.
    assert!(screen.contains("need attention"), "{screen}");
    assert!(screen.contains("neovim"), "{screen}");
    assert!(screen.contains("· refreshing"), "{screen}");
    assert!(!screen.contains("Loading the"), "{screen}");
    assert!(app.busy());
    assert!(b.count(&["status", "--all"]) <= 1);
    // The fresh result replaces it.
    let screen = settle(&mut app, 160, 45);
    assert!(!screen.contains("refreshing"), "{screen}");
    assert!(!screen.contains("neovim"), "{screen}");
    assert_eq!(b.count(&["status", "--all"]), 1);
}

#[test]
fn the_snapshot_shows_its_age() {
    let cache = TempCache::new("age");
    first_launch(cache.key("/r"));
    // Ten minutes later; the fixtures' own `checked_at` is older still, so take it out.
    let later: Clock = Arc::new(|| SystemTime::UNIX_EPOCH + Duration::from_secs(1_780_315_800));
    let mut snap = dots_tui::snapshot::Snapshots::new(cache.key("/r")).load_all();
    assert!(!snap.is_empty());
    for s in &mut snap {
        if let Some(m) = s.report.data.as_object_mut() {
            m.remove("checked_at");
        }
    }
    let b = Arc::new(backend().with_delay(Duration::from_secs(2)));
    let mut app = App::with_clock(b, &with_snapshot(cache.key("/r")), later);
    for s in snap {
        let e = app.cache.entry(&s.argv);
        e.report = Some(Arc::new(s.report));
    }
    let screen = render_to_string(&mut app, 160, 45);
    assert!(screen.contains("checked 10m ago · refreshing"), "{screen}");
}

#[test]
fn a_snapshot_for_another_repo_or_home_is_not_shown() {
    let cache = TempCache::new("other");
    first_launch(cache.key("/home/me/dotfiles"));
    let mut other_home = cache.key("/home/me/dotfiles");
    other_home.home = "/tmp/sandbox".into();
    let mut other_version = cache.key("/home/me/dotfiles");
    other_version.version = "1.0.1".into();
    for key in [
        cache.key("/home/me/work-dotfiles"),
        other_home,
        other_version,
    ] {
        let b = Arc::new(backend().with_delay(Duration::from_secs(2)));
        let mut app = app_with(b, with_snapshot(key.clone()));
        let screen = render_to_string(&mut app, 120, 30);
        assert!(screen.contains("Loading"), "{key:?}\n{screen}");
        assert!(!screen.contains("need attention"), "{key:?}\n{screen}");
    }
}

#[test]
fn a_corrupted_snapshot_is_ignored() {
    let cache = TempCache::new("corrupt");
    first_launch(cache.key("/r"));
    let files = cache.files();
    assert!(!files.is_empty());
    for f in &files {
        std::fs::write(f, "{\"format\": 1, \"data\": [trunc").unwrap();
    }
    let b = Arc::new(backend().with_delay(Duration::from_secs(2)));
    let mut app = app_with(b, with_snapshot(cache.key("/r")));
    let screen = render_to_string(&mut app, 120, 30);
    assert!(screen.contains("Loading"), "{screen}");
    // And cleared away.
    assert!(cache.files().is_empty(), "{:?}", cache.files());
}

#[test]
fn failures_and_command_line_queries_are_not_kept() {
    let cache = TempCache::new("keep");
    let mut app = app_with(Arc::new(backend()), with_snapshot(cache.key("/r")));
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char(':'));
    typ(&mut app, "status fd");
    press(&mut app, KeyCode::Enter);
    settle(&mut app, 160, 45);
    let kept: Vec<Vec<String>> = dots_tui::snapshot::Snapshots::new(cache.key("/r"))
        .load_all()
        .into_iter()
        .map(|s| s.argv)
        .collect();
    let has = |a: &[&str]| kept.iter().any(|k| k == a);
    assert!(has(&["status", "--all"]), "{kept:?}");
    assert!(has(&["todo"]), "{kept:?}");
    // `sources` is not implemented: nothing to show next time.
    assert!(!has(&["sources"]), "{kept:?}");
}

#[test]
fn startup_asks_each_query_once_and_home_first() {
    // Home, Packages, Bundles, Files and Machine all show `status --all`: one fetch.
    let b = Arc::new(backend());
    let mut app = app_with(b.clone(), TuiOptions::default());
    settle(&mut app, 160, 45);
    let calls = b.calls();
    for q in &calls {
        assert_eq!(
            calls.iter().filter(|c| *c == q).count(),
            1,
            "asked twice: {q:?} in {calls:?}"
        );
    }
    // Home's own queries are asked before the other panels' prefetches.
    let pos = |a: &[&str]| {
        calls
            .iter()
            .position(|c| c == a)
            .unwrap_or_else(|| panic!("{a:?}"))
    };
    for home in [&["status", "--all"][..], &["doctor"], &["log"]] {
        for other in [&["todo"][..], &["facts"], &["override", "list"]] {
            assert!(pos(home) < pos(other), "{calls:?}");
        }
    }
}

#[test]
fn details_wait_for_the_cursor_to_rest() {
    let b = Arc::new(backend());
    let opts = TuiOptions {
        detail_delay: Duration::from_millis(300),
        ..TuiOptions::default()
    };
    let mut app = app_with(b.clone(), opts);
    settle(&mut app, 160, 45);
    press(&mut app, KeyCode::Char('3'));
    settle(&mut app, 160, 45);
    let first = app.selected_key().unwrap();
    let before = |k: &str| b.calls().iter().filter(|c| **c == ["why", k]).count();
    let asked: Vec<(String, usize)> = ["fd", "ripgrep", "neovim", "jq", "bat", "git"]
        .iter()
        .map(|k| (k.to_string(), before(k)))
        .collect();
    // Scroll through the list faster than the delay: no row's details are asked for on the
    // way, only the one the cursor stops on.
    let mut passed = Vec::new();
    for _ in 0..3 {
        press(&mut app, KeyCode::Char('j'));
        render_to_string(&mut app, 160, 45);
        passed.push(app.selected_key().unwrap());
    }
    let last = passed.pop().unwrap();
    for k in &passed {
        if *k != first && *k != last {
            let was = asked.iter().find(|(n, _)| n == k).map_or(0, |(_, c)| *c);
            assert_eq!(b.count(&["why", k]), was, "{k} asked while scrolling past");
        }
    }
    settle(&mut app, 160, 45);
    assert_eq!(b.count(&["why", &last]), 1, "{:?}", b.calls());
}

/// `dots sources --json` as the command writes it (task 2.1 of add-sharing).
fn sources_data() -> Value {
    serde_json::json!({
        "refreshed": false,
        "offline": false,
        "sources": [
            {
                "name": "team", "alias": "team", "url": "github:acme/dotfiles", "follow": "main",
                "rev": "1a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d", "head": "9f8e7d6c5b4a39281706f5e4d3c2b1a099887766",
                "behind": 14, "changed": 3, "state": "ok", "detail": null,
                "checked_at": "2026-06-01T11:00:00Z", "imports": ["bundle:cli"],
                "items": [
                    { "item": "team:bundle:cli", "kind": "bundle", "name": "cli", "change": "same" },
                    { "item": "team:pkg:fd", "kind": "package", "name": "fd", "change": "changed" },
                    { "item": "team:pkg:ripgrep", "kind": "package", "name": "ripgrep", "change": "changed" }
                ],
                "pull_blockers": [
                    { "code": "stale-override", "message": "the override of `pkg:fd/file:~/.config/fd/ignore` no longer applies" }
                ]
            },
            {
                "name": "mine", "alias": "mine", "url": "/home/me/shared", "follow": null,
                "rev": "0011223344556677889900aabbccddeeff001122", "head": "0011223344556677889900aabbccddeeff001122",
                "behind": 0, "changed": 0, "state": "ok", "detail": null,
                "checked_at": null, "imports": ["pkg:zsh"], "items": [], "pull_blockers": []
            },
            {
                "name": "gone", "alias": "gone", "url": "git+ssh://git@example.com/x.git", "follow": "main",
                "rev": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "head": null,
                "behind": null, "changed": null, "state": "unreachable", "detail": "no route",
                "checked_at": "2026-05-30T09:00:00Z", "imports": [], "items": [], "pull_blockers": []
            }
        ],
        "copies": [
            {
                "kind": "package", "name": "ghostty", "key": "ghostty", "url": "github:acme/dotfiles",
                "path": "packages/ghostty", "rev": "1a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d",
                "head": "9f8e7d6c5b4a39281706f5e4d3c2b1a099887766", "behind": 14, "moved": true,
                "removed_upstream": false, "state": "ok", "checked_at": "2026-06-01T11:00:00Z"
            }
        ]
    })
}

#[test]
fn sources_with_real_data() {
    let b = backend().with_data(&["sources"], sources_data());
    let mut app = app_with(Arc::new(b), TuiOptions::default());
    let home = settle(&mut app, 160, 45);
    assert!(
        home.contains("team  14 commits behind · 3 changed · pull would stop"),
        "{home}"
    );
    assert!(!home.contains("mine  "), "{home}");
    press(&mut app, KeyCode::Char('7'));
    let screen = settle(&mut app, 160, 45);
    snapshot("sources-120", &render_to_string(&mut app, 120, 24));
    assert!(
        screen.contains("14 behind · 3 changed · pull would stop"),
        "{screen}"
    );
    assert!(screen.contains("main @ 1a2b3c4"), "{screen}");
    assert!(screen.contains("checked 1h ago"), "{screen}");
    assert!(screen.contains("unreachable"), "{screen}");
    assert!(screen.contains("source moved"), "{screen}");
    // A source opens to its items and what would stop a pull.
    select(&mut app, "team");
    press(&mut app, KeyCode::Char('l'));
    let screen = settle(&mut app, 160, 45);
    snapshot("source-detail-120", &render_to_string(&mut app, 120, 24));
    assert!(screen.contains("A pull would stop"), "{screen}");
    assert!(screen.contains("no longer applies"), "{screen}");
    assert!(screen.contains("ripgrep"), "{screen}");
}

/// `dots sources --json` as the real command wrote it: `tests/fixtures/sources-real.json` is
/// generated by `dots-cli/tests/pull.rs::sources_json_matches_the_fixture_the_tui_is_tested_against`
/// (a followed source 14 commits behind with a stale override, a source that cannot be
/// reached any more but is cached, and a copy whose source moved).
fn real_sources() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sources-real.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn sources_panel_and_home_line_render_the_real_command_output() {
    let b = backend().with_data(&["sources"], real_sources());
    let mut app = app_with(Arc::new(b), TuiOptions::default());
    let home = settle(&mut app, 160, 45);
    assert!(
        home.contains("friend  14 commits behind · 1 changed · pull would stop"),
        "{home}"
    );
    assert!(home.contains("Bundle updates  1"), "{home}");
    assert!(
        !home.contains("gone  "),
        "a source with nothing new is not a line: {home}"
    );
    snapshot("home-real-sources-160", &home);

    press(&mut app, KeyCode::Char('7'));
    let screen = settle(&mut app, 160, 45);
    snapshot("sources-real-120", &render_to_string(&mut app, 120, 24));
    assert!(
        screen.contains("14 behind · 1 changed · pull would stop"),
        "{screen}"
    );
    assert!(screen.contains("gone"), "{screen}");
    assert!(screen.contains("zsh"), "{screen}");
    assert!(screen.contains("source moved"), "{screen}");

    select(&mut app, "friend");
    press(&mut app, KeyCode::Char('l'));
    let screen = settle(&mut app, 160, 45);
    snapshot(
        "source-real-detail-120",
        &render_to_string(&mut app, 120, 24),
    );
    assert!(screen.contains("A pull would stop"), "{screen}");
    assert!(screen.contains("no longer exists"), "{screen}");
    assert!(screen.contains("ghostty"), "{screen}");
}

// ------------------------------------------------------------------ category folders

/// An app on `categories.json`: packages and bundles in nested folders.
fn categories_app() -> App {
    app_with(
        Arc::new(backend_of("categories.json")),
        TuiOptions::default(),
    )
}

/// Open the view `key` (`3` Packages, `2` Bundles), then each folder row of `path` in turn.
fn open_folders(app: &mut App, w: u16, h: u16, view: char, path: &[&str]) -> String {
    settle(app, w, h);
    press(app, KeyCode::Char(view));
    let mut screen = settle(app, w, h);
    for n in 1..=path.len() {
        select(app, &format!("{}/", path[..n].join("/")));
        press(app, KeyCode::Char('l'));
        screen = settle(app, w, h);
    }
    screen
}

#[test]
fn packages_group_into_folders_at_each_width() {
    for (w, h) in [(120, 40), (80, 30)] {
        let mut app = categories_app();
        let top = open_folders(&mut app, w, h, '3', &[]);
        assert!(top.contains("Categories"), "{top}");
        assert!(top.contains("cli/"), "{top}");
        snapshot(&format!("categories-packages-{w}"), &top);

        let mut app = categories_app();
        let cli = open_folders(&mut app, w, h, '3', &["cli"]);
        assert_eq!(
            app.stack.last(),
            Some(&Node::Folder(ViewId::Packages, "cli".into()))
        );
        assert!(cli.contains("Packages › cli"), "{cli}");
        snapshot(&format!("categories-packages-cli-{w}"), &cli);

        let mut app = categories_app();
        let linux = open_folders(&mut app, w, h, '3', &["desktop", "linux"]);
        assert!(linux.contains("Packages › desktop › linux"), "{linux}");
        snapshot(&format!("categories-packages-desktop-linux-{w}"), &linux);
    }
}

#[test]
fn unselected_packages_fill_their_folders_dimmed_and_never_need_attention() {
    // `desktop/linux/` holds 3 packages here plus 2 no bundle reaches.
    let mut app = categories_app();
    let linux = open_folders(&mut app, 120, 40, '3', &["desktop", "linux"]);
    assert!(linux.contains("5 packages in desktop/linux"), "{linux}");
    assert!(linux.contains("Not used on this machine"), "{linux}");
    assert!(linux.contains("hyprland"), "{linux}");
    assert!(linux.contains("not in this machine's bundles"), "{linux}");
    assert!(linux.contains("1 package needs attention"), "{linux}");
    snapshot("categories-packages-desktop-linux-unselected-120", &linux);

    // A folder holding only unselected packages.
    let mut app = categories_app();
    let top = open_folders(&mut app, 120, 40, '3', &[]);
    let windows = top.lines().find(|l| l.contains("windows/")).expect(&top);
    assert!(windows.contains("2 packages"), "{windows}");
    assert!(!windows.contains("attention"), "{windows}");
    let mut app = categories_app();
    let win = open_folders(&mut app, 120, 40, '3', &["windows"]);
    assert!(win.contains("Not used on this machine"), "{win}");
    assert!(win.contains("scoop") && win.contains("winget"), "{win}");
    assert!(!column(&win, 1).contains("Needs attention"), "{win}");
    snapshot("categories-packages-windows-120", &win);

    // Never in the top-level "Needs attention", and the filter finds them with their folder.
    assert!(!top.contains("hyprland"), "{top}");
    let mut app = categories_app();
    open_folders(&mut app, 160, 45, '3', &[]);
    press(&mut app, KeyCode::Char('/'));
    typ(&mut app, "hypr");
    press(&mut app, KeyCode::Enter);
    let screen = settle(&mut app, 160, 45);
    let line = column(&screen, 1)
        .lines()
        .find(|l| l.contains("hyprland"))
        .expect(&screen)
        .to_string();
    assert!(line.contains("desktop/linux"), "{line}");
}

#[test]
fn unselected_packages_open_in_the_details() {
    let mut app = categories_app();
    open_folders(&mut app, 120, 40, '3', &["windows"]);
    select(&mut app, "scoop");
    press(&mut app, KeyCode::Char('l'));
    settle(&mut app, 120, 40);
    assert_eq!(app.stack.last(), Some(&Node::Package("scoop".into())));
}

#[test]
fn a_flat_inventory_lists_no_unselected_packages() {
    let mut app = app_with(Arc::new(backend_of("world.json")), TuiOptions::default());
    let screen = open_folders(&mut app, 120, 40, '3', &[]);
    assert!(!screen.contains("Not used on this machine"), "{screen}");
}

#[test]
fn a_nested_category_is_not_cut_in_needs_attention() {
    let mut app = categories_app();
    let top = open_folders(&mut app, 100, 40, '3', &[]);
    let line = top.lines().find(|l| l.contains("sway")).expect(&top);
    assert!(line.contains("desktop/linux"), "{line}");
    snapshot("categories-packages-100", &top);
}

#[test]
fn a_folder_row_counts_its_packages_and_those_needing_attention() {
    let mut app = categories_app();
    let screen = open_folders(&mut app, 160, 45, '3', &[]);
    let cli = screen.lines().find(|l| l.contains("cli/ ")).expect(&screen);
    assert!(cli.contains("4 packages"), "{cli}");
    assert!(cli.contains("2 need attention"), "{cli}");
    let desktop = screen.lines().find(|l| l.contains("desktop/ ")).unwrap();
    assert!(desktop.contains("1 needs attention"), "{desktop}");
    let shell = screen.lines().find(|l| l.contains("shell/ ")).unwrap();
    assert!(!shell.contains("attention"), "{shell}");
}

#[test]
fn attention_at_the_top_level_shows_the_category_and_the_folder_lists_it_too() {
    let mut app = categories_app();
    let top = open_folders(&mut app, 160, 45, '3', &[]);
    let line = top.lines().find(|l| l.contains("sway")).expect(&top);
    assert!(line.contains("desktop/linux"), "{line}");
    let mut app = categories_app();
    let inside = open_folders(&mut app, 160, 45, '3', &["desktop", "linux"]);
    assert!(inside.contains("sway"), "{inside}");
}

#[test]
fn bundles_group_into_folders_at_each_width() {
    for (w, h) in [(120, 40), (80, 30)] {
        let mut app = categories_app();
        let top = open_folders(&mut app, w, h, '2', &[]);
        assert!(top.contains("mac/"), "{top}");
        snapshot(&format!("categories-bundles-{w}"), &top);

        let mut app = categories_app();
        let mac = open_folders(&mut app, w, h, '2', &["mac"]);
        assert!(mac.contains("Bundles › mac"), "{mac}");
        snapshot(&format!("categories-bundles-mac-{w}"), &mac);
    }
}

#[test]
fn the_filter_finds_packages_inside_folders_and_opens_them() {
    let mut app = categories_app();
    open_folders(&mut app, 160, 45, '3', &[]);
    press(&mut app, KeyCode::Char('/'));
    typ(&mut app, "rip");
    press(&mut app, KeyCode::Enter);
    let screen = settle(&mut app, 160, 45);
    let list = column(&screen, 1);
    let line = list.lines().find(|l| l.contains("ripgrep")).expect(&screen);
    assert!(line.contains("cli"), "{line}");
    assert!(!screen.contains("neovim"), "{screen}");
    assert_eq!(app.selected_key().as_deref(), Some("ripgrep"));
    press(&mut app, KeyCode::Enter);
    settle(&mut app, 160, 45);
    assert_eq!(app.stack.last(), Some(&Node::Package("ripgrep".into())));
}

#[test]
fn the_filter_matches_folder_names_and_reaches_below_a_folder() {
    let mut app = categories_app();
    open_folders(&mut app, 160, 45, '3', &[]);
    press(&mut app, KeyCode::Char('/'));
    typ(&mut app, "linux");
    press(&mut app, KeyCode::Enter);
    let screen = settle(&mut app, 160, 45);
    assert!(screen.contains("desktop/linux/"), "{screen}");
    assert!(screen.contains("waybar"), "{screen}");
    assert!(!screen.contains("zsh"), "{screen}");

    // Inside `desktop/`, the filter reaches `desktop/linux/` too.
    let mut app = categories_app();
    open_folders(&mut app, 160, 45, '3', &["desktop"]);
    press(&mut app, KeyCode::Char('/'));
    typ(&mut app, "waybar");
    press(&mut app, KeyCode::Enter);
    let screen = settle(&mut app, 160, 45);
    assert!(screen.contains("waybar"), "{screen}");
    assert!(!screen.contains("firefox"), "{screen}");
}

#[test]
fn a_bundle_filter_finds_bundles_in_folders() {
    let mut app = categories_app();
    open_folders(&mut app, 160, 45, '2', &[]);
    press(&mut app, KeyCode::Char('/'));
    typ(&mut app, "vpn");
    press(&mut app, KeyCode::Enter);
    let screen = settle(&mut app, 160, 45);
    let list = column(&screen, 1);
    let line = list
        .lines()
        .find(|l| l.contains("work-vpn"))
        .expect(&screen);
    assert!(line.contains("work/net"), "{line}");
    assert!(!screen.contains("mac-desktop"), "{screen}");
}

#[test]
fn a_nested_package_shows_its_folder_in_the_details() {
    let mut app = categories_app();
    open_folders(&mut app, 120, 40, '3', &["cli"]);
    select(&mut app, "ripgrep");
    press(&mut app, KeyCode::Char('l'));
    let screen = settle(&mut app, 120, 40);
    assert!(screen.contains("packages/cli/ripgrep"), "{screen}");
    snapshot("categories-package-120", &screen);
}

#[test]
fn a_flat_package_details_do_not_show_a_folder() {
    let (mut app, _) = app();
    let screen = open_fd(&mut app);
    assert!(!screen.contains("packages/fd"), "{screen}");
}
