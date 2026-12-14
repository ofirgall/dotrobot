//! `dots web`: argument rules and the launcher (Bun check, running-instance record, exec).

mod common;

use std::process::Command;

use serde_json::Value;

fn dots(home: &std::path::Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_dots"))
        .arg("--home")
        .arg(home)
        .args(args)
        .env("HOME", home.join("sentinel"))
        .output()
        .unwrap()
}

#[test]
fn json_is_refused_with_one_usage_error_document() {
    let tmp = tempfile::tempdir().unwrap();
    let out = dots(tmp.path(), &["web", "--json"]);
    assert_eq!(out.status.code(), Some(64));
    let doc: Value = serde_json::from_slice(&out.stdout).expect("one JSON document");
    assert_eq!(doc["schema"], "dots/web@1");
    assert_eq!(doc["ok"], false);
    assert_eq!(doc["errors"][0]["code"], "usage-error");
}

#[test]
fn a_port_out_of_range_exits_64() {
    let tmp = tempfile::tempdir().unwrap();
    let out = dots(tmp.path(), &["web", "--port", "70000"]);
    assert_eq!(out.status.code(), Some(64));
    assert!(out.stdout.is_empty());
}

#[test]
fn help_lists_web_under_inspect_with_its_flags() {
    let tmp = tempfile::tempdir().unwrap();
    let out = dots(tmp.path(), &["--help"]);
    let text = String::from_utf8_lossy(&out.stdout);
    let inspect = text.split("Inspect:").nth(1).expect("an Inspect group");
    let inspect = inspect.split("\n\n").next().unwrap();
    assert!(inspect.contains("web"), "{text}");
    let out = dots(tmp.path(), &["web", "--help"]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("dots web [--port <n>] [--no-open]"), "{text}");
}

/// `dots web` with `PATH` set to `path` and the same sandboxed home.
fn web(home: &std::path::Path, path: &std::path::Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_dots"))
        .arg("--home")
        .arg(home)
        .arg("web")
        .args(args)
        .env("HOME", home.join("sentinel"))
        .env("PATH", path)
        .output()
        .unwrap()
}

fn stderr_of(out: &std::process::Output) -> String {
    let stderr = String::from_utf8_lossy(&out.stderr);
    stderr.to_string()
}

#[test]
fn bun_missing_is_reported_with_an_install_hint() {
    let tmp = tempfile::tempdir().unwrap();
    let empty = tempfile::tempdir().unwrap();
    let out = web(tmp.path(), empty.path(), &["--no-open"]);
    assert_eq!(out.status.code(), Some(1));
    let text = stderr_of(&out);
    assert!(text.contains("bun-missing"), "{text}");
    assert!(text.contains("https://bun.sh"), "{text}");
}

