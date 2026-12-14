//! sudo's askpass helper: the hidden mode of the `dots` binary that shows a password dialog
//! when a run needs root and has no terminal.
//!
//! This is not a command. dots sets `SUDO_ASKPASS=<this binary>` and `DOTS_ASKPASS=1` (plus
//! `DOTS_ASKPASS_MESSAGE`) on the `sudo -A -v` child only, and `main` enters [`run`] before
//! anything else when it sees `DOTS_ASKPASS=1`. The mode never returns to normal startup.
//!
//! The password never enters this process: the dialog program's stdout is this process's
//! stdout (which is sudo's pipe), its stdin is null and its stderr is discarded. Nothing else
//! is written to stdout or stderr, and the exit status is the dialog's (cancel is non-zero
//! with empty stdout, which sudo treats as a refused password).
//!
//! The message is always a separate argv element of the dialog program, never part of a
//! script or a shell command line.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use dots_core::Env;
use dots_engine::AskpassHelper;

/// Environment variable that switches the binary into helper mode.
const MODE_VAR: &str = "DOTS_ASKPASS";
/// Environment variable carrying the dialog text.
const MESSAGE_VAR: &str = "DOTS_ASKPASS_MESSAGE";
const DEFAULT_MESSAGE: &str = "dots needs your administrator password to continue.";

/// Which dialog program, which decides the argv shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Osascript,
    Zenity,
    Kdialog,
    SshAskpass,
}

/// Linux dialog programs in order of preference: a bare name is looked up on `PATH`, an
/// absolute path is checked as is.
const LINUX_DIALOGS: &[(&str, Kind)] = &[
    ("zenity", Kind::Zenity),
    ("kdialog", Kind::Kdialog),
    ("ssh-askpass", Kind::SshAskpass),
    ("ksshaskpass", Kind::SshAskpass),
    ("/usr/lib/ssh/ssh-askpass", Kind::SshAskpass),
    ("/usr/libexec/openssh/ssh-askpass", Kind::SshAskpass),
];

const OSASCRIPT: &str = "/usr/bin/osascript";

/// A program and its arguments, ready to spawn.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Dialog {
    program: PathBuf,
    args: Vec<OsString>,
}

/// The platform this runs on, as far as the dialog and session checks care.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Platform {
    Mac,
    Linux,
    Other,
}

impl Platform {
    const fn current() -> Self {
        if cfg!(target_os = "macos") {
            Platform::Mac
        } else if cfg!(target_os = "linux") {
            Platform::Linux
        } else {
            Platform::Other
        }
    }
}

/// Whether this process was started as sudo's askpass helper.
pub fn requested() -> bool {
    std::env::var_os(MODE_VAR).is_some_and(|v| v == "1")
}

/// Makes sure no child dots starts (a package manager, a hook, a `check`) can inherit the
/// helper variables. The one deliberate exception, the `sudo -A -v` child, gets them added
/// explicitly by the engine.
///
/// The workspace forbids `unsafe`, and `std::env::remove_var` is `unsafe` in edition 2024, so
/// instead of editing this process's environment the process replaces itself (`exec`, same
/// arguments and stdio) with the variables removed. That only happens when one of them is
/// set, which dots never does for a normal run, so it costs nothing otherwise. Runs first in
/// `main`, before any thread exists.
pub fn scrub_env() {
    let set = [MODE_VAR, MESSAGE_VAR]
        .iter()
        .any(|v| std::env::var_os(v).is_some());
    if !set {
        return;
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        if let Ok(exe) = std::env::current_exe() {
            let mut cmd = Command::new(exe);
            let mut args = std::env::args_os();
            if let Some(a0) = args.next() {
                cmd.arg0(a0);
            }
            cmd.args(args).env_remove(MODE_VAR).env_remove(MESSAGE_VAR);
            // `exec` only returns on failure; carry on in that case (the variables stay set).
            let _ = cmd.exec();
        }
    }
}

