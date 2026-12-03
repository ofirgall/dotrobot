//! The `dots` binary: argument parsing, dispatch and exit codes.

mod add;
mod adopt;
mod agent_skill;
mod app;
mod bins;
mod cli;
mod completions;
mod cond_words;
mod config_cmd;
mod context;
mod doctor;
mod eject;
mod elevation;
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
mod patches;
mod pin;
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
mod skill_cmd;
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
mod why;
mod wording;
mod worktrees;

fn main() {
    // Interrupt exits 130; `apply` turns the first one into "stop after the current action".
    let _ = ctrlc::set_handler(reconcile::on_interrupt);
    std::process::exit(app::run(std::env::args_os().collect()));
}