#[cfg(unix)]
mod launcher {
    use std::fs;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};

    use super::{stderr_of, web};

    /// A directory with a `bun` script: `--version` prints `version`; any other call writes its
    /// arguments (one per line) to `$FAKE_BUN_OUT/argv` and what it reads from fd 3 to
    /// `$FAKE_BUN_OUT/token`. The script's directory is the whole `PATH`, plus `/bin` and
    /// `/usr/bin` for `cat`.
    fn fake_bun(version: &str) -> (tempfile::TempDir, std::ffi::OsString) {
        let dir = tempfile::tempdir().unwrap();
        let script = format!(
            "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo {version}; exit 0; fi\n\
             for a in \"$@\"; do echo \"$a\"; done > \"$FAKE_BUN_OUT/argv\"\n\
             cat <&3 > \"$FAKE_BUN_OUT/token\"\nexit 0\n"
        );
        let bun = dir.path().join("bun");
        fs::write(&bun, script).unwrap();
        fs::set_permissions(&bun, fs::Permissions::from_mode(0o755)).unwrap();
        let path =
            std::env::join_paths([dir.path(), Path::new("/bin"), Path::new("/usr/bin")]).unwrap();
        (dir, path)
    }

    fn launch(
        home: &Path,
        path: &std::ffi::OsStr,
        out: &Path,
        args: &[&str],
    ) -> std::process::Output {
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_dots"));
        cmd.arg("--home")
            .arg(home)
            .arg("web")
            .args(args)
            .env("HOME", home.join("sentinel"))
            .env("PATH", path)
            .env("FAKE_BUN_OUT", out);
        cmd.output().unwrap()
    }

    /// Whether the bundle is embedded; tests that need it skip in a binary built without Bun.
    fn bundled(out: &std::process::Output) -> bool {
        let built = !String::from_utf8_lossy(&out.stderr).contains("web-not-built");
        if !built {
            eprintln!("skipped: this dots binary was built without the web bundle");
        }
        built
    }

    #[test]
    fn bun_too_old_names_the_found_and_the_required_version() {
        let tmp = tempfile::tempdir().unwrap();
        let (_bun, path) = fake_bun("1.1.0");
        let out = web(tmp.path(), Path::new(&path), &["--no-open"]);
        assert_eq!(out.status.code(), Some(1));
        let text = stderr_of(&out);
        assert!(text.contains("bun-too-old"), "{text}");
        assert!(text.contains("1.1.0") && text.contains("1.2"), "{text}");
    }

    #[cfg(debug_assertions)]
    #[test]
    fn web_not_built_is_reported_with_a_build_hint() {
        let tmp = tempfile::tempdir().unwrap();
        let (_bun, path) = fake_bun("1.4.0");
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_dots"))
            .arg("--home")
            .arg(tmp.path())
            .args(["web", "--no-open"])
            .env("HOME", tmp.path().join("sentinel"))
            .env("PATH", &path)
            .env("DOTS_WEB_TEST_NOT_BUILT", "1")
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1));
        let text = stderr_of(&out);
        assert!(text.contains("web-not-built"), "{text}");
        assert!(text.contains("Bun installed"), "{text}");
    }

    #[test]
    fn the_server_is_started_with_the_documented_argv_and_the_token_on_fd_3() {
        let tmp = tempfile::tempdir().unwrap();
        let out_dir = tempfile::tempdir().unwrap();
        let (_bun, path) = fake_bun("1.4.0");
        let machine = tmp.path().join("machine.toml");
        let out = launch(
            tmp.path(),
            &path,
            out_dir.path(),
            &[
                "--port",
                "4321",
                "--machine-config",
                machine.to_str().unwrap(),
                "--offline",
            ],
        );
        if !bundled(&out) {
            return;
        }
        assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
        let argv = fs::read_to_string(out_dir.path().join("argv")).unwrap();
        let argv: Vec<&str> = argv.lines().collect();
        assert!(argv[0].ends_with("/server.js"), "{argv:?}");
        let value = |flag: &str| {
            let at = argv
                .iter()
                .position(|a| *a == flag)
                .unwrap_or_else(|| panic!("{flag}"));
            argv[at + 1]
        };
        assert_eq!(value("--dots"), env!("CARGO_BIN_EXE_dots"));
        assert_eq!(value("--port"), "4321");
        assert_eq!(value("--version"), env!("CARGO_PKG_VERSION"));
        assert_eq!(value("--token-fd"), "3");
        assert!(value("--record").contains("/web/") && value("--record").ends_with(".json"));
        assert!(argv.contains(&"--open"), "{argv:?}");
        let tail = &argv[argv.iter().position(|a| *a == "--").unwrap() + 1..];
        assert_eq!(
            tail,
            [
                "--home",
                tmp.path().to_str().unwrap(),
                "--machine-config",
                machine.to_str().unwrap(),
                "--offline"
            ],
            "{argv:?}"
        );
        let token = fs::read_to_string(out_dir.path().join("token")).unwrap();
        assert_eq!(token.len(), 64, "{token:?}");
        assert!(
            token
                .bytes()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        );
        assert!(
            !argv.iter().any(|a| a.contains(&token)),
            "the token must stay off argv"
        );
    }

    #[test]
    fn no_open_and_a_default_port_shape_the_argv() {
        let tmp = tempfile::tempdir().unwrap();
        let out_dir = tempfile::tempdir().unwrap();
        let (_bun, path) = fake_bun("1.4.0");
        let out = launch(tmp.path(), &path, out_dir.path(), &["--no-open"]);
        if !bundled(&out) {
            return;
        }
        let argv = fs::read_to_string(out_dir.path().join("argv")).unwrap();
        let argv: Vec<&str> = argv.lines().collect();
        assert!(!argv.contains(&"--open"), "{argv:?}");
        let at = argv.iter().position(|a| *a == "--port").unwrap();
        assert_eq!(argv[at + 1], "0");
        let tail = &argv[argv.iter().position(|a| *a == "--").unwrap() + 1..];
        assert_eq!(tail, ["--home", tmp.path().to_str().unwrap()]);
    }

    /// A health endpoint on 127.0.0.1 that answers `GET /api/health` for `token` with `version`
    /// and refuses anything else with 401; collects the requests it saw.
    fn health_server(token: &str, version: &str) -> (u16, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&seen);
        let (token, version) = (token.to_string(), version.to_string());
        std::thread::spawn(move || {
            for mut conn in listener.incoming().flatten() {
                let mut buf = [0u8; 2048];
                let n = conn.read(&mut buf).unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]).to_string();
                let ok = request.starts_with("GET /api/health ")
                    && request.contains(&format!("Authorization: Bearer {token}"));
                log.lock().unwrap().push(request);
                let reply = if ok {
                    let body = format!("{{\"version\":\"{version}\",\"dots\":\"/x/dots\"}}");
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                } else {
                    "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        .to_string()
                };
                let _ = conn.write_all(reply.as_bytes());
            }
        });
        (port, seen)
    }

    /// Runs `dots web` once with the fake `bun` to learn where the record belongs, and returns
    /// that path.
    fn record_path(home: &Path, path: &std::ffi::OsStr) -> Option<PathBuf> {
        let out_dir = tempfile::tempdir().unwrap();
        let out = launch(home, path, out_dir.path(), &["--no-open"]);
        if !bundled(&out) {
            return None;
        }
        let argv = fs::read_to_string(out_dir.path().join("argv")).unwrap();
        let argv: Vec<&str> = argv.lines().collect();
        let at = argv.iter().position(|a| *a == "--record").unwrap();
        Some(PathBuf::from(argv[at + 1]))
    }

    fn write_record(path: &Path, pid: u32, port: u16, token: &str, version: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            path,
            format!(
                "{{\"pid\":{pid},\"port\":{port},\"token\":\"{token}\",\"version\":\"{version}\"}}"
            ),
        )
        .unwrap();
    }

    #[test]
    fn a_live_record_is_reused_instead_of_starting_a_server() {
        let tmp = tempfile::tempdir().unwrap();
        let (_bun, path) = fake_bun("1.4.0");
        let Some(record) = record_path(tmp.path(), &path) else {
            return;
        };
        let token = "ab".repeat(32);
        let (port, seen) = health_server(&token, env!("CARGO_PKG_VERSION"));
        write_record(
            &record,
            std::process::id(),
            port,
            &token,
            env!("CARGO_PKG_VERSION"),
        );
        let out_dir = tempfile::tempdir().unwrap();
        let out = launch(tmp.path(), &path, out_dir.path(), &["--no-open"]);
        assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains(&format!("http://127.0.0.1:{port}/#t={token}")),
            "{stderr}"
        );
        assert!(
            !out_dir.path().join("argv").exists(),
            "no server was started"
        );
        assert!(record.exists());
        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    #[test]
    fn a_record_for_another_version_is_replaced() {
        let tmp = tempfile::tempdir().unwrap();
        let (_bun, path) = fake_bun("1.4.0");
        let Some(record) = record_path(tmp.path(), &path) else {
            return;
        };
        let token = "cd".repeat(32);
        let (port, _seen) = health_server(&token, "0.0.1");
        write_record(&record, std::process::id(), port, &token, "0.0.1");
        let out_dir = tempfile::tempdir().unwrap();
        let out = launch(tmp.path(), &path, out_dir.path(), &["--no-open"]);
        assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
        assert!(
            out_dir.path().join("argv").exists(),
            "a new server was started"
        );
        assert!(!record.exists());
    }

    #[test]
    fn a_dead_pid_is_ignored_and_the_record_removed() {
        let tmp = tempfile::tempdir().unwrap();
        let (_bun, path) = fake_bun("1.4.0");
        let Some(record) = record_path(tmp.path(), &path) else {
            return;
        };
        let mut gone = std::process::Command::new("true").spawn().unwrap();
        gone.wait().unwrap();
        let token = "ef".repeat(32);
        // Something does answer on the port, so only the pid can mark the record stale.
        let (port, seen) = health_server(&token, env!("CARGO_PKG_VERSION"));
        write_record(&record, gone.id(), port, &token, env!("CARGO_PKG_VERSION"));
        let out_dir = tempfile::tempdir().unwrap();
        let out = launch(tmp.path(), &path, out_dir.path(), &["--no-open"]);
        assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
        assert!(
            out_dir.path().join("argv").exists(),
            "a new server was started"
        );
        assert!(!record.exists());
        assert!(seen.lock().unwrap().is_empty());
    }

    #[test]
    fn a_different_port_asked_for_starts_a_second_server_and_keeps_the_record() {
        let tmp = tempfile::tempdir().unwrap();
        let (_bun, path) = fake_bun("1.4.0");
        let Some(record) = record_path(tmp.path(), &path) else {
            return;
        };
        let token = "12".repeat(32);
        let (port, _seen) = health_server(&token, env!("CARGO_PKG_VERSION"));
        write_record(
            &record,
            std::process::id(),
            port,
            &token,
            env!("CARGO_PKG_VERSION"),
        );
        let other = if port == 4000 { "4001" } else { "4000" };
        let out_dir = tempfile::tempdir().unwrap();
        let out = launch(
            tmp.path(),
            &path,
            out_dir.path(),
            &["--no-open", "--port", other],
        );
        assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
        assert!(out_dir.path().join("argv").exists());
        assert!(record.exists());
    }
}