/// Helper mode. Never returns: exits with the dialog's status.
pub fn run() -> ! {
    let message = message(std::env::var(MESSAGE_VAR).ok(), std::env::args().nth(1));
    let code = match select(Platform::current(), &message, &find_program) {
        // The helper's stdout IS sudo's pipe: the dialog writes the answer straight into it.
        Some(d) => execute(&d, Stdio::inherit()),
        None => 1,
    };
    std::process::exit(code);
}

/// The dialog text: `DOTS_ASKPASS_MESSAGE`, else sudo's own prompt (`argv[1]`), else a default.
fn message(var: Option<String>, prompt: Option<String>) -> String {
    var.filter(|m| !m.is_empty())
        .or_else(|| prompt.filter(|m| !m.is_empty()))
        .unwrap_or_else(|| DEFAULT_MESSAGE.to_string())
}

/// The arguments of a dialog program of this kind. `msg` is its own element and is never
/// interpolated into a script.
fn dialog_args(kind: Kind, msg: &str) -> Vec<OsString> {
    let a = |s: &str| OsString::from(s);
    match kind {
        // `on run argv` makes the message a script argument, so no quote or backslash in it can
        // reach the AppleScript source. `--` stops option parsing, so a message starting with
        // `-` is still an argument.
        Kind::Osascript => vec![
            a("-e"),
            a("on run argv"),
            a("-e"),
            a(
                "text returned of (display dialog (item 1 of argv) default answer \"\" with hidden answer with title \"dots\" with icon caution)",
            ),
            a("-e"),
            a("end run"),
            a("--"),
            a(msg),
        ],
        // `zenity --password` has no text argument; the title says who is asking.
        Kind::Zenity => vec![a("--password"), a("--title"), a("dots")],
        Kind::Kdialog => vec![a("--title"), a("dots"), a("--password"), a(msg)],
        Kind::SshAskpass => vec![a(msg)],
    }
}

/// The dialog to use on this platform. `find` resolves a program name (bare name: `PATH`;
/// absolute path: itself when it is an executable file). Pure so tests can inject a lookup.
fn select(platform: Platform, msg: &str, find: &dyn Fn(&str) -> Option<PathBuf>) -> Option<Dialog> {
    // Debug builds only (tests, development): `DOTS_TEST_ASKPASS_DIALOG` names a fake dialog
    // program, invoked with the argv of the platform's first real dialog. Release builds have
    // no such override on purpose: an environment variable that swaps the program the password
    // is typed into would let anything controlling the environment capture it (same reasoning
    // as `sudo_program()` in reconcile.rs).
    #[cfg(debug_assertions)]
    if let Some(p) = std::env::var_os("DOTS_TEST_ASKPASS_DIALOG").filter(|p| !p.is_empty()) {
        let kind = if platform == Platform::Mac {
            Kind::Osascript
        } else {
            Kind::Zenity
        };
        return Some(Dialog {
            program: p.into(),
            args: dialog_args(kind, msg),
        });
    }
    match platform {
        Platform::Mac => Some(Dialog {
            program: OSASCRIPT.into(),
            args: dialog_args(Kind::Osascript, msg),
        }),
        Platform::Linux => LINUX_DIALOGS.iter().find_map(|(name, kind)| {
            find(name).map(|program| Dialog {
                program,
                args: dialog_args(*kind, msg),
            })
        }),
        Platform::Other => None,
    }
}

/// Whether some Linux dialog program exists.
fn linux_dialog_available(find: &dyn Fn(&str) -> Option<PathBuf>) -> bool {
    select(Platform::Linux, "", find).is_some()
}

/// Runs the dialog with its stdout as given (stdin null, stderr discarded) and returns the exit
/// code to use: the dialog's own, or 1 when it cannot start or dies from a signal.
fn execute(d: &Dialog, stdout: Stdio) -> i32 {
    let status = Command::new(&d.program)
        .args(&d.args)
        .env_remove(MODE_VAR)
        .env_remove(MESSAGE_VAR)
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(Stdio::null())
        .status();
    match status {
        Ok(s) => s.code().filter(|c| *c != 0 || s.success()).unwrap_or(1),
        Err(_) => 1,
    }
}

