//! `dots watch` through the real binary: a child process against an applied `--home` sandbox,
//! with link mtimes polled (file system events lag, FSEvents by up to about a second).
#![cfg(unix)]

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant, SystemTime};

use rustix::fs::{AtFlags, CWD, Timespec, Timestamps, utimensat};
use serde_json::Value;

/// How long to wait for something that should happen.
const PATIENCE: Duration = Duration::from_secs(10);
/// How long to wait to be sure that something does not happen.
const QUIET: Duration = Duration::from_millis(1500);

struct Sb {
    tmp: tempfile::TempDir,
    home: PathBuf,
    root: PathBuf,
    machine: PathBuf,
}

fn write(p: &Path, text: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

/// The `app` package: files `a` and `b` (poke on request), a poke folder and a plain link.
fn package(poke_a: bool, poke_b: bool) -> String {
    let p = |on: bool| if on { "poke = true\n" } else { "" };
    format!(
        "schema = 1\nname = \"app\"\n\
         [[files]]\nsrc = \"files/a.toml\"\ndst = \"{{home}}/.config/a.toml\"\n{}\
         [[files]]\nsrc = \"files/b.toml\"\ndst = \"{{home}}/.config/b.toml\"\n{}\
         [[files]]\nsrc = \"files/dir\"\ndst = \"{{home}}/.config/dir\"\npoke = true\n\
         [[files]]\nsrc = \"files/plain.toml\"\ndst = \"{{home}}/.config/plain.toml\"\n",
        p(poke_a),
        p(poke_b)
    )
}

fn sandbox(poke_a: bool, poke_b: bool) -> Sb {
    sandbox_with(
        &package(poke_a, poke_b),
        &["a.toml", "b.toml", "plain.toml", "dir/themes/dark.toml"],
    )
}

fn sandbox_with(package_toml: &str, files: &[&str]) -> Sb {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("repo");
    write(&root.join("dots.toml"), "schema = 1\nname = \"t\"\n");
    write(&root.join("packages/app/package.toml"), package_toml);
    for f in files {
        write(&root.join("packages/app/files").join(f), "v0\n");
    }
    write(
        &root.join("bundles/all.toml"),
        "schema = 1\npackages = [\"app\"]\n",
    );
    let home = tmp.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let machine = tmp.path().join("machine.toml");
    write(
        &machine,
        &format!(
            "schema = 1\nroot = {:?}\nbundles = [\"all\"]\n",
            root.display().to_string()
        ),
    );
    // `apply` enables the built-in watcher service: keep it off the real service managers.
    let tools = tmp.path().join("tools");
    for (name, body) in [
        (
            "launchctl",
            // the watcher always reads as loaded and running, so plans converge
            "#!/bin/sh\nif [ \"$1\" = print ]; then printf 'gui/501 = {\\n\\tservices = {\\n\\t\\t   620      0 \\tdev.dots.watch\\n\\t}\\n}\\n'; fi\nexit 0\n",
        ),
        (
            "systemctl",
            "#!/bin/sh\nif [ \"$2\" = show ]; then printf 'Id=dots-watch.service\\nLoadState=loaded\\nActiveState=active\\nUnitFileState=enabled\\n'; fi\nexit 0\n",
        ),
    ] {
        write(&tools.join(name), body);
        std::fs::set_permissions(
            tools.join(name),
            std::os::unix::fs::PermissionsExt::from_mode(0o755),
        )
        .unwrap();
    }
    Sb {
        tmp,
        home,
        root,
        machine,
    }
}

impl Sb {
    fn cmd(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_dots"));
        c.env_clear()
            .envs(dots_testkit::system_env())
            .env("PATH", dots_testkit::system_path())
            .env("SHELL", "/bin/zsh")
            .env("DOTS_PROVIDERS", "script")
            .env("DOTS_SYSTEM_TOOLS", self.tmp.path().join("tools"))
            .env("HOME", self.tmp.path().join("sentinel"))
            .current_dir(self.tmp.path())
            .arg("--home")
            .arg(&self.home)
            .arg("--machine-config")
            .arg(&self.machine)
            .args(args)
            .stdin(Stdio::null());
        c
    }

    /// Run a command to completion: exit code and stdout.
    fn run(&self, args: &[&str]) -> (i32, String) {
        let o = self.cmd(args).output().unwrap();
        (
            o.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&o.stdout).into_owned(),
        )
    }

    fn apply(&self) {
        let (code, out) = self.run(&["apply", "--yes"]);
        assert_eq!(code, 0, "{out}");
    }

    fn set_poke(&self, a: bool, b: bool) {
        write(&self.root.join("packages/app/package.toml"), &package(a, b));
    }

    fn src(&self, rel: &str) -> PathBuf {
        self.root.join("packages/app/files").join(rel)
    }

    fn link(&self, name: &str) -> PathBuf {
        self.home.join(".config").join(name)
    }

    fn watch(&self) -> Watcher {
        let mut child = self.cmd(&["watch"]).stderr(Stdio::piped()).spawn().unwrap();
        let (tx, lines) = mpsc::channel();
        let err = child.stderr.take().unwrap();
        std::thread::spawn(move || {
            for l in BufReader::new(err).lines().map_while(Result::ok) {
                if tx.send(l).is_err() {
                    break;
                }
            }
        });
        Watcher {
            child,
            lines,
            seen: Vec::new(),
        }
    }
}

