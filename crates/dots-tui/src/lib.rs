//! The full-screen view of `dots` (`dots ui`).
//!
//! The crate knows nothing about how commands run: it gets a [`Backend`] that turns an argv into
//! a [`dots_core::Report`] (queries and quick actions) or hands the terminal to a command
//! (apply, upgrade, editors). Everything on screen is built from those reports' JSON data.

pub mod ansi;
pub mod app;
pub mod backend;
pub mod cmdline;
pub mod draw;
pub mod hit;
pub mod keymap;
pub mod loader;
pub mod markdown;
pub mod model;
pub mod nav;
pub mod options;
pub mod panels;
pub mod preview;
pub mod snapshot;
pub mod terminal;
pub mod theme;
pub mod util;

use std::io::{self, Write};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossterm::event::{self, Event, KeyEventKind};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

pub use app::{App, TerminalJob};
pub use backend::{Backend, FakeBackend};
pub use options::{ColorMode, Previewers, ThemeKind, TuiOptions};
pub use snapshot::SnapshotKey;

/// Run the view until the user quits. Returns the exit code for `dots ui`.
pub fn run(backend: Arc<dyn Backend>, opts: TuiOptions) -> io::Result<i32> {
    let mut guard = terminal::Guard::enter(terminal::Crossterm, opts.mouse)?;
    let mut term = Terminal::new(CrosstermBackend::new(io::stdout()))?;
    term.clear()?;
    let mut app = App::new(backend.clone(), &opts);
    let mut last_draw: Option<Instant> = None;
    loop {
        app.pump();
        let due = last_draw.is_none_or(|t| t.elapsed() >= Duration::from_secs(1));
        if app.take_dirty() || due {
            term.draw(|f| app.draw(f))?;
            last_draw = Some(Instant::now());
        }
        if app.quit {
            break;
        }
        if let Some(job) = app.take_terminal_request() {
            let code = hand_over(&mut guard, backend.as_ref(), &job, wait_for_key)?;
            term.clear()?;
            app.after_terminal(&job, code);
            last_draw = None;
            continue;
        }
        if event::poll(Duration::from_millis(50))? {
            app.handle_event(event::read()?);
        }
    }
    drop(term);
    drop(guard);
    Ok(0)
}

/// Give the terminal to a child (design D5): leave the TUI's modes, run it, wait for a key when
/// it printed something worth reading, and take the terminal back. The guard is re-acquired
/// even when the child could not start.
pub fn hand_over<S: terminal::Screen>(
    guard: &mut terminal::Guard<S>,
    backend: &dyn Backend,
    job: &TerminalJob,
    wait: impl FnOnce(),
) -> io::Result<i32> {
    guard.suspend();
    let code = match job {
        TerminalJob::Dots(argv) => {
            println!("$ {}", job.command_line());
            let code = backend.run_in_terminal(argv);
            print!("\npress any key to return to dots ui ");
            let _ = io::stdout().flush();
            code
        }
        TerminalJob::Program { argv, stdin } => backend.run_program(argv, stdin.as_deref()),
    };
    if job.waits() {
        wait();
    }
    guard.resume()?;
    Ok(code)
}

/// Wait for one key press on the normal screen.
fn wait_for_key() {
    if crossterm::terminal::enable_raw_mode().is_ok() {
        loop {
            match event::read() {
                Ok(Event::Key(k)) if k.kind != KeyEventKind::Release => break,
                Ok(_) => continue,
                Err(_) => break,
            }
        }
        let _ = crossterm::terminal::disable_raw_mode();
    }
}

/// Render one frame into a string, one line per terminal row (for tests and snapshots).
pub fn render_to_string(app: &mut App, width: u16, height: u16) -> String {
    let mut term =
        Terminal::new(ratatui::backend::TestBackend::new(width, height)).expect("a test terminal");
    term.draw(|f| app.draw(f)).expect("drawing");
    buffer_text(term.backend().buffer())
}

/// The text of a buffer, trailing spaces trimmed.
pub fn buffer_text(buf: &ratatui::buffer::Buffer) -> String {
    let mut out = String::new();
    for y in 0..buf.area.height {
        let mut line = String::new();
        let mut skip = 0;
        for x in 0..buf.area.width {
            if skip > 0 {
                skip -= 1;
                continue;
            }
            let sym = buf[(x, y)].symbol();
            skip = unicode_width::UnicodeWidthStr::width(sym).saturating_sub(1);
            line.push_str(sym);
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// The terminal's modes and the child, in one log.
    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<String>>>);

    impl Log {
        fn push(&self, s: &str) {
            self.0.lock().unwrap().push(s.to_string());
        }
        fn get(&self) -> Vec<String> {
            self.0.lock().unwrap().clone()
        }
    }

    impl terminal::Screen for Log {
        fn enter(&mut self, mouse: bool) -> io::Result<()> {
            self.push(if mouse { "enter mouse" } else { "enter" });
            Ok(())
        }
        fn leave(&mut self) -> io::Result<()> {
            self.push("leave");
            Ok(())
        }
    }

    /// A child that records when it runs (so the order shows whether the terminal was free).
    struct Child(Log);

    impl Backend for Child {
        fn run(&self, argv: &[String]) -> dots_core::Report {
            dots_core::Report::not_implemented(&argv[0])
        }
        fn run_in_terminal(&self, argv: &[String]) -> i32 {
            self.0.push(&format!("child dots {}", argv.join(" ")));
            3
        }
        fn run_program(&self, argv: &[String], stdin: Option<&str>) -> i32 {
            self.0.push(&format!(
                "child {} stdin={}",
                argv.join(" "),
                stdin.unwrap_or("-")
            ));
            0
        }
    }

    #[test]
    fn the_guard_is_released_around_a_child_and_taken_back() {
        let log = Log::default();
        let mut guard = terminal::Guard::enter(log.clone(), true).unwrap();
        let child = Child(log.clone());
        let job = TerminalJob::Dots(vec!["apply".into()]);
        let code = hand_over(&mut guard, &child, &job, || log.push("key")).unwrap();
        assert_eq!(code, 3);
        assert!(guard.is_active());
        assert_eq!(
            log.get(),
            vec![
                "enter mouse",
                "leave",
                "child dots apply",
                "key",
                "enter mouse"
            ]
        );
    }

    #[test]
    fn an_editor_or_pager_returns_without_waiting_for_a_key() {
        let log = Log::default();
        let mut guard = terminal::Guard::enter(log.clone(), false).unwrap();
        let child = Child(log.clone());
        let job = TerminalJob::Program {
            argv: vec!["less".into(), "-R".into()],
            stdin: Some("text".into()),
        };
        hand_over(&mut guard, &child, &job, || log.push("key")).unwrap();
        assert_eq!(
            log.get(),
            vec!["enter", "leave", "child less -R stdin=text", "enter"]
        );
    }
}