/// Resolves a program: an absolute path must be an executable file, a bare name is searched on
/// `PATH`.
fn find_program(name: &str) -> Option<PathBuf> {
    if name.contains('/') {
        return is_executable(Path::new(name)).then(|| PathBuf::from(name));
    }
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|d| d.join(name))
        .find(|p| is_executable(p))
}

fn is_executable(p: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        p.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        p.is_file()
    }
}

/// The askpass helper a run without a terminal can use, if any: the user's own `SUDO_ASKPASS`,
/// else dots' own helper when there is a desktop session and a dialog program.
pub fn probe() -> Option<AskpassHelper> {
    probe_with(
        Platform::current(),
        &dots_core::ProcessEnv,
        &managername,
        &|| std::env::current_exe().ok(),
        &find_program,
    )
}

fn probe_with(
    platform: Platform,
    env: &dyn Env,
    managername: &dyn Fn() -> Option<String>,
    current_exe: &dyn Fn() -> Option<PathBuf>,
    find: &dyn Fn(&str) -> Option<PathBuf>,
) -> Option<AskpassHelper> {
    if let Some(p) = env.get_str("SUDO_ASKPASS") {
        return Some(AskpassHelper {
            program: p.into(),
            dots_helper: false,
        });
    }
    let session = match platform {
        // The macOS login session that can show a dialog is the Aqua one (not SSH or a
        // daemon's background session). osascript always exists.
        Platform::Mac => managername().is_some_and(|m| m.trim() == "Aqua"),
        Platform::Linux => {
            (env.get_str("DISPLAY").is_some() || env.get_str("WAYLAND_DISPLAY").is_some())
                && linux_dialog_available(find)
        }
        Platform::Other => false,
    };
    if !session {
        return None;
    }
    Some(AskpassHelper {
        program: current_exe()?,
        dots_helper: true,
    })
}

