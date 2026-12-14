//! `dots web`: the local browser interface.
//!
//! Placeholder: the launcher (Bun check, unpacking the bundle, the running-instance record,
//! exec) is not written yet. Only the argument rules live here for now.

use dots_core::{Diagnostic, ExitCode, Report};

use crate::app::Context;

fn usage_error(detail: &str, hint: &str) -> Report {
    let mut d = Diagnostic::from_code(
        "usage-error",
        &[("detail", detail), ("help", "dots web --help")],
    );
    d.hint = hint.to_string();
    Report::failure("web", ExitCode::Usage, vec![d])
}

/// `dots web [--port <n>] [--no-open]`.
pub fn run(ctx: &Context) -> Report {
    if ctx.opts.json {
        return usage_error(
            "`dots web` is interactive and has no JSON output.",
            "Run `dots status --json` for the data the page shows.",
        );
    }
    // Placeholder until the launcher exists: reports `not-implemented` like any stub.
    Report::failure(
        "web",
        ExitCode::Error,
        vec![Diagnostic::from_code(
            "not-implemented",
            &[("command", "dots web")],
        )],
    )
}
