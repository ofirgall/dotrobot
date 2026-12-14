//! `dots web`: the local browser interface.
//!
//! The launcher: checks Bun and the embedded bundle, reuses a running server when the record in
//! `<state>/web/` points at a live one, otherwise unpacks the bundle and runs
//! `bun <dir>/server.js` with a fresh token (design D2/D3). The server side lives in `web/server/`.

use std::fs;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use dots_core::{Diagnostic, Dirs, Env, ExitCode, Report};
use serde_json::Value;

use crate::app::Context;
use crate::web_bundle;

/// The oldest Bun that has HTML imports and `Bun.serve` routes.
const BUN_MIN: (u64, u64) = (1, 2);

/// Written last into an unpacked directory; a directory without it is a half-written one.
const MARKER: &str = ".unpacked";

fn usage_error(detail: &str, hint: &str) -> Report {
    let mut d = Diagnostic::from_code(
        "usage-error",
        &[("detail", detail), ("help", "dots web --help")],
    );
    d.hint = hint.to_string();
    Report::failure("web", ExitCode::Usage, vec![d])
}

fn failure(code: &str, args: &[(&str, &str)]) -> Report {
    Report::failure(
        "web",
        ExitCode::Error,
        vec![Diagnostic::from_code(code, args)],
    )
}

/// `dots web` reached through dispatch (from inside the view, or a test): never starts a server.
pub fn refusal(_ctx: &Context) -> Report {
    usage_error(
        "`dots web` cannot be started from here.",
        "Run `dots status` for the same overview as text.",
    )
}

/// `dots web [--port <n>] [--no-open]`: returns the exit code (only on Windows or on failure
/// does it return after starting a server; on Unix a started server replaces this process).
pub fn run(ctx: &Context, port: Option<u16>, no_open: bool, env: &dyn Env) -> i32 {
    match launch(ctx, port, no_open, env) {
        Ok(code) => code,
        Err(report) => dots_ui::emit(&report, &ctx.opts, env, &ctx.dirs),
    }
}

fn launch(
    ctx: &Context,
    port: Option<u16>,
    no_open: bool,
    env: &dyn Env,
) -> Result<i32, Box<Report>> {
    if ctx.opts.json {
        return Err(Box::new(usage_error(
            "`dots web` is interactive and has no JSON output.",
            "Run `dots status --json` for the data the page shows.",
        )));
    }
    check_bun()?;
    if !bundle_built() {
        return Err(Box::new(failure("web-not-built", &[])));
    }
    let key = crate::tui::snapshot_key(ctx, env);
    let record = record_path(&ctx.dirs, key.scope());
    if let Some(url) = running_instance(&record, port) {
        eprintln!("dots web: {url}");
        if !no_open {
            open_browser(&url);
        }
        return Ok(0);
    }
    let dir = unpack(
        web_bundle::ARCHIVE,
        &ctx.dirs.data.join("web"),
        env!("CARGO_PKG_VERSION"),
        web_bundle::HASH,
    )
    .map_err(|e| Box::new(failure("web-start-failed", &[("detail", &e.to_string())])))?;
    let token = new_token().map_err(|e| {
        failure(
            "web-start-failed",
            &[("detail", &format!("no random token: {e}"))],
        )
    })?;
    let mut cmd = Command::new("bun");
    cmd.arg(dir.join("server.js"))
        .arg("--dots")
        .arg(std::env::current_exe().map_err(|e| {
            failure(
                "web-start-failed",
                &[("detail", &format!("cannot find this executable: {e}"))],
            )
        })?)
        .args(["--port", &port.unwrap_or(0).to_string()])
        .arg("--record")
        .arg(&record)
        .args(["--version", env!("CARGO_PKG_VERSION")]);
    #[cfg(unix)]
    cmd.args(["--token-fd", "3"]);
    #[cfg(not(unix))]
    cmd.args(["--token-env", TOKEN_ENV]);
    if !no_open {
        cmd.arg("--open");
    }
    // `[web]` from ui.toml: the server never reads the file itself. Problems are warnings and
    // the defaults stay (the lenient parser keeps every valid key).
    let (ui_cfg, problems) = dots_ui::load_config(&ctx.dirs);
    for d in &problems {
        eprintln!("warning: {}", d.message);
    }
    cmd.args([
        "--edit-default",
        match ui_cfg.web.edit {
            dots_ui::WebEditMode::Here => "here",
            dots_ui::WebEditMode::External => "external",
        },
    ]);
    if let Some(editor) = &ui_cfg.web.editor {
        cmd.arg("--editor").arg(editor);
    }
    cmd.arg("--");
    if let Some(home) = &ctx.opts.home {
        cmd.arg("--home").arg(home);
    }
    if let Some(machine) = &ctx.opts.machine_config {
        cmd.arg("--machine-config").arg(machine);
    }
    if ctx.opts.offline {
        cmd.arg("--offline");
    }
    start(cmd, &token)
        .map_err(|e| Box::new(failure("web-start-failed", &[("detail", &e.to_string())])))
}