/// `launchctl managername`: the name of the launchd session this process runs in.
fn managername() -> Option<String> {
    // Debug builds with a fake sudo (every CLI test) never see the machine's real desktop
    // session, so a test run on a Mac cannot lead to a real dialog.
    #[cfg(debug_assertions)]
    if std::env::var_os("DOTS_TEST_SUDO").is_some_and(|v| !v.is_empty()) {
        return None;
    }
    let out = Command::new("/bin/launchctl")
        .arg("managername")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use dots_core::MapEnv;
    use std::os::unix::fs::PermissionsExt;

    /// A fake dialog script: logs each argv element on its own line to `<dir>/argv`, then runs
    /// `body`.
    fn fake(dir: &Path, name: &str, body: &str) -> PathBuf {
        let p = dir.join(name);
        let script = format!(
            "#!/bin/sh\nfor a in \"$@\"; do printf '%s\\n' \"$a\" >> \"{}/argv\"; done\n{body}\n",
            dir.display()
        );
        std::fs::write(&p, script).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    fn run_to_file(d: &Dialog, dir: &Path) -> (i32, String) {
        let out = dir.join("out");
        let f = std::fs::File::create(&out).unwrap();
        let code = execute(d, Stdio::from(f));
        (code, std::fs::read_to_string(out).unwrap())
    }

    fn dialog(program: PathBuf, msg: &str) -> Dialog {
        Dialog {
            program,
            args: dialog_args(Kind::SshAskpass, msg),
        }
    }

    #[test]
    fn the_answer_goes_to_stdout_and_the_exit_code_is_zero() {
        let t = tempfile::tempdir().unwrap();
        let p = fake(t.path(), "d", "echo hunter2");
        let (code, out) = run_to_file(&dialog(p, "m"), t.path());
        assert_eq!((code, out.as_str()), (0, "hunter2\n"));
    }

    #[test]
    fn cancel_exits_non_zero_with_empty_stdout() {
        let t = tempfile::tempdir().unwrap();
        let p = fake(t.path(), "d", "exit 3");
        let (code, out) = run_to_file(&dialog(p, "m"), t.path());
        assert_eq!((code, out.as_str()), (3, ""));
    }

    #[test]
    fn a_dialog_that_cannot_start_or_dies_of_a_signal_exits_one() {
        let t = tempfile::tempdir().unwrap();
        let (code, _) = run_to_file(&dialog(t.path().join("missing"), "m"), t.path());
        assert_eq!(code, 1);
        let p = fake(t.path(), "k", "kill -9 $$");
        let (code, out) = run_to_file(&dialog(p, "m"), t.path());
        assert_eq!((code, out.as_str()), (1, ""));
    }

    #[test]
    fn the_message_reaches_the_dialog_verbatim_as_one_argv_element() {
        let t = tempfile::tempdir().unwrap();
        let p = fake(t.path(), "d", "echo x");
        let msg = r#"apt "install" it's \n \" $(touch pwned) `id` ; -rf"#;
        run_to_file(&dialog(p.clone(), msg), t.path());
        assert_eq!(
            std::fs::read_to_string(t.path().join("argv")).unwrap(),
            format!("{msg}\n")
        );
        assert!(!t.path().join("pwned").exists());
        // kdialog's shape: the message is the element after --password.
        let k = Dialog {
            program: p,
            args: dialog_args(Kind::Kdialog, msg),
        };
        assert_eq!(k.args.last().unwrap(), msg);
    }

    #[test]
    fn the_osascript_message_is_an_argument_never_script_source() {
        let msg = "evil\" & (do shell script \"id\") & \"";
        let args = dialog_args(Kind::Osascript, msg);
        let (last, script) = args.split_last().unwrap();
        assert_eq!(last, msg);
        assert_eq!(args[args.len() - 2], "--");
        assert!(script.iter().all(|a| !a.to_string_lossy().contains("evil")));
        assert_eq!(args[0], "-e");
        assert_eq!(args[1], "on run argv");
        assert!(args[3].to_string_lossy().contains("hidden answer"));
    }

    #[test]
    fn the_message_comes_from_the_variable_then_the_prompt_then_a_default() {
        let s = |x: &str| Some(x.to_string());
        assert_eq!(message(s("a"), s("b")), "a");
        assert_eq!(message(s(""), s("b")), "b");
        assert_eq!(message(None, s("b")), "b");
        assert_eq!(message(None, None), DEFAULT_MESSAGE);
    }

    #[test]
    fn linux_prefers_zenity_then_kdialog_then_the_ssh_askpass_family() {
        let have = |names: &'static [&'static str]| {
            move |n: &str| {
                names
                    .contains(&n)
                    .then(|| PathBuf::from(format!("/found/{n}")))
            }
        };
        let pick = |names: &'static [&'static str]| {
            select(Platform::Linux, "m", &have(names)).map(|d| d.program)
        };
        let all = &[
            "zenity",
            "kdialog",
            "ssh-askpass",
            "ksshaskpass",
            "/usr/lib/ssh/ssh-askpass",
            "/usr/libexec/openssh/ssh-askpass",
        ];
        assert_eq!(pick(all), Some("/found/zenity".into()));
        assert_eq!(pick(&all[1..]), Some("/found/kdialog".into()));
        assert_eq!(pick(&all[2..]), Some("/found/ssh-askpass".into()));
        assert_eq!(pick(&all[3..]), Some("/found/ksshaskpass".into()));
        assert_eq!(
            pick(&all[4..]),
            Some("/found//usr/lib/ssh/ssh-askpass".into())
        );
        assert_eq!(
            pick(&all[5..]),
            Some("/found//usr/libexec/openssh/ssh-askpass".into())
        );
        assert_eq!(pick(&[]), None);
        // The chosen program's argv matches its kind.
        let d = select(Platform::Linux, "m", &have(&all[1..])).unwrap();
        assert_eq!(d.args, dialog_args(Kind::Kdialog, "m"));
    }

    #[test]
    fn find_program_searches_path_and_checks_absolute_paths() {
        let t = tempfile::tempdir().unwrap();
        let p = fake(t.path(), "mydialog", "true");
        assert_eq!(find_program(p.to_str().unwrap()), Some(p));
        std::fs::write(t.path().join("plain"), "x").unwrap();
        assert_eq!(find_program(t.path().join("plain").to_str().unwrap()), None);
        assert_eq!(find_program("definitely-not-a-program-xyz"), None);
    }

    fn probe_in(
        platform: Platform,
        env: MapEnv,
        aqua: bool,
        dialogs: bool,
    ) -> Option<AskpassHelper> {
        probe_with(
            platform,
            &env,
            &|| Some(if aqua { "Aqua\n" } else { "Background\n" }.into()),
            &|| Some("/bin/dots".into()),
            &|n| (dialogs && n == "zenity").then(|| PathBuf::from("/usr/bin/zenity")),
        )
    }

    fn mine() -> Option<AskpassHelper> {
        Some(AskpassHelper {
            program: "/bin/dots".into(),
            dots_helper: true,
        })
    }

    #[test]
    fn the_users_sudo_askpass_wins_on_every_platform() {
        let env = || MapEnv::new().with("SUDO_ASKPASS", "/home/u/askpass");
        let theirs = Some(AskpassHelper {
            program: "/home/u/askpass".into(),
            dots_helper: false,
        });
        for p in [Platform::Mac, Platform::Linux, Platform::Other] {
            assert_eq!(probe_in(p, env(), false, false), theirs);
        }
        // An empty value is unset.
        assert_eq!(
            probe_in(
                Platform::Other,
                MapEnv::new().with("SUDO_ASKPASS", ""),
                true,
                true
            ),
            None
        );
    }

    #[test]
    fn macos_needs_the_aqua_session() {
        assert_eq!(probe_in(Platform::Mac, MapEnv::new(), true, false), mine());
        assert_eq!(probe_in(Platform::Mac, MapEnv::new(), false, false), None);
    }

    #[test]
    fn linux_needs_a_display_and_a_dialog_program() {
        let x = || MapEnv::new().with("DISPLAY", ":0");
        let wl = || MapEnv::new().with("WAYLAND_DISPLAY", "wayland-0");
        assert_eq!(probe_in(Platform::Linux, x(), false, true), mine());
        assert_eq!(probe_in(Platform::Linux, wl(), false, true), mine());
        assert_eq!(probe_in(Platform::Linux, x(), false, false), None);
        assert_eq!(probe_in(Platform::Linux, MapEnv::new(), false, true), None);
        assert_eq!(
            probe_in(Platform::Linux, x().with("DISPLAY", ""), false, true),
            None
        );
    }

    #[test]
    fn other_platforms_have_no_helper() {
        let env = MapEnv::new().with("DISPLAY", ":0");
        assert_eq!(probe_in(Platform::Other, env, true, true), None);
    }

    #[test]
    fn help_and_completions_do_not_mention_askpass() {
        use clap::CommandFactory;
        let mut cmd = crate::cli::Cli::command();
        cmd.build();
        let mut all = cmd.clone().render_long_help().to_string();
        fn walk(c: &clap::Command, out: &mut String) {
            for s in c.get_subcommands() {
                out.push_str(s.get_name());
                out.push_str(&s.clone().render_long_help().to_string());
                walk(s, out);
            }
        }
        walk(&cmd, &mut all);
        for s in [
            crate::cli::Shell::Bash,
            crate::cli::Shell::Zsh,
            crate::cli::Shell::Fish,
            crate::cli::Shell::Pwsh,
        ] {
            all.push_str(crate::completions::script(s));
        }
        assert!(!all.to_lowercase().contains("askpass"));
    }
}
