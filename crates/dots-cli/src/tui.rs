//! `dots ui`: the full-screen view. The view lives in `dots-tui`; this module decides whether it
//! may start, reads `ui.toml` into its options, and gives it a backend that runs commands
//! in-process (queries) or as a child process on the real terminal (apply, upgrade, editors).

use std::ffi::OsString;
use std::io::IsTerminal;
use std::sync::Arc;

use clap::FromArgMatches;
use dots_core::commands::{COMMANDS, USAGE};
use dots_core::{ColorChoice, Diagnostic, Dirs, Env, ExitCode, GlobalOptions, ProcessEnv, Report};
use dots_tui::{Backend, ColorMode, ThemeKind, TuiOptions};
use dots_ui::{HomeChoice, IconSet, Theme, Tier};

use crate::app::Context;
use crate::cli::{self, Cli, Cmd};

const HINT: &str = "Run `dots status` for the same overview as text.";

fn usage_error(command: &str, detail: &str, hint: &str) -> Report {
    let mut d = Diagnostic::from_code(
        "usage-error",
        &[
            ("detail", detail),
            ("help", &format!("dots {command} --help")),
        ],
    );
    if !hint.is_empty() {
        d.hint = hint.to_string();
    }
    Report::failure(command, ExitCode::Usage, vec![d])
}

/// Why the full-screen view cannot start here, if it cannot.
fn refused_because(opts: &GlobalOptions, env: &dyn Env) -> Option<&'static str> {
    let tty = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    refused_on(opts, env, tty)
}

/// [`refused_because`], with whether stdin and stdout are terminals given.
fn refused_on(opts: &GlobalOptions, env: &dyn Env, tty: bool) -> Option<&'static str> {
    if opts.json {
        return Some("`dots ui` is interactive and has no JSON output.");
    }
    if !tty {
        return Some("`dots ui` needs a terminal: stdin and stdout must not be redirected.");
    }
    if env.get_str("TERM").as_deref() == Some("dumb") {
        return Some("`dots ui` cannot draw on this terminal (TERM=dumb).");
    }
    if env.get_str("DOTS_UI").as_deref() == Some("plain") {
        return Some("`dots ui` is off because DOTS_UI=plain asks for plain output.");
    }
    None
}

/// `dots ui` reached through dispatch (from inside the view, or a test): never starts a view.
pub fn refusal(_ctx: &Context) -> Report {
    usage_error("ui", "`dots ui` cannot be started from here.", HINT)
}

/// Bare `dots` opens the view when `ui.toml` says `home = "ui"` and it can start.
pub fn home_is_ui(ctx: &Context, env: &dyn Env) -> bool {
    refused_because(&ctx.opts, env).is_none()
        && dots_ui::load_config(&ctx.dirs).0.home == HomeChoice::Ui
}

/// `dots ui [--no-mouse]`.
pub fn run(ctx: &Context, no_mouse: bool, env: &dyn Env) -> i32 {
    if let Some(why) = refused_because(&ctx.opts, env) {
        return dots_ui::emit(&usage_error("ui", why, HINT), &ctx.opts, env, &ctx.dirs);
    }
    let opts = options(ctx, no_mouse, env);
    let backend = Arc::new(CliBackend {
        base: ctx.opts.clone(),
    });
    match dots_tui::run(backend, opts) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("dots ui: the terminal failed: {e}");
            ExitCode::Error.code()
        }
    }
}

/// `ui.toml` and the terminal, as the view's options.
fn options(ctx: &Context, no_mouse: bool, env: &dyn Env) -> TuiOptions {
    let (cfg, diags) = dots_ui::load_config(&ctx.dirs);
    let config_errors: Vec<String> = diags.iter().map(|d| d.message.clone()).collect();
    let color = match dots_ui::detect_tier_with(ctx.opts.color, cfg.color, env, true) {
        Tier::Plain => ColorMode::None,
        Tier::Basic => ColorMode::Basic,
        Tier::Rich => ColorMode::Rich,
    };
    let theme = match dots_ui::detect_theme(cfg.theme, env) {
        Theme::Dark => ThemeKind::Dark,
        Theme::Light => ThemeKind::Light,
    };
    TuiOptions {
        mouse: cfg.mouse && !no_mouse,
        color,
        theme,
        ascii: cfg.icons == Some(IconSet::Ascii),
        keys: cfg.keys.clone(),
        previewer: dots_tui::Previewers {
            markdown: cfg.previewer.markdown.clone(),
            text: cfg.previewer.text.clone(),
            diff: cfg.previewer.diff.clone(),
        },
        config_errors,
        utc_offset: utc_offset(env),
        editor: ["VISUAL", "EDITOR"]
            .iter()
            .find_map(|k| env.get_str(k).filter(|v| !v.trim().is_empty())),
        pager: ["DOTS_PAGER", "PAGER"]
            .iter()
            .find_map(|k| env.get_str(k).filter(|v| !v.trim().is_empty())),
        home: Some(ctx.dirs.home.clone()),
        snapshot: Some(snapshot_key(ctx, env)),
        detail_delay: std::time::Duration::from_millis(100),
    }
}

