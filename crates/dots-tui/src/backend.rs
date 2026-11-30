//! The injected backend (design D1): the TUI only ever sees [`Report`]s, so it can never show
//! more than `--json` does, nor do more than the CLI can.

use std::collections::HashMap;
use std::io::Write;
use std::process::Stdio;
use std::sync::Mutex;
use std::time::Duration;

use dots_core::Report;

/// How the TUI runs `dots` commands. `argv` is a CLI argument list without the program name,
/// e.g. `["todo", "done", "karabiner/permissions"]`.
pub trait Backend: Send + Sync {
    /// Run a command in-process and return its report. Must not print anything: the TUI owns
    /// the screen while this runs (and it runs on a worker thread).
    fn run(&self, argv: &[String]) -> Report;
    /// Run a command that needs the terminal (apply, upgrade, `$EDITOR`) as a child `dots`
    /// process with inherited stdio, and return its exit code. The TUI has released the
    /// terminal before calling this.
    fn run_in_terminal(&self, argv: &[String]) -> i32;

    /// Run another program on the terminal (`$EDITOR <file>`, the pager with `stdin`), and
    /// return its exit code (127 when it cannot start).
    fn run_program(&self, argv: &[String], stdin: Option<&str>) -> i32 {
        run_program(argv, stdin)
    }

    /// Start a program in the background, detached from the terminal (`open <url>`).
    fn spawn_detached(&self, argv: &[String]) -> bool {
        let Some((prog, args)) = argv.split_first() else {
            return false;
        };
        std::process::Command::new(prog)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .is_ok()
    }
}

/// [`Backend::run_program`]'s default: the program inherits the terminal.
pub fn run_program(argv: &[String], stdin: Option<&str>) -> i32 {
    let Some((prog, args)) = argv.split_first() else {
        return 127;
    };
    let mut cmd = std::process::Command::new(prog);
    cmd.args(args);
    if stdin.is_some() {
        cmd.stdin(Stdio::piped());
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("dots ui: could not start {prog}: {e}");
            return 127;
        }
    };
    if let (Some(text), Some(mut pipe)) = (stdin, child.stdin.take()) {
        // A pager that quits early closes the pipe: that is not an error.
        let _ = pipe.write_all(text.as_bytes());
    }
    match child.wait() {
        Ok(s) => s.code().unwrap_or(1),
        Err(_) => 1,
    }
}

/// A backend for tests: canned reports per argv, an optional delay, and a record of calls.
#[derive(Default)]
pub struct FakeBackend {
    responses: Mutex<HashMap<Vec<String>, Report>>,
    delays: Mutex<HashMap<Vec<String>, Duration>>,
    delay: Duration,
    calls: Mutex<Vec<Vec<String>>>,
    terminal_calls: Mutex<Vec<Vec<String>>>,
    programs: Mutex<Vec<(Vec<String>, Option<String>)>>,
}

fn owned(argv: &[&str]) -> Vec<String> {
    argv.iter().map(|s| s.to_string()).collect()
}

impl FakeBackend {
    pub fn new() -> FakeBackend {
        FakeBackend::default()
    }

    /// Every query takes at least this long.
    pub fn with_delay(mut self, d: Duration) -> FakeBackend {
        self.delay = d;
        self
    }

    /// This argv takes `d` (overrides the global delay).
    pub fn delay_for(self, argv: &[&str], d: Duration) -> FakeBackend {
        self.delays.lock().unwrap().insert(owned(argv), d);
        self
    }

    pub fn with(self, argv: &[&str], report: Report) -> FakeBackend {
        self.set(argv, report);
        self
    }

    /// A successful report with this `data` (and the command's name from `argv[0]`).
    pub fn with_data(self, argv: &[&str], data: serde_json::Value) -> FakeBackend {
        let cmd = argv.first().copied().unwrap_or("status");
        self.with(argv, Report::ok(cmd, data))
    }

    /// Replace the response for `argv` (e.g. after an action changed the state).
    pub fn set(&self, argv: &[&str], report: Report) {
        self.responses.lock().unwrap().insert(owned(argv), report);
    }

    pub fn calls(&self) -> Vec<Vec<String>> {
        self.calls.lock().unwrap().clone()
    }

    pub fn terminal_calls(&self) -> Vec<Vec<String>> {
        self.terminal_calls.lock().unwrap().clone()
    }

    /// Other programs run or started (editor, pager, `open`), with what they got on stdin.
    pub fn programs(&self) -> Vec<(Vec<String>, Option<String>)> {
        self.programs.lock().unwrap().clone()
    }

    pub fn count(&self, argv: &[&str]) -> usize {
        let a = owned(argv);
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|c| **c == a)
            .count()
    }
}

impl Backend for FakeBackend {
    fn run(&self, argv: &[String]) -> Report {
        self.calls.lock().unwrap().push(argv.to_vec());
        let delay = self
            .delays
            .lock()
            .unwrap()
            .get(argv)
            .copied()
            .unwrap_or(self.delay);
        if !delay.is_zero() {
            std::thread::sleep(delay);
        }
        let canned = self.responses.lock().unwrap().get(argv).cloned();
        canned.unwrap_or_else(|| {
            Report::not_implemented(argv.first().map_or("status", String::as_str))
        })
    }

    fn run_in_terminal(&self, argv: &[String]) -> i32 {
        self.terminal_calls.lock().unwrap().push(argv.to_vec());
        0
    }

    fn run_program(&self, argv: &[String], stdin: Option<&str>) -> i32 {
        self.programs
            .lock()
            .unwrap()
            .push((argv.to_vec(), stdin.map(str::to_string)));
        0
    }

    fn spawn_detached(&self, argv: &[String]) -> bool {
        self.programs.lock().unwrap().push((argv.to_vec(), None));
        true
    }
}
