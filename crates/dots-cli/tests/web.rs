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

    /// Writes `<home>/.config/dots/ui.toml`, where `--home <home>` makes dots look for it.
    fn write_ui_toml(home: &Path, text: &str) {
        let dir = home.join(".config/dots");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("ui.toml"), text).unwrap();
    }

    fn flag_value<'a>(argv: &[&'a str], flag: &str) -> Option<&'a str> {
        argv.iter().position(|a| *a == flag).map(|at| argv[at + 1])
    }

    #[test]
    fn edit_default_is_passed_and_editor_only_when_set() {
        let tmp = tempfile::tempdir().unwrap();
        let out_dir = tempfile::tempdir().unwrap();
        let (_bun, path) = fake_bun("1.4.0");
        let out = launch(tmp.path(), &path, out_dir.path(), &["--no-open"]);
        if !bundled(&out) {
            return;
        }
        let argv = fs::read_to_string(out_dir.path().join("argv")).unwrap();
        let argv: Vec<&str> = argv.lines().collect();
        assert_eq!(flag_value(&argv, "--edit-default"), Some("here"));
        assert!(!argv.contains(&"--editor"), "{argv:?}");
    }

    #[test]
    fn the_web_table_of_ui_toml_reaches_the_server_before_the_separator() {
        let tmp = tempfile::tempdir().unwrap();
        let out_dir = tempfile::tempdir().unwrap();
        let (_bun, path) = fake_bun("1.4.0");
        write_ui_toml(
            tmp.path(),
            "[web]\nedit = \"external\"\neditor = \"code --wait\"\n",
        );
        let out = launch(tmp.path(), &path, out_dir.path(), &["--no-open"]);
        if !bundled(&out) {
            return;
        }
        let argv = fs::read_to_string(out_dir.path().join("argv")).unwrap();
        let argv: Vec<&str> = argv.lines().collect();
        assert_eq!(flag_value(&argv, "--edit-default"), Some("external"));
        assert_eq!(flag_value(&argv, "--editor"), Some("code --wait"));
        let sep = argv.iter().position(|a| *a == "--").unwrap();
        assert!(argv.iter().position(|a| *a == "--editor").unwrap() < sep);
        assert!(argv.iter().position(|a| *a == "--edit-default").unwrap() < sep);
    }

    #[test]
    fn an_invalid_web_value_warns_with_file_and_line_and_keeps_the_default() {
        let tmp = tempfile::tempdir().unwrap();
        let out_dir = tempfile::tempdir().unwrap();
        let (_bun, path) = fake_bun("1.4.0");
        write_ui_toml(tmp.path(), "[web]\nedit = \"vim\"\n");
        let out = launch(tmp.path(), &path, out_dir.path(), &["--no-open"]);
        if !bundled(&out) {
            return;
        }
        assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
        let text = stderr_of(&out);
        assert!(text.contains("ui.toml:2"), "{text}");
        let argv = fs::read_to_string(out_dir.path().join("argv")).unwrap();
        let argv: Vec<&str> = argv.lines().collect();
        assert_eq!(flag_value(&argv, "--edit-default"), Some("here"));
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
                // Read up to the end of the headers, however the request is split.
                let mut raw = Vec::new();
                let mut buf = [0u8; 2048];
                while !raw.windows(4).any(|w| w == b"\r\n\r\n") {
                    match conn.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => raw.extend_from_slice(&buf[..n]),
                    }
                }
                let request = String::from_utf8_lossy(&raw).to_string();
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

/// The real thing: the embedded bundle run by the real `bun`. Skips (with a note) when `bun` is
/// not on PATH or this binary was built without the bundle.
#[cfg(unix)]
mod smoke {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpStream;
    use std::path::Path;
    use std::process::{Child, Command, Stdio};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use serde_json::{Value, json};