/// What the launch snapshot (`<cache>/tui/`) is for: the repo the queries read (resolved as
/// every command resolves it, without detecting facts), this machine, the home and the dots
/// version. A snapshot taken for anything else is never shown.
pub fn snapshot_key(ctx: &Context, env: &dyn Env) -> dots_tui::SnapshotKey {
    let main = crate::context::main_root(ctx);
    let repo = match env.get_str("DOTS_ROOT").filter(|v| !v.is_empty()) {
        Some(r) => match r.strip_prefix("~/") {
            Some(rest) => ctx.dirs.home.join(rest),
            None if r == "~" => ctx.dirs.home.clone(),
            None => r.into(),
        },
        None => {
            let state = dots_engine::State::load(&ctx.dirs.state_json()).0;
            match crate::roots::selected(&ctx.dirs, &state, &main) {
                crate::roots::Selected::Use(p) => p,
                _ => main,
            }
        }
    };
    let host = std::process::Command::new("hostname")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    let machine_toml = ctx.dirs.machine_toml(ctx.opts.machine_config.as_deref());
    dots_tui::SnapshotKey {
        dir: ctx.dirs.cache.join("tui"),
        repo: repo.display().to_string(),
        machine: format!(
            "{host} {}{}",
            machine_toml.display(),
            if ctx.opts.offline { " offline" } else { "" }
        ),
        home: ctx.dirs.home.display().to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
    }
}

/// The local time zone's offset from UTC in seconds (History shows local times). Asked once
/// from `date +%z`, since the standard library has no time zones; UTC when that fails or `TZ`
/// says UTC.
fn utc_offset(env: &dyn Env) -> i64 {
    if matches!(env.get_str("TZ").as_deref(), Some("UTC" | "UTC0" | "GMT")) {
        return 0;
    }
    let Ok(out) = std::process::Command::new("date").arg("+%z").output() else {
        return 0;
    };
    parse_offset(String::from_utf8_lossy(&out.stdout).trim()).unwrap_or(0)
}

/// `+0200` / `-0530` as seconds.
fn parse_offset(z: &str) -> Option<i64> {
    let (sign, rest) = match z.as_bytes().first()? {
        b'+' => (1, &z[1..]),
        b'-' => (-1, &z[1..]),
        _ => return None,
    };
    if rest.len() != 4 || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let h: i64 = rest[..2].parse().ok()?;
    let m: i64 = rest[2..].parse().ok()?;
    Some(sign * (h * 3600 + m * 60))
}

/// Runs commands for the view with the same parser and handlers as the command line.
pub struct CliBackend {
    /// The options `dots ui` started with; `--home`, `--machine-config` and `--offline` carry
    /// over to every command it runs.
    pub base: GlobalOptions,
}

impl CliBackend {
    fn base_flags(&self) -> Vec<OsString> {
        let mut v = Vec::new();
        if let Some(h) = &self.base.home {
            v.push("--home".into());
            v.push(h.clone().into_os_string());
        }
        if let Some(m) = &self.base.machine_config {
            v.push("--machine-config".into());
            v.push(m.clone().into_os_string());
        }
        if self.base.offline {
            v.push("--offline".into());
        }
        v
    }
}

