//! The `dots` binary: argument parsing, dispatch and exit codes.

mod add;
mod adopt;
mod agent_skill;
mod app;
mod askpass;
mod bins;
mod cli;
mod completions;
mod cond_words;
mod config_cmd;
mod context;
mod doctor;
mod edit_cmd;
mod eject;
mod elevation;
mod events;
mod files_phase;
mod handlers;
mod history;
mod hooks_phase;
mod init;
mod inspect;
mod integrity;
mod inventory;
mod lint_cmd;
mod lock_cmd;
mod migrate;
mod outdated;
mod override_cmd;
mod override_files;
mod patches;
mod pin;
mod pin_git;
mod pin_rev;
mod preview;
mod providers;
mod pull;
mod questions;
mod reconcile;
mod restore;
mod review_glue;
mod roots;
mod search;
mod services_phase;
mod settings_phase;
mod share;
mod show;
mod skill_ask;
mod skill_cmd;
mod skill_units;
mod sources;
mod status;
mod stream;
mod sudo_guard;
mod todo;
mod tui;
mod upgrade;
mod upstream;
mod verify;
mod views;
#[cfg(unix)]
mod watch;
mod web;
mod web_bundle;
mod why;
mod wording;
mod worktrees;

fn main() {
    // sudo's askpass helper mode comes before everything (ctrlc, argument parsing, logging,
    // config) and never returns to normal startup.
    if askpass::requested() {
        askpass::run();
    }
    // Normal startup: no child of dots may inherit the helper variables. Before any thread
    // exists (the ctrlc handler below spawns one).
    askpass::scrub_env();
    // Interrupt exits 130; `apply` turns the first one into "stop after the current action".
    let _ = ctrlc::set_handler(reconcile::on_interrupt);
    let args: Vec<std::ffi::OsString> = std::env::args_os().collect();
    // Windows gives the main thread 1 MiB of stack, which a debug build's command dispatch
    // outgrows; run on a thread with the 8 MiB that macOS and Linux give main.
    let code = std::thread::Builder::new()
        .name("dots".into())
        .stack_size(8 * 1024 * 1024)
        .spawn(move || app::run(args))
        .map(|t| t.join().unwrap_or(101))
        .unwrap_or_else(|_| 101);
    std::process::exit(code);
}
