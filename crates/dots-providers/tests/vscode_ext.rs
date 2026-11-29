//! The vscode-ext provider against a fake editor CLI (any OS): conformance, the batched read,
//! forks, pinned versions, case-insensitive ids and the `.vsix` hand-off.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use dots_providers::vscode_ext::VscodeExtProvider;
use dots_providers::{Cmd, Ctx, Op, OpKind, Output, Provider, Result, Runner, Spec};
use dots_testkit::{ConformanceFixture, RecordingRunner, conformance_test};

/// Several in-memory editors: `(editor, extension id)` -> version. Ids are stored as the
/// editor prints them (mixed case), looked up case-insensitively like the real CLI.
#[derive(Debug, Default)]
struct FakeEditors(Mutex<BTreeMap<(String, String), String>>);

impl FakeEditors {
    fn with(items: &[(&str, &str, &str)]) -> Self {
        FakeEditors(Mutex::new(
            items
                .iter()
                .map(|(e, i, v)| ((e.to_string(), i.to_string()), v.to_string()))
                .collect(),
        ))
    }
}

fn editor_of(cmd: &Cmd) -> String {
    cmd.program
        .file_stem()
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

impl Runner for FakeEditors {
    fn run(&self, cmd: &Cmd) -> Result<Output> {
        let editor = editor_of(cmd);
        let mut s = self.0.lock().unwrap();
        let a: Vec<&str> = cmd.args.iter().map(String::as_str).collect();
        match a.as_slice() {
            ["--list-extensions", "--show-versions"] => {
                let text: String = s
                    .iter()
                    .filter(|((e, _), _)| *e == editor)
                    .map(|((_, id), v)| format!("{id}@{v}\n"))
                    .collect();
                Ok(Output::ok(&text))
            }
            ["--install-extension", target, ..] => {
                let (id, v) = if target.ends_with(".vsix") {
                    let stem = Path::new(target).file_stem().unwrap().to_string_lossy();
                    (stem.into_owned(), "0.0.1".to_string())
                } else {
                    match target.split_once('@') {
                        Some((i, v)) => (i.to_string(), v.to_string()),
                        None => (target.to_string(), "9.9.9".to_string()),
                    }
                };
                s.retain(|(e, i), _| !(*e == editor && i.eq_ignore_ascii_case(&id)));
                s.insert((editor, id), v);
                Ok(Output::ok("Extension was successfully installed.\n"))
            }
            ["--uninstall-extension", id] => {
                s.retain(|(e, i), _| !(*e == editor && i.eq_ignore_ascii_case(id)));
                Ok(Output::ok("Extension was successfully uninstalled.\n"))
            }
            _ => Ok(Output::fail(2, "unexpected")),
        }
    }
}

/// An empty file standing in for the editor's CLI, where the provider looks for it.
fn fake_cli(home: &Path, name: &str) -> PathBuf {
    let file = if cfg!(windows) {
        format!("{name}.cmd")
    } else {
        name.to_string()
    };
    let p = home.join(".local/bin").join(file);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, "").unwrap();
    p
}

conformance_test!(vscode_ext_conforms, {
    let fx = ConformanceFixture::new("ms-python.python", "rust-lang.rust-analyzer")
        .exact_version("0.3.2000");
    let home = fx.sandbox_dir().join("home");
    fake_cli(&home, "code");
    let fake = FakeEditors::with(&[("code", "ms-python.python", "2024.1.1")]);
    let fx = fx.backend(Arc::new(fake));
    (VscodeExtProvider::for_ctx(&fx.ctx()), fx)
});

fn op(kind: OpKind, id: &str, version: Option<&str>) -> Op {
    Op {
        kind,
        spec: Spec::new(id),
        version: version.map(str::to_string),
    }
}

fn ctx_in(dir: &Path, recorder: Arc<RecordingRunner>) -> Ctx {
    let home = dir.join("home");
    let log_dir = dir.join("logs");
    std::fs::create_dir_all(&log_dir).unwrap();
    Ctx {
        runner: recorder,
        env: BTreeMap::from([("PATH".to_string(), String::new())]),
        home,
        cache_dir: dir.join("cache"),
        log_dir,
        ..Ctx::default()
    }
}