    /// Kills the server if the test fails before it is stopped.
    struct Server(Child);

    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// One HTTP/1.1 request to 127.0.0.1:`port`; returns the status code and the body.
    fn http(port: u16, method: &str, path: &str, token: Option<&str>, body: &str) -> (u16, Value) {
        let mut conn = TcpStream::connect(("127.0.0.1", port)).unwrap();
        conn.set_read_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        conn.set_write_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        let auth = token.map_or(String::new(), |t| format!("Authorization: Bearer {t}\r\n"));
        write!(
            conn,
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        let mut raw = String::new();
        conn.read_to_string(&mut raw).unwrap();
        let status = raw.split(' ').nth(1).unwrap().parse().unwrap();
        let body = raw.split("\r\n\r\n").nth(1).unwrap_or("");
        (status, serde_json::from_str(body).unwrap_or(Value::Null))
    }

    /// A repo with one script package, so `status --all` has something to report.
    fn fixture(tmp: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
        let root = tmp.join("repo");
        let put = |rel: &str, text: &str| {
            let p = root.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        put("dots.toml", "schema = 1\nname = \"t\"\n");
        put(
            "packages/demo/package.toml",
            "schema = 1\nname = \"demo\"\n[providers.script]\ncheck = \"test -f $HOME/demo.installed\"\n\
             version = \"echo 1.0.0\"\nlatest = \"echo 1.0.0\"\ninstall = \"touch $HOME/demo.installed\"\n",
        );
        put("bundles/all.toml", "schema = 1\npackages = [\"demo\"]\n");
        let home = tmp.join("home");
        std::fs::create_dir_all(&home).unwrap();
        let machine = tmp.join("machine.toml");
        std::fs::write(
            &machine,
            format!(
                "schema = 1\nroot = {:?}\nbundles = [\"all\"]\n",
                root.display().to_string()
            ),
        )
        .unwrap();
        (home, machine)
    }

    #[test]
    fn serves_health_and_status_behind_the_token_and_stops_cleanly_on_sigint() {
        if Command::new("bun").arg("--version").output().is_err() {
            eprintln!("skipped: bun is not on PATH");
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let (home, machine) = fixture(tmp.path());
        let child = Command::new(env!("CARGO_BIN_EXE_dots"))
            .arg("--home")
            .arg(&home)
            .arg("--machine-config")
            .arg(&machine)
            .args(["web", "--no-open"])
            .env("HOME", tmp.path().join("sentinel"))
            .env("DOTS_PROVIDERS", "script")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut server = Server(child);

        // Stderr lines arrive over a channel so a silent server cannot hang the test.
        let stderr = server.0.stderr.take().unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                let _ = tx.send(line);
            }
        });
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut seen = Vec::new();
        let address = loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match rx.recv_timeout(left) {
                Ok(line) if line.starts_with("dots web: http://") => break line,
                Ok(line) => seen.push(line),
                Err(_) => {
                    let text = seen.join("\n");
                    if text.contains("web-not-built") {
                        eprintln!("skipped: this dots binary was built without the web bundle");
                        return;
                    }
                    panic!("no address line from dots web:\n{text}");
                }
            }
        };
        let url = address.strip_prefix("dots web: http://127.0.0.1:").unwrap();
        let (port, token) = url.split_once("/#t=").expect("address with a token");
        let port: u16 = port.parse().unwrap();
        assert_eq!(token.len(), 64, "{address}");

        let (status, health) = http(port, "GET", "/api/health", Some(token), "");
        assert_eq!(status, 200);
        assert_eq!(health["version"], env!("CARGO_PKG_VERSION"));

        let query = json!({"argv": ["status", "--all"]}).to_string();
        let (status, answer) = http(port, "POST", "/api/query", Some(token), &query);
        assert_eq!(status, 200, "{answer}");
        assert_eq!(answer["key"], "status\u{0}--all");
        assert!(answer["stale"].is_boolean(), "{answer}");
        assert!(answer["fetchedAt"].is_number(), "{answer}");
        assert!(answer["exit"].is_number(), "{answer}");
        assert_eq!(answer["report"]["schema"], "dots/status@1", "{answer}");
        assert!(
            answer["report"]["data"].to_string().contains("demo"),
            "{answer}"
        );

        let (status, _) = http(port, "GET", "/api/health", None, "");
        assert_eq!(status, 401);
        let (status, _) = http(port, "POST", "/api/query", None, &query);
        assert_eq!(status, 401);

        let pid = server.0.id().to_string();
        assert!(
            Command::new("kill")
                .args(["-INT", &pid])
                .status()
                .unwrap()
                .success()
        );
        let deadline = Instant::now() + Duration::from_secs(10);
        let code = loop {
            if let Some(status) = server.0.try_wait().unwrap() {
                break status.code();
            }
            assert!(Instant::now() < deadline, "no exit within 10s of SIGINT");
            std::thread::sleep(Duration::from_millis(50));
        };
        assert_eq!(code, Some(0));
    }
}
