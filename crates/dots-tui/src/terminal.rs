//! Owning the terminal: raw mode, the alternate screen and mouse capture, always given back (on
//! drop, before a panic message, and around commands that need the terminal).

use std::io::{self, Write};
use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering};

use crossterm::event::{DisableMouseCapture, EnableMouseCapture};
use crossterm::terminal::{EnterAlternateScreen, LeaveAlternateScreen};
use crossterm::{cursor, execute, terminal};

/// Switching the terminal in and out of the TUI's modes.
pub trait Screen {
    fn enter(&mut self, mouse: bool) -> io::Result<()>;
    fn leave(&mut self) -> io::Result<()>;
}

/// The real terminal, through crossterm, on stdout.
#[derive(Debug, Default)]
pub struct Crossterm;

impl Screen for Crossterm {
    fn enter(&mut self, mouse: bool) -> io::Result<()> {
        install_panic_hook();
        ACTIVE.store(true, Ordering::SeqCst);
        terminal::enable_raw_mode()?;
        let mut out = io::stdout();
        execute!(out, EnterAlternateScreen, cursor::Hide)?;
        if mouse {
            execute!(out, EnableMouseCapture)?;
        }
        Ok(())
    }

    fn leave(&mut self) -> io::Result<()> {
        restore();
        Ok(())
    }
}

/// Whether the real terminal is in the TUI's modes (the panic hook restores only then).
static ACTIVE: AtomicBool = AtomicBool::new(false);
static HOOK: Once = Once::new();

/// Turn everything off, best effort, in the reverse order. Safe to call twice.
pub fn restore() {
    let mut out = io::stdout();
    let _ = execute!(out, DisableMouseCapture, LeaveAlternateScreen, cursor::Show);
    let _ = terminal::disable_raw_mode();
    let _ = out.flush();
    ACTIVE.store(false, Ordering::SeqCst);
}

/// Restore the terminal before the panic message is printed, so it is readable.
fn install_panic_hook() {
    HOOK.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if ACTIVE.load(Ordering::SeqCst) {
                restore();
            }
            previous(info);
        }));
    });
}

/// Holds the terminal while alive.
pub struct Guard<S: Screen> {
    screen: S,
    mouse: bool,
    active: bool,
}

impl<S: Screen> Guard<S> {
    pub fn enter(mut screen: S, mouse: bool) -> io::Result<Guard<S>> {
        if let Err(e) = screen.enter(mouse) {
            let _ = screen.leave();
            return Err(e);
        }
        Ok(Guard {
            screen,
            mouse,
            active: true,
        })
    }

    /// Give the terminal back for a while (a child `dots apply`, `$EDITOR`).
    pub fn suspend(&mut self) {
        if self.active {
            let _ = self.screen.leave();
            self.active = false;
        }
    }

    pub fn resume(&mut self) -> io::Result<()> {
        if !self.active {
            self.screen.enter(self.mouse)?;
            self.active = true;
        }
        Ok(())
    }

    pub fn is_active(&self) -> bool {
        self.active
    }
}

impl<S: Screen> Drop for Guard<S> {
    fn drop(&mut self) {
        if self.active {
            let _ = self.screen.leave();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Recording(Arc<Mutex<Vec<String>>>);

    impl Screen for Recording {
        fn enter(&mut self, mouse: bool) -> io::Result<()> {
            self.0.lock().unwrap().push(format!("enter mouse={mouse}"));
            Ok(())
        }
        fn leave(&mut self) -> io::Result<()> {
            self.0.lock().unwrap().push("leave".into());
            Ok(())
        }
    }

    #[test]
    fn dropping_the_guard_restores_the_terminal() {
        let rec = Recording::default();
        {
            let _g = Guard::enter(rec.clone(), true).unwrap();
        }
        assert_eq!(*rec.0.lock().unwrap(), vec!["enter mouse=true", "leave"]);
    }

    #[test]
    fn suspend_and_resume_release_and_reacquire() {
        let rec = Recording::default();
        {
            let mut g = Guard::enter(rec.clone(), false).unwrap();
            g.suspend();
            assert!(!g.is_active());
            g.suspend();
            g.resume().unwrap();
            assert!(g.is_active());
        }
        assert_eq!(
            *rec.0.lock().unwrap(),
            vec!["enter mouse=false", "leave", "enter mouse=false", "leave"]
        );
    }

    #[test]
    fn a_panic_unwinding_through_the_guard_restores_first() {
        let rec = Recording::default();
        let r = rec.clone();
        let result = std::panic::catch_unwind(move || {
            let _g = Guard::enter(r, true).unwrap();
            panic!("boom");
        });
        assert!(result.is_err());
        assert_eq!(*rec.0.lock().unwrap(), vec!["enter mouse=true", "leave"]);
    }
}