impl Backend for CliBackend {
    fn run(&self, argv: &[String]) -> Report {
        let name = argv
            .first()
            .map(String::as_str)
            .filter(|a| COMMANDS.contains(a))
            .unwrap_or(USAGE);
        let mut args: Vec<OsString> = vec!["dots".into()];
        args.extend(argv.iter().map(OsString::from));
        let cli = match cli::command()
            .try_get_matches_from(&args)
            .and_then(|m| Cli::from_arg_matches(&m).map_err(|e| e.format(&mut cli::command())))
        {
            Ok(c) => c,
            Err(e) => {
                let detail = crate::app::clean_message(&e.render().to_string());
                return usage_error(name, &detail, "");
            }
        };
        if matches!(cli.command, Some(Cmd::Ui { .. } | Cmd::Complete { .. })) {
            return usage_error(
                name,
                &format!("`dots {name}` does not run inside `dots ui`."),
                "",
            );
        }
        let mut opts = cli.global.to_options();
        if opts.home.is_none() {
            opts.home = self.base.home.clone();
        }
        if opts.machine_config.is_none() {
            opts.machine_config = self.base.machine_config.clone();
        }
        opts.offline |= self.base.offline;
        opts.json = true;
        opts.no_input = true;
        opts.color = Some(ColorChoice::Never);
        let env = ProcessEnv;
        let dirs = Dirs::resolve(opts.home.as_deref(), &env);
        let ctx = Context {
            opts,
            dirs,
            any_dots_version: name == "doctor",
        };
        if matches!(name, "adopt" | "remove" | "restore")
            && let Some(d) = crate::elevation::refuse(&ctx.dirs, &env)
        {
            return Report::failure(name, ExitCode::Error, vec![d]);
        }
        crate::handlers::dispatch(cli.command.as_ref(), &ctx)
    }

    fn run_in_terminal(&self, argv: &[String]) -> i32 {
        let exe = match std::env::current_exe() {
            Ok(e) => e,
            Err(e) => {
                eprintln!("dots ui: cannot find the dots binary: {e}");
                return ExitCode::Error.code();
            }
        };
        match std::process::Command::new(exe)
            .args(self.base_flags())
            .args(argv)
            .status()
        {
            Ok(s) => s.code().unwrap_or(ExitCode::Error.code()),
            Err(e) => {
                eprintln!("dots ui: could not start dots: {e}");
                ExitCode::Error.code()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn backend(home: Option<&std::path::Path>) -> CliBackend {
        CliBackend {
            base: GlobalOptions {
                home: home.map(|h| h.to_path_buf()),
                ..GlobalOptions::default()
            },
        }
    }

    fn argv(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn it_refuses_dumb_terminals_plain_mode_and_json_even_on_a_tty() {
        let opts = GlobalOptions::default();
        let none = dots_core::env::MapEnv::new().with("TERM", "xterm-256color");
        assert_eq!(refused_on(&opts, &none, true), None);
        assert!(refused_on(&opts, &none, false).is_some_and(|w| w.contains("terminal")));
        let dumb = dots_core::env::MapEnv::new().with("TERM", "dumb");
        assert!(refused_on(&opts, &dumb, true).is_some_and(|w| w.contains("TERM=dumb")));
        let plain = none.clone().with("DOTS_UI", "plain");
        assert!(refused_on(&opts, &plain, true).is_some_and(|w| w.contains("DOTS_UI=plain")));
        let json = GlobalOptions {
            json: true,
            ..GlobalOptions::default()
        };
        assert!(refused_on(&json, &none, true).is_some_and(|w| w.contains("JSON")));
    }

    #[test]
    fn time_zone_offsets() {
        assert_eq!(parse_offset("+0200"), Some(7200));
        assert_eq!(parse_offset("-0530"), Some(-19800));
        assert_eq!(parse_offset("UTC"), None);
    }

    #[test]
    fn a_bad_argument_is_a_usage_error_report() {
        let r = backend(None).run(&argv(&["status", "--bogus"]));
        assert_eq!(r.command, "status");
        assert_eq!(r.exit, ExitCode::Usage);
        assert_eq!(r.errors[0].code, "usage-error");
    }

    #[test]
    fn ui_does_not_start_inside_ui() {
        let r = backend(None).run(&argv(&["ui"]));
        assert_eq!(r.exit, ExitCode::Usage);
    }

    #[test]
    fn queries_run_in_process_under_the_same_home() {
        let tmp = tempfile::tempdir().unwrap();
        let r = backend(Some(tmp.path())).run(&argv(&["facts"]));
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert_eq!(r.command, "facts");
        assert!(r.data.get("facts").is_some());
    }

    #[test]
    fn the_terminal_command_carries_the_base_flags() {
        let tmp = tempfile::tempdir().unwrap();
        let mut b = backend(Some(tmp.path()));
        b.base.offline = true;
        let flags = b.base_flags();
        assert_eq!(flags[0], "--home");
        assert_eq!(flags[1], tmp.path().as_os_str());
        assert_eq!(flags[2], "--offline");
    }
}
