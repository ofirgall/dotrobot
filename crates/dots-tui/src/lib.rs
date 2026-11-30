//! The full-screen view of `dots` (`dots ui`).
//!
//! The crate knows nothing about how commands run: it gets a [`Backend`] that turns an argv into
//! a [`dots_core::Report`] (queries and quick actions) or hands the terminal to a command
//! (apply, upgrade, editors). Everything on screen is built from those reports' JSON data.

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
pub mod terminal;
pub mod theme;
pub mod util;

use std::io::{self, Write};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossterm::event::{self, Event, KeyEventKind};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

pub use app::App;
pub use backend::{Backend, FakeBackend};
pub use options::{ColorMode, Previewers, ThemeKind, TuiOptions};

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
        if let Some(argv) = app.take_terminal_request() {
            guard.suspend();
            let code = run_in_terminal(backend.as_ref(), &argv);
            guard.resume()?;
            term.clear()?;
            app.after_terminal(&argv, code);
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

/// Hand the terminal to a command, then wait for a key so its output can be read.
fn run_in_terminal(backend: &dyn Backend, argv: &[String]) -> i32 {
    println!("$ dots {}", cmdline::display(argv));
    let code = backend.run_in_terminal(argv);
    print!("\nPress any key to return to dots ui ");
    let _ = io::stdout().flush();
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
    code
}

/// Render one frame into a string, one line per terminal row (for tests and snapshots).
pub fn render_to_string(app: &mut App, width: u16, height: u16) -> String {
    let mut term = Terminal::new(ratatui::backend::TestBackend::new(width, height))
        .expect("a test terminal");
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