/// Whether this binary carries the web app. Debug builds can pretend it does not
/// (`DOTS_WEB_TEST_NOT_BUILT`), so tests can reach `web-not-built` in a binary that has it.
fn bundle_built() -> bool {
    if cfg!(debug_assertions) && std::env::var_os("DOTS_WEB_TEST_NOT_BUILT").is_some() {
        return false;
    }
    web_bundle::BUILT
}

// --- Bun ---------------------------------------------------------------------------------------

fn check_bun() -> Result<(), Box<Report>> {
    let out = match Command::new("bun").arg("--version").output() {
        Ok(out) if out.status.success() => out,
        _ => return Err(Box::new(failure("bun-missing", &[]))),
    };
    let found = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if bun_is_recent(&found) {
        return Ok(());
    }
    Err(Box::new(failure(
        "bun-too-old",
        &[("found", &found), ("required", "1.2")],
    )))
}

/// Whether a `bun --version` text names at least [`BUN_MIN`].
fn bun_is_recent(version: &str) -> bool {
    let mut nums = version
        .split(['.', '-', '+'])
        .map(|part| part.parse::<u64>().ok());
    match (nums.next().flatten(), nums.next().flatten()) {
        (Some(major), Some(minor)) => (major, minor) >= BUN_MIN,
        _ => false,
    }
}

// --- Unpacking ---------------------------------------------------------------------------------

/// Unpacks `archive` (format in `build.rs`) to `<root>/<version>-<hash>/` and returns that path.
/// A directory that already holds the marker is reused as is. Files are written to a temporary
/// directory that is renamed into place, so a concurrent launch never sees half an app. Other
/// unpacked versions in `root` are removed afterwards.
fn unpack(archive: &[u8], root: &Path, version: &str, hash: &str) -> std::io::Result<PathBuf> {
    let name = format!("{version}-{hash}");
    let dir = root.join(&name);
    if !dir.join(MARKER).is_file() {
        fs::create_dir_all(root)?;
        if dir.exists() {
            fs::remove_dir_all(&dir)?;
        }
        let tmp = root.join(format!(".tmp-{}-{}", std::process::id(), name));
        let _ = fs::remove_dir_all(&tmp);
        let written = write_files(archive, &tmp).and_then(|()| fs::write(tmp.join(MARKER), b""));
        let placed = written.and_then(|()| fs::rename(&tmp, &dir));
        if let Err(e) = placed {
            let _ = fs::remove_dir_all(&tmp);
            // Another launch finished the same directory first.
            if !dir.join(MARKER).is_file() {
                return Err(e);
            }
        }
    }
    for entry in fs::read_dir(root)?.flatten() {
        let other = entry.file_name();
        let other = other.to_string_lossy();
        if other != name && !other.starts_with(".tmp-") && entry.path().is_dir() {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
    Ok(dir)
}

/// Writes every file of `archive` under `dest`.
fn write_files(archive: &[u8], dest: &Path) -> std::io::Result<()> {
    fn bad(what: &str) -> std::io::Error {
        std::io::Error::new(std::io::ErrorKind::InvalidData, what.to_string())
    }
    fn take<'a>(rest: &mut &'a [u8], n: usize) -> std::io::Result<&'a [u8]> {
        if rest.len() < n {
            return Err(bad("the embedded web bundle is truncated"));
        }
        let (head, tail) = rest.split_at(n);
        *rest = tail;
        Ok(head)
    }
    let mut rest = archive;
    if rest.is_empty() {
        return Err(bad("the embedded web bundle is empty"));
    }
    fs::create_dir_all(dest)?;
    while !rest.is_empty() {
        let len = u32::from_le_bytes(take(&mut rest, 4)?.try_into().expect("4 bytes")) as usize;
        let path = std::str::from_utf8(take(&mut rest, len)?)
            .map_err(|_| bad("a path in the web bundle is not UTF-8"))?;
        let size = u64::from_le_bytes(take(&mut rest, 8)?.try_into().expect("8 bytes"));
        let size = usize::try_from(size).map_err(|_| bad("the embedded web bundle is corrupt"))?;
        let content = take(&mut rest, size)?;
        let target = safe_join(dest, path).ok_or_else(|| bad("unsafe path in the web bundle"))?;
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(target, content)?;
    }
    Ok(())
}