fn argv(p: &VscodeExtProvider, o: Op) -> Vec<String> {
    p.plan(&[o]).unwrap().remove(0).argv
}

#[test]
fn ten_packages_are_one_batched_read() {
    let dir = tempfile::tempdir().unwrap();
    fake_cli(&dir.path().join("home"), "code");
    let items: Vec<(&str, String, &str)> = (0..10)
        .map(|i| ("code", format!("pub.ext{i}"), "1.0.0"))
        .collect();
    let items: Vec<(&str, &str, &str)> =
        items.iter().map(|(e, i, v)| (*e, i.as_str(), *v)).collect();
    let rec = Arc::new(RecordingRunner::wrapping(Arc::new(FakeEditors::with(
        &items,
    ))));
    let ctx = ctx_in(dir.path(), rec.clone());
    let p = VscodeExtProvider::for_ctx(&ctx);
    let map = p.installed(&ctx).unwrap();
    assert_eq!(map.len(), 10);
    // Asking again (each package's evaluation) costs nothing more.
    p.installed(&ctx).unwrap();
    let lines = rec.lines();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].ends_with("--list-extensions --show-versions"),
        "{lines:?}"
    );
    assert!(lines[0].contains("code"), "{lines:?}");
}

#[test]
fn an_install_drops_the_read() {
    let dir = tempfile::tempdir().unwrap();
    fake_cli(&dir.path().join("home"), "code");
    let rec = Arc::new(RecordingRunner::wrapping(Arc::new(FakeEditors::default())));
    let ctx = ctx_in(dir.path(), rec.clone());
    let p = VscodeExtProvider::for_ctx(&ctx);
    assert!(p.installed(&ctx).unwrap().is_empty());
    let a = p.plan(&[op(OpKind::Install, "a.b", None)]).unwrap();
    p.exec(&ctx, &a[0]).unwrap();
    assert_eq!(p.installed(&ctx).unwrap()["a.b"].version, "9.9.9");
}

#[test]
fn fork_binary_shows_in_the_plan_and_reads_that_cli() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    fake_cli(&home, "cursor");
    fake_cli(&home, "code");
    let fake = FakeEditors::with(&[
        ("code", "a.one", "1.0.0"),
        ("cursor", "Pub.Two", "2.0.0"),
        ("cursor", "pub.three", "3.0.0"),
    ]);
    let rec = Arc::new(RecordingRunner::wrapping(Arc::new(fake)));
    let ctx = ctx_in(dir.path(), rec.clone());
    let p = VscodeExtProvider::for_bin(&ctx, "cursor");

    let spec = Spec::new("pub.four").opt("bin", "cursor");
    let install = Op {
        kind: OpKind::Install,
        spec,
        version: None,
    };
    let a = p.plan(&[install]).unwrap().remove(0);
    // (The real Cursor may be installed on the machine running this; either way it is cursor's.)
    assert_eq!(Path::new(&a.argv[0]).file_stem().unwrap(), "cursor");
    assert_eq!(a.argv[1], "--install-extension");
    // A spec naming a fork the instance is not for still plans that fork's own CLI.
    let other = VscodeExtProvider::new();
    let b = argv(
        &other,
        Op {
            kind: OpKind::Install,
            spec: Spec::new("pub.four").opt("bin", "codium"),
            version: None,
        },
    );
    assert_eq!(&b[..2], ["codium", "--install-extension"]);

    // The clones other packages get share the one read, of the fork's own extensions.
    let clone = p.clone();
    let m = p.installed(&ctx).unwrap();
    clone.installed(&ctx).unwrap();
    assert_eq!(m.keys().collect::<Vec<_>>(), ["pub.three", "pub.two"]);
    assert_eq!(rec.count(), 1, "{:?}", rec.lines());
    assert_eq!(editor_of(&rec.commands()[0]), "cursor");
}

