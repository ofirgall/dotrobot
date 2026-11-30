//! The one place that writes a report to stdout and stderr.

use std::io::Write;

use dots_core::{Diagnostic, Dirs, Env, ExitCode, GlobalOptions, Report};

use crate::config::UiConfig;
use crate::pager::page;
use crate::render::render_with;
use crate::ui::{Term, Ui};

/// Read `ui.toml` from the config dir. A missing file is the default configuration. Each
/// invalid or unknown key is a diagnostic and falls back to its own default; the valid keys
/// keep their values. Only a TOML syntax error discards the whole file.
pub fn load_config(dirs: &Dirs) -> (UiConfig, Vec<Diagnostic>) {
    let path = dirs.ui_toml();
    match std::fs::read_to_string(&path) {
        Ok(text) => UiConfig::parse_lenient(&text, &path.to_string_lossy()),
        Err(_) => (UiConfig::default(), Vec::new()),
    }
}

/// Render `report` for this process and write it. Resolves the context with the precedence
/// flag > env > `ui.toml` > detection, pages long human output, and returns the exit code.
///
/// A broken `ui.toml` (for example an unknown key) is reported as an error and turns a
/// successful run into exit 1; output still renders, with the default for each bad key. JSON output
/// never depends on `ui.toml`.
pub fn emit(report: &Report, opts: &GlobalOptions, env: &dyn Env, dirs: &Dirs) -> i32 {
    let mut exit = report.exit;
    let mut with_config_error;
    let mut report = report;
    let cfg = if opts.json {
        UiConfig::default()
    } else {
        let (c, diags) = load_config(dirs);
        if !diags.is_empty() {
            with_config_error = report.clone();
            with_config_error.errors.extend(diags);
            if exit == ExitCode::Success {
                exit = ExitCode::Error;
                with_config_error.exit = exit;
            }
            report = &with_config_error;
        }
        c
    };
    let ui = Ui::resolve(opts, env, &cfg, &Term::detect());
    let out = render_with(report, &ui, opts);
    // A closed pipe is not our failure; ignore write errors.
    if opts.json || !page(&ui, &out.stdout) {
        let _ = std::io::stdout().write_all(out.stdout.as_bytes());
    }
    let _ = std::io::stderr().write_all(out.stderr.as_bytes());
    exit.code()
}