/// `base/<rel>` for a `/`-separated relative path made only of plain names; `None` for anything
/// that could leave `base` (`..`, absolute paths, drive prefixes, backslashes).
fn safe_join(base: &Path, rel: &str) -> Option<PathBuf> {
    if rel.is_empty() || rel.contains(['\\', ':']) {
        return None;
    }
    let mut out = base.to_path_buf();
    for part in rel.split('/') {
        if !matches!(
            Path::new(part).components().collect::<Vec<_>>().as_slice(),
            [Component::Normal(_)]
        ) {
            return None;
        }
        out.push(part);
    }
    Some(out)
}

// --- Running instance --------------------------------------------------------------------------

/// `<state>/web/<scope>.json`.
fn record_path(dirs: &Dirs, scope: u64) -> PathBuf {
    dirs.state.join("web").join(format!("{scope:016x}.json"))
}

/// The address of the server the record at `path` describes, when it is alive and this version.
/// A dead or foreign record is deleted, except when `--port` asks for a different port than the
/// live server's (that one is left running and a second server starts).
fn running_instance(path: &Path, want_port: Option<u16>) -> Option<String> {
    let doc: Value = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    let (pid, port, token, version) = (
        doc["pid"].as_i64().and_then(|p| i32::try_from(p).ok()),
        doc["port"].as_u64().and_then(|p| u16::try_from(p).ok()),
        doc["token"].as_str(),
        doc["version"].as_str(),
    );
    let (Some(pid), Some(port), Some(token), Some(version)) = (pid, port, token, version) else {
        let _ = fs::remove_file(path);
        return None;
    };
    if want_port.is_some_and(|p| p != port) && pid_alive(pid) {
        return None;
    }
    if pid_alive(pid)
        && version == env!("CARGO_PKG_VERSION")
        && health_version(port, token).as_deref() == Some(version)
    {
        return Some(format!("http://127.0.0.1:{port}/#t={token}"));
    }
    let _ = fs::remove_file(path);
    None
}

#[cfg(unix)]
fn pid_alive(pid: i32) -> bool {
    use rustix::io::Errno;
    let Some(pid) = rustix::process::Pid::from_raw(pid) else {
        return false;
    };
    match rustix::process::test_kill_process(pid) {
        Ok(()) => true,
        Err(e) => e == Errno::PERM,
    }
}

/// Without a cheap liveness check, the health request decides.
#[cfg(not(unix))]
fn pid_alive(_pid: i32) -> bool {
    true
}

/// The `version` the server on `port` reports for `GET /api/health`, or `None` when nothing
/// answers there or the token is refused.
fn health_version(port: u16, token: &str) -> Option<String> {
    let timeout = Duration::from_millis(500);
    let mut stream =
        TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), timeout).ok()?;
    stream.set_read_timeout(Some(timeout)).ok()?;
    stream.set_write_timeout(Some(timeout)).ok()?;
    // One write, so the request does not reach the server in pieces.
    let request = format!(
        "GET /api/health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).ok()?;
    let mut raw = Vec::new();
    // A timeout after a partial answer still leaves what was read.
    let _ = stream.read_to_end(&mut raw);
    let text = String::from_utf8_lossy(&raw);
    if !text.starts_with("HTTP/1.1 200") && !text.starts_with("HTTP/1.0 200") {
        return None;
    }
    // The body may be chunked; the JSON object is what lies between the outermost braces.
    let body = &text[text.find('{')?..=text.rfind('}')?];
    let doc: Value = serde_json::from_str(body).ok()?;
    doc["version"].as_str().map(str::to_string)
}

/// Opens `url` in the default browser; when that fails the printed address is all there is.
fn open_browser(url: &str) {
    let mut cmd = if cfg!(target_os = "macos") {
        Command::new("open")
    } else if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.args(["/c", "start", ""]);
        c
    } else {
        Command::new("xdg-open")
    };
    let _ = cmd
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

// --- Token and start ---------------------------------------------------------------------------

/// 256 random bits from the OS, as 64 lowercase hex digits.
fn new_token() -> Result<String, getrandom::Error> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// The environment variable that carries the token where fd 3 cannot (Windows).
#[cfg(not(unix))]
const TOKEN_ENV: &str = "DOTS_WEB_TOKEN";

/// Replaces this process with the server. The token goes through a pipe that becomes fd 3, so it
/// never shows in the process list. Returns only when starting failed.
#[cfg(unix)]
#[allow(unsafe_code)]
fn start(mut cmd: Command, token: &str) -> std::io::Result<i32> {
    use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd};
    use std::os::unix::process::CommandExt;

    use rustix::io::dup2;
    use rustix::io::{FdFlags, fcntl_setfd};
    use rustix::pipe::pipe;

    let (read, write) = pipe()?;
    fcntl_setfd(&read, FdFlags::CLOEXEC)?;
    // The token is far smaller than a pipe buffer, so this cannot block.
    let mut write = fs::File::from(write);
    write.write_all(token.as_bytes())?;
    drop(write);
    let read_raw = read.as_raw_fd();
    // SAFETY: only async-signal-safe calls (dup2, fcntl) run between fork and exec.
    unsafe {
        cmd.pre_exec(move || {
            if read_raw == 3 {
                // Already fd 3: it only has to survive exec.
                fcntl_setfd(std::os::fd::BorrowedFd::borrow_raw(3), FdFlags::empty())?;
            } else {
                // dup2 clears close-on-exec on the new descriptor.
                let mut target = OwnedFd::from_raw_fd(3);
                let copied = dup2(std::os::fd::BorrowedFd::borrow_raw(read_raw), &mut target);
                let _ = target.into_raw_fd();
                copied?;
            }
            Ok(())
        });
    }
    let err = cmd.exec();
    drop(read);
    Err(err)
}