/// A running `dots watch`, killed when dropped, with the lines it printed to stderr.
struct Watcher {
    child: Child,
    lines: Receiver<String>,
    seen: Vec<String>,
}

impl Watcher {
    /// Wait for a stderr line containing `needle`.
    fn wait_for(&mut self, needle: &str) {
        let end = Instant::now() + PATIENCE;
        while Instant::now() < end {
            if let Ok(l) = self.lines.recv_timeout(Duration::from_millis(50)) {
                let hit = l.contains(needle);
                self.seen.push(l);
                if hit {
                    return;
                }
            }
        }
        panic!("no `{needle}` on stderr, saw: {:#?}", self.seen);
    }

    /// Take what is on stderr so far.
    fn drain(&mut self) {
        while let Ok(l) = self.lines.try_recv() {
            self.seen.push(l);
        }
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn mtime(link: &Path) -> SystemTime {
    std::fs::symlink_metadata(link).unwrap().modified().unwrap()
}

/// Move the link's own times to the year 2001, so that a bump is plain to see.
fn age(link: &Path) -> SystemTime {
    let ts = Timespec {
        tv_sec: 1_000_000_000,
        tv_nsec: 0,
    };
    utimensat(
        CWD,
        link,
        &Timestamps {
            last_access: ts,
            last_modification: ts,
        },
        AtFlags::SYMLINK_NOFOLLOW,
    )
    .unwrap();
    mtime(link)
}

/// Edit `src` (again, until the watcher is up and has seen it) and wait for `link` to be poked.
fn edit_until_poked(src: &Path, link: &Path, old: SystemTime) {
    let end = Instant::now() + PATIENCE;
    let mut n = 0;
    while Instant::now() < end {
        n += 1;
        write(src, &format!("edit {n}\n"));
        let round = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < round {
            if mtime(link) > old {
                return;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }
    panic!(
        "{} was not poked after editing {}",
        link.display(),
        src.display()
    );
}

/// Whether `link` stays as it was for the quiet period.
fn stays_still(link: &Path, old: SystemTime) -> bool {
    let end = Instant::now() + QUIET;
    while Instant::now() < end {
        if mtime(link) > old {
            return false;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    true
}

fn targets(links: &[&Path]) -> Vec<PathBuf> {
    links
        .iter()
        .map(|l| std::fs::read_link(l).unwrap())
        .collect()
}

#[test]
fn an_edit_pokes_poke_links_only_and_leaves_them_clean() {
    let b = sandbox(true, false);
    b.apply();
    let (a, dir, plain) = (b.link("a.toml"), b.link("dir"), b.link("plain.toml"));
    let before = targets(&[&a, &dir, &plain]);
    let (old_a, old_dir, old_plain) = (age(&a), age(&dir), age(&plain));
    let mut w = b.watch();
    w.wait_for("watching 2 links");

    // (a) a file entry
    edit_until_poked(&b.src("a.toml"), &a, old_a);
    // (b) a file inside a linked folder pokes the folder link
    edit_until_poked(&b.src("dir/themes/dark.toml"), &dir, old_dir);
    // (c) the plain link's source changes too, and the link is untouched
    write(&b.src("plain.toml"), "changed\n");
    assert!(stays_still(&plain, old_plain));

    assert_eq!(before, targets(&[&a, &dir, &plain]));
    // the links' own steps converge; a second apply settles anything else (the service)
    b.apply();
    assert_eq!(b.run(&["plan", "--check"]).0, 0);
    assert_eq!(b.run(&["verify"]).0, 0);
    w.drain();
    assert!(
        w.seen.iter().any(|l| l.contains("poked 1 link")),
        "{:#?}",
        w.seen
    );
}

#[test]
fn removing_a_poke_entry_stops_it_and_adding_one_starts_it_without_a_restart() {
    let b = sandbox(true, true);
    b.apply();
    let (a, bb) = (b.link("a.toml"), b.link("b.toml"));
    let (old_a, old_b) = (age(&a), age(&bb));
    let mut w = b.watch();
    w.wait_for("watching 3 links");

    // (d) `a` loses its poke; `b` is the control that proves the watcher is live
    b.set_poke(false, true);
    b.apply();
    w.wait_for("watching 2 links");
    write(&b.src("a.toml"), "edit after removal\n");
    edit_until_poked(&b.src("b.toml"), &bb, old_b);
    assert!(stays_still(&a, old_a), "a removed poke entry was poked");

    // (e) `a` gets it back
    b.set_poke(true, true);
    b.apply();
    w.wait_for("watching 3 links");
    edit_until_poked(&b.src("a.toml"), &a, old_a);
}

#[test]
fn editor_temp_files_and_git_internals_poke_nothing() {
    let b = sandbox(true, true);
    b.apply();
    let (a, bb, dir) = (b.link("a.toml"), b.link("b.toml"), b.link("dir"));
    let (old_a, old_b, old_dir) = (age(&a), age(&bb), age(&dir));
    let mut w = b.watch();
    w.wait_for("watching 3 links");

    // (f) ignored writes next to a file source and inside a folder source ...
    write(&b.src(".a.toml.swp"), "swap\n");
    write(&b.src("a.toml~"), "backup\n");
    write(&b.src("dir/themes/.dark.toml.swp"), "swap\n");
    write(&b.src("dir/.git/index"), "git\n");
    // ... while a real edit elsewhere proves that the watcher is live
    edit_until_poked(&b.src("b.toml"), &bb, old_b);
    assert!(stays_still(&a, old_a), "a swap file poked a file link");
    assert!(
        stays_still(&dir, old_dir),
        "a swap or git file poked a folder link"
    );
}

#[test]
fn a_link_replaced_by_a_file_is_left_alone_and_sigterm_exits_zero() {
    let b = sandbox(true, true);
    b.apply();
    let (a, bb) = (b.link("a.toml"), b.link("b.toml"));
    let old_b = age(&bb);
    let mut w = b.watch();
    w.wait_for("watching 3 links");

    std::fs::remove_file(&a).unwrap();
    std::fs::write(&a, "mine\n").unwrap();
    let old_a = mtime(&a);
    write(&b.src("a.toml"), "edit\n");
    edit_until_poked(&b.src("b.toml"), &bb, old_b);
    assert_eq!(mtime(&a), old_a);
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "mine\n");
    assert!(std::fs::symlink_metadata(&a).unwrap().is_file());

    let status = Command::new("kill")
        .args(["-TERM", &w.child.id().to_string()])
        .status()
        .unwrap();
    assert!(status.success());
    let end = Instant::now() + PATIENCE;
    loop {
        if let Some(s) = w.child.try_wait().unwrap() {
            assert_eq!(s.code(), Some(0));
            break;
        }
        assert!(Instant::now() < end, "dots watch did not stop on SIGTERM");
        std::thread::sleep(Duration::from_millis(25));
    }
}

#[test]
fn a_poke_source_deleted_and_recreated_is_watched_again() {
    let b = sandbox(true, false);
    b.apply();
    let dir = b.link("dir");
    let old_dir = age(&dir);
    let mut w = b.watch();
    w.wait_for("watching 2 links");

    // the whole source folder goes away, and comes back later
    std::fs::remove_dir_all(b.src("dir")).unwrap();
    std::thread::sleep(Duration::from_millis(800));
    write(&b.src("dir/themes/dark.toml"), "back\n");
    // no ledger change happens: the watcher finds the folder again by itself
    edit_until_poked(&b.src("dir/themes/dark.toml"), &dir, old_dir);
}

/// Two poke links that live inside each other's sources, through plain folder links: poking one
/// is a change in the other's source, and must not start a loop.
#[test]
fn poking_a_link_inside_a_watched_source_does_not_loop() {
    let pkg = "schema = 1\nname = \"app\"\n\
         [[files]]\nsrc = \"files/dx\"\ndst = \"{home}/.x\"\n\
         [[files]]\nsrc = \"files/dy\"\ndst = \"{home}/.y\"\n\
         [[files]]\nsrc = \"files/dx\"\ndst = \"{home}/.y/a\"\npoke = true\n\
         [[files]]\nsrc = \"files/dy\"\ndst = \"{home}/.x/b\"\npoke = true\n";
    let b = sandbox_with(pkg, &["dx/f", "dy/f"]);
    let (code, out) = b.run(&["apply", "--yes"]);
    assert_eq!(code, 0, "{out}");
    let mut w = b.watch();
    w.wait_for("watching 2 links");

    write(&b.src("dx/f"), "edit\n");
    std::thread::sleep(Duration::from_millis(2500));
    w.drain();
    let batches = w.seen.iter().filter(|l| l.contains("poked ")).count();
    assert!(
        (1..=3).contains(&batches),
        "expected a bounded number of pokes, saw {batches}: {:#?}",
        w.seen
    );
}

fn schema() -> Value {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../schemas/dots-watch.schema.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn list_json_validates_and_json_without_list_is_a_usage_error() {
    let b = sandbox(true, false);
    b.apply();

    // (g)
    let (code, out) = b.run(&["watch", "--list", "--json"]);
    assert_eq!(code, 0, "{out}");
    let doc: Value = serde_json::from_str(&out).unwrap();
    let validator = jsonschema::validator_for(&schema()).unwrap();
    if let Err(e) = validator.validate(&doc) {
        panic!("{doc} violates the schema: {e}");
    }
    assert_eq!(doc["schema"], "dots/watch@1");
    let entries = doc["data"]["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 2, "{doc}");
    let a = entries
        .iter()
        .find(|e| e["dst"].as_str().unwrap().ends_with("/.config/a.toml"))
        .unwrap();
    assert_eq!(a["exists"], true);
    let want = std::fs::canonicalize(b.src("a.toml")).unwrap();
    assert_eq!(a["src"].as_str().unwrap(), want.to_str().unwrap());
    assert!(
        !out.contains("plain.toml"),
        "a plain link is not in the set: {out}"
    );

    let (code, human) = b.run(&["watch", "--list"]);
    assert_eq!(code, 0);
    assert!(human.contains("a.toml"), "{human}");

    let (code, out) = b.run(&["watch", "--json"]);
    assert_eq!(code, 64, "{out}");
    let doc: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(doc["errors"][0]["code"], "usage-error");
}