#[test]
fn ids_are_case_insensitive() {
    let dir = tempfile::tempdir().unwrap();
    fake_cli(&dir.path().join("home"), "code");
    let rec = Arc::new(RecordingRunner::wrapping(Arc::new(FakeEditors::with(&[(
        "code",
        "GitHub.copilot",
        "1.2.3",
    )]))));
    let ctx = ctx_in(dir.path(), rec);
    let p = VscodeExtProvider::for_ctx(&ctx);
    assert_eq!(
        p.installed(&ctx).unwrap()["github.copilot"].version,
        "1.2.3"
    );
    assert_eq!(
        argv(&p, op(OpKind::Install, "GitHub.Copilot", None))[2],
        "github.copilot"
    );
}

#[test]
fn pinned_upgrade_and_remove_argv() {
    let p = VscodeExtProvider::new();
    assert_eq!(
        argv(&p, op(OpKind::Install, "ms-python.python", None)),
        ["code", "--install-extension", "ms-python.python"]
    );
    assert_eq!(
        argv(
            &p,
            op(OpKind::Install, "ms-python.python", Some("2024.1.1"))
        ),
        [
            "code",
            "--install-extension",
            "ms-python.python@2024.1.1",
            "--force"
        ]
    );
    assert_eq!(
        argv(&p, op(OpKind::Upgrade, "ms-python.python", None)),
        ["code", "--install-extension", "ms-python.python", "--force"]
    );
    assert_eq!(
        argv(&p, op(OpKind::Remove, "ms-python.python", None)),
        ["code", "--uninstall-extension", "ms-python.python"]
    );
    let e = p.plan(&[op(OpKind::Pin, "a.b", None)]).unwrap_err();
    assert!(e.to_string().contains("cannot pin"), "{e}");
}

#[test]
fn a_vsix_file_is_installed_by_path() {
    let dir = tempfile::tempdir().unwrap();
    fake_cli(&dir.path().join("home"), "code");
    let rec = Arc::new(RecordingRunner::wrapping(Arc::new(FakeEditors::default())));
    let ctx = ctx_in(dir.path(), rec.clone());
    let p = VscodeExtProvider::for_ctx(&ctx);
    // The seam `archive` calls with its downloaded asset.
    let vsix = dir.path().join("vadimcn.vscode-lldb.vsix");
    assert!(p.install_vsix(&ctx, &vsix).is_err(), "a missing file");
    std::fs::write(&vsix, "zip").unwrap();
    let out = p.install_vsix(&ctx, &vsix).unwrap();
    assert!(out.success);
    let c = rec.lines().pop().unwrap();
    assert!(c.contains("--install-extension"), "{c}");
    assert!(
        c.contains("vadimcn.vscode-lldb.vsix") && c.ends_with("--force"),
        "{c}"
    );

    // As a package option, relative to the package directory.
    let spec = Spec::new("codelldb")
        .opt("vsix", "dist/x.vsix")
        .opt("pkg_dir", "/repo/packages/codelldb");
    let a = p
        .plan(&[Op {
            kind: OpKind::Install,
            spec,
            version: None,
        }])
        .unwrap();
    assert_eq!(
        PathBuf::from(&a[0].argv[2]),
        Path::new("/repo/packages/codelldb/dist/x.vsix")
    );
}

#[test]
fn a_missing_editor_is_bootstrapped_and_has_no_extensions() {
    use dots_providers::Availability;
    let dir = tempfile::tempdir().unwrap();
    let rec = Arc::new(RecordingRunner::new());
    let ctx = ctx_in(dir.path(), rec.clone());
    let facts = dots_facts::Facts::default();
    let p = VscodeExtProvider::for_ctx(&ctx);
    assert_eq!(
        p.availability_in(&ctx, &facts),
        Availability::Bootstrap {
            pkg: "vscode".into()
        }
    );
    assert!(p.installed(&ctx).unwrap().is_empty());
    assert_eq!(rec.count(), 0);
}
