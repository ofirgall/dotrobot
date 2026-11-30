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
use dots_tui::{App, ColorMode, FakeBackend, TerminalJob, TuiOptions, render_to_string};
use serde_json::Value;

/// 2026-06-01T12:00:00Z: the fixtures' "now".
fn clock() -> Clock {
    Arc::new(|| SystemTime::UNIX_EPOCH + Duration::from_secs(1_780_315_200))
}

fn fixture() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/world.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// A backend answering every query in `world.json` (keys are argv joined by spaces).
fn backend() -> FakeBackend {
    let mut b = FakeBackend::new();
    if let Value::Object(m) = fixture() {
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
    settle(&mut app, 160, 45);
    assert_eq!(b.count(&["status", "--all", "--refresh"]), 1);
    assert_eq!(b.count(&["log"]), 2, "every query runs again");
    // `r` refreshes only the focused column, without --refresh.
    press(&mut app, KeyCode::Char('8'));
    settle(&mut app, 160, 45);
    let facts = b.count(&["facts"]);
    let logs = b.count(&["log"]);
    press(&mut app, KeyCode::Char('r'));
    settle(&mut app, 160, 45);
    assert_eq!(b.count(&["facts"]), facts + 1);
    assert_eq!(b.count(&["log"]), logs);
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
fn ticking_off_and_back_on_keeps_the_row_highlighted() {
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
    assert_eq!(app.selected_key().as_deref(), Some("karabiner/permissions"));
    todo["actions"][0]["status"] = "pending".into();
    todo["pending"] = 2.into();
    b.set(&["todo"], Report::ok("todo", todo));
    press(&mut app, KeyCode::Char(' '));
    settle(&mut app, 160, 45);
    assert_eq!(b.count(&["todo", "reopen", "karabiner/permissions"]), 1);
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
                "/home/me/dotfiles/packages/fd/package.toml".into()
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