/// Runs the server as a child with the token in its environment and returns its exit code.
#[cfg(not(unix))]
fn start(mut cmd: Command, token: &str) -> std::io::Result<i32> {
    let status = cmd.env(TOKEN_ENV, token).status()?;
    Ok(status.code().unwrap_or(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn archive(files: &[(&str, &str)]) -> Vec<u8> {
        let mut out = Vec::new();
        for (path, content) in files {
            out.extend_from_slice(&(path.len() as u32).to_le_bytes());
            out.extend_from_slice(path.as_bytes());
            out.extend_from_slice(&(content.len() as u64).to_le_bytes());
            out.extend_from_slice(content.as_bytes());
        }
        out
    }

    #[test]
    fn unpacking_twice_leaves_the_directory_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let a = archive(&[("server.js", "1"), ("assets/app.js", "2")]);
        let dir = unpack(&a, tmp.path(), "1.0.0", "abc").unwrap();
        assert_eq!(dir, tmp.path().join("1.0.0-abc"));
        assert_eq!(fs::read_to_string(dir.join("assets/app.js")).unwrap(), "2");
        // A file added since would be gone had the second call unpacked again.
        fs::write(dir.join("extra"), "x").unwrap();
        assert_eq!(unpack(&a, tmp.path(), "1.0.0", "abc").unwrap(), dir);
        assert!(dir.join("extra").is_file());
    }

    #[test]
    fn a_half_written_directory_is_replaced() {
        let tmp = tempfile::tempdir().unwrap();
        let half = tmp.path().join("1.0.0-abc");
        fs::create_dir_all(&half).unwrap();
        fs::write(half.join("stale"), "x").unwrap();
        let dir = unpack(&archive(&[("server.js", "1")]), tmp.path(), "1.0.0", "abc").unwrap();
        assert!(dir.join("server.js").is_file() && dir.join(MARKER).is_file());
        assert!(!dir.join("stale").exists());
    }

    #[test]
    fn older_unpacked_versions_are_removed() {
        let tmp = tempfile::tempdir().unwrap();
        let a = archive(&[("server.js", "1")]);
        let old = unpack(&a, tmp.path(), "1.0.0", "old").unwrap();
        let new = unpack(&a, tmp.path(), "1.1.0", "new").unwrap();
        assert!(!old.exists() && new.is_dir());
    }

    #[test]
    fn paths_that_leave_the_directory_are_refused() {
        let tmp = tempfile::tempdir().unwrap();
        for bad in [
            "../evil",
            "a/../../evil",
            "/etc/passwd",
            "a//b",
            "",
            "C:/x",
            "a\\b",
        ] {
            let err = unpack(&archive(&[(bad, "x")]), tmp.path(), "1.0.0", "abc").unwrap_err();
            assert_eq!(err.kind(), std::io::ErrorKind::InvalidData, "{bad}");
            assert!(!tmp.path().join("1.0.0-abc").exists(), "{bad}");
        }
        assert!(!tmp.path().parent().unwrap().join("evil").exists());
    }

    #[test]
    fn a_truncated_archive_is_an_error() {
        let tmp = tempfile::tempdir().unwrap();
        let mut a = archive(&[("server.js", "hello")]);
        a.truncate(a.len() - 2);
        assert!(unpack(&a, tmp.path(), "1.0.0", "abc").is_err());
        assert!(unpack(&[], tmp.path(), "1.0.0", "abc").is_err());
    }

    #[test]
    fn bun_versions() {
        for ok in ["1.2.0", "1.4.0", "2.0.1", "1.3.0+abcdef"] {
            assert!(bun_is_recent(ok), "{ok}");
        }
        for old in ["1.1.0", "1.1.45", "0.9.0", "", "canary"] {
            assert!(!bun_is_recent(old), "{old}");
        }
    }

    #[test]
    fn tokens_are_64_hex_digits_and_differ() {
        let (a, b) = (new_token().unwrap(), new_token().unwrap());
        assert_eq!(a.len(), 64);
        assert!(a.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')));
        assert_ne!(a, b);
    }
}
