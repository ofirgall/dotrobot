//! Parse, dispatch, render, exit.

use std::ffi::OsString;
use std::io::Write;

use clap::FromArgMatches;
use clap::error::ErrorKind;
use dots_core::commands::{COMMANDS, USAGE};
use dots_core::report::Diagnostic;
use dots_core::{Dirs, ExitCode, GlobalOptions, ProcessEnv, Report};
use dots_ui::{Mode, render};

use crate::cli::{self, Cli};
use crate::handlers;

/// Everything a handler may need besides its own arguments.
pub struct Context {
    pub opts: GlobalOptions,
    pub dirs: Dirs,
    /// Load a repo whose `requires_dots` this binary does not meet (`dots doctor` only); every
    /// other command fails with `dots-too-old`.
    pub any_dots_version: bool,
}

/// The subcommand and its arguments, without the program name or global flags.
pub(crate) fn command_line(args: &[OsString]) -> Option<String> {
    let mut out: Vec<String> = Vec::new();
    let mut it = args
        .iter()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned());
    while let Some(a) = it.next() {
        match a.as_str() {
            "--json" | "-q" | "--quiet" | "-v" | "-vv" | "--verbose" | "--no-input"
            | "--offline" => {}
            "--color" | "--machine-config" | "--home" => {
                it.next();
            }
            _ if a.starts_with("--color=")
                || a.starts_with("--machine-config=")
                || a.starts_with("--home=") => {}
            _ => out.push(a),
        }
    }
    (!out.is_empty()).then(|| out.join(" "))
}

pub fn run(args: Vec<OsString>) -> i32 {
    let env = ProcessEnv;
    let json_requested = args.iter().any(|a| a == "--json");

    let cli = match cli::command()
        .try_get_matches_from(&args)
        .and_then(|m| Cli::from_arg_matches(&m).map_err(|e| e.format(&mut cli::command())))
    {
        Ok(cli) => cli,
        Err(err) => return handle_parse_error(err, &args, json_requested),
    };

    // Hidden: candidates for the completion scripts. Quiet, fast, never fails.
    if let Some(cli::Cmd::Complete { words }) = &cli.command {
        return crate::completions::run_hidden(words);
    }
    dots_engine::set_command(command_line(&args));
    let opts = cli.global.to_options();
    let dirs = Dirs::resolve(opts.home.as_deref(), &env);
    let any_dots_version = matches!(cli.command, Some(cli::Cmd::Doctor { .. }));
    let ctx = Context {
        opts,
        dirs,
        any_dots_version,
    };
    // After parsing, so `--help` and `--version` still work under sudo.
    if let Some(user) = crate::sudo_guard::refuse_for(&crate::sudo_guard::Started {
        root: crate::settings_phase::running_as_root(),
        env: &env,
    }) {
        let name = cli.command.as_ref().map_or("status", cli::Cmd::name);
        let report = Report::failure(
            name,
            ExitCode::Error,
            vec![Diagnostic::from_code("run-as-root", &[("user", &user)])],
        );
        return dots_ui::emit(&report, &ctx.opts, &env, &ctx.dirs);
    }
    // An elevated shell cannot follow links a normal one made (Windows): refuse before the
    // run misreads them.
    if matches!(
        cli.command.as_ref().map(cli::Cmd::name),
        Some("apply" | "plan" | "upgrade" | "adopt" | "remove" | "restore")
    ) && let Some(d) = crate::elevation::refuse(&ctx.dirs, &env)
    {
        let name = cli.command.as_ref().map_or("status", cli::Cmd::name);
        let report = Report::failure(name, ExitCode::Error, vec![d]);
        return dots_ui::emit(&report, &ctx.opts, &env, &ctx.dirs);
    }
    // `dots ui`, and bare `dots` when ui.toml says `home = "ui"`, take over the terminal.
    match &cli.command {
        Some(cli::Cmd::Ui { no_mouse }) => return crate::tui::run(&ctx, *no_mouse, &env),
        Some(cli::Cmd::Web { port, no_open }) => {
            return crate::web::run(&ctx, *port, *no_open, &env);
        }
        None if args.len() == 1 && crate::tui::home_is_ui(&ctx, &env) => {
            return crate::tui::run(&ctx, false, &env);
        }
        _ => {}
    }
    let report = handlers::dispatch(cli.command.as_ref(), &ctx);

    // Resolves flags > env > ui.toml > detection, pages long output, writes stdout/stderr.
    dots_ui::emit(&report, &ctx.opts, &env, &ctx.dirs)
}

fn emit(report: &Report, mode: Mode, opts: &GlobalOptions) {
    let out = render(report, mode, opts);
    // A closed pipe is not our failure; ignore write errors.
    let _ = std::io::stdout().write_all(out.stdout.as_bytes());
    let _ = std::io::stderr().write_all(out.stderr.as_bytes());
}

/// Help and version exit 0. Every real parse failure is a usage error: exit 64, not clap's 2.
fn handle_parse_error(err: clap::Error, args: &[OsString], json: bool) -> i32 {
    if matches!(
        err.kind(),
        ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
    ) {
        let _ = err.print();
        return ExitCode::Success.code();
    }
    if json {
        // Under --json stdout carries exactly one document, so the error goes there.
        let recognised = args
            .iter()
            .filter_map(|a| a.to_str())
            .find(|a| COMMANDS.contains(a));
        let rendered = err.render().to_string();
        let message = clean_message(&rendered);
        let help = match recognised {
            Some(c) => format!("dots {c} --help"),
            None => "dots --help".to_string(),
        };
        let mut diag =
            Diagnostic::from_code("usage-error", &[("detail", &message), ("help", &help)]);
        if let Some(s) = suggestion(&rendered) {
            diag.hint = format!("Did you mean `{s}`?");
        }
        let report = Report::failure(recognised.unwrap_or(USAGE), ExitCode::Usage, vec![diag]);
        emit(
            &report,
            Mode::Json,
            &GlobalOptions {
                json: true,
                ..Default::default()
            },
        );
    } else {
        let _ = err.print();
    }
    ExitCode::Usage.code()
}

/// The first paragraph of clap's text, without the `error:` prefix, on one line.
pub(crate) fn clean_message(rendered: &str) -> String {
    let para = rendered.trim().split("\n\n").next().unwrap_or("");
    let para = para.strip_prefix("error:").unwrap_or(para);
    para.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The value in clap's "a similar subcommand exists: 'x'" tip, if any.
fn suggestion(rendered: &str) -> Option<String> {
    let line = rendered
        .lines()
        .find(|l| l.contains("similar") && l.contains("exists:"))?;
    let rest = line.split("exists:").nth(1)?;
    Some(rest.trim().trim_matches('\'').to_string())
}
