//! The npm provider against a fake `npm` (any OS).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use dots_providers::npm::NpmProvider;
use dots_providers::{Cmd, Ctx, Installed, Op, OpKind, Output, Provider, Result, Runner, Spec};
use dots_testkit::{ConformanceFixture, RecordingRunner, conformance_test};

/// A tiny in-memory npm: `ls`, `outdated`, `view`, `install -g a@v b`, `uninstall -g`.
#[derive(Debug, Default)]
struct FakeNpm(Mutex<BTreeMap<String, String>>);

impl Runner for FakeNpm {
    fn run(&self, cmd: &Cmd) -> Result<Output> {
        let mut s = self.0.lock().unwrap();
        let a: Vec<&str> = cmd.args.iter().map(String::as_str).collect();
        // Every command runs against the managed prefix.
        assert!(
            cmd.env
                .get("NPM_CONFIG_PREFIX")
                .is_some_and(|p| p.ends_with(".npm-packages")),
            "{:?}",
            cmd.env.get("NPM_CONFIG_PREFIX")
        );
        match a[..] {
            ["ls", "-g", "--json", "--depth=0"] => {
                let deps: Vec<String> = s
                    .iter()
                    .map(|(n, v)| format!("\"{n}\":{{\"version\":\"{v}\"}}"))
                    .collect();
                Ok(Output::ok(&format!(
                    "{{\"dependencies\":{{{}}}}}",
                    deps.join(",")
                )))
            }
            // Exits 1 when something is outdated, with the JSON on stdout.
            ["outdated", "-g", "--json"] => {
                let mut o = Output::fail(1, "");
                o.stdout =
                    r#"{"present":{"current":"1.0.0","wanted":"1.0.0","latest":"1.5.0"}}"#.into();
                Ok(o)
            }
            ["view", _, "version"] => Ok(Output::ok("9.9.9\n")),
            ["install", "-g", ..] => {
                for t in &a[3 - 1..] {
                    let (n, v) = match t[1..].split_once('@') {
                        Some((n, v)) => (format!("{}{n}", &t[..1]), v.to_string()),
                        None => (t.to_string(), "9.9.9".to_string()),
                    };
                    s.insert(n, if v == "latest" { "9.9.9".into() } else { v });
                }
                Ok(Output::ok("added\n"))
            }
            ["uninstall", "-g", ..] => {
                for t in &a[2..] {
                    s.remove(*t);
                }
                Ok(Output::ok("removed\n"))
            }
            _ => Ok(Output::fail(2, "unexpected")),
        }
    }
}

conformance_test!(npm_conforms, {
    let fake = FakeNpm::default();
    fake.0
        .lock()
        .unwrap()
        .insert("present".into(), "1.0.0".into());
    let fx = ConformanceFixture::new("present", "absent")
        .exact_version("2.0.0")
        .backend(Arc::new(fake));
    let bin = fx.sandbox_dir().join("home/.local/bin/npm");
    std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
    std::fs::write(&bin, "").unwrap();
    (NpmProvider::for_ctx(&fx.ctx()), fx)
});

fn op(kind: OpKind, name: &str, version: Option<&str>) -> Op {
    Op {
        kind,
        spec: Spec::new(name),
        version: version.map(str::to_string),
    }
}

#[test]
fn installs_are_one_batched_call_with_versions() {
    let p = NpmProvider::with_bin("/n/npm");
    let a = p
        .plan(&[
            op(OpKind::Install, "typescript", Some("5.4.5")),
            op(OpKind::Install, "@scope/tool", None),
            op(OpKind::Upgrade, "prettier", None),
            op(OpKind::Upgrade, "eslint", Some("9.0.0")),
            op(OpKind::Remove, "old", None),
        ])
        .unwrap();
    assert_eq!(a.len(), 3, "install, upgrade and remove batches: {a:?}");
    assert_eq!(
        a[0].argv,
        ["/n/npm", "install", "-g", "typescript@5.4.5", "@scope/tool"]
    );
    // An upgrade with no version moves to latest instead of keeping the installed one.
    assert_eq!(
        a[1].argv,
        ["/n/npm", "install", "-g", "prettier@latest", "eslint@9.0.0"]
    );
    assert_eq!(a[2].argv, ["/n/npm", "uninstall", "-g", "old"]);
    assert!(a.iter().all(|x| !x.needs_root));
    assert!(p.plan(&[op(OpKind::Pin, "x", None)]).is_err());
}

#[test]
fn latest_is_one_outdated_call_then_view_for_the_rest() {
    let rec = Arc::new(RecordingRunner::wrapping(Arc::new(FakeNpm::default())));
    let tmp = tempfile::tempdir().unwrap();
    let ctx = Ctx {
        runner: rec.clone(),
        home: tmp.path().into(),
        ..Ctx::default()
    };
    let bin = tmp.path().join("npm");
    std::fs::write(&bin, "").unwrap();
    let p = NpmProvider::with_bin(&bin);
    let m = p
        .latest(&ctx, &[Spec::new("present"), Spec::new("other")])
        .unwrap();
    assert_eq!(m["present"].version, "1.5.0");
    assert_eq!(m["other"].version, "9.9.9");
    let lines = rec.lines();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].contains("outdated -g --json") && lines[1].contains("view other version"));
    rec.clear();
    let offline = Ctx {
        offline: true,
        ..ctx
    };
    assert!(
        p.latest(&offline, &[Spec::new("present")])
            .unwrap()
            .is_empty()
    );
    assert_eq!(rec.count(), 0);
}

#[test]
fn bins_come_from_package_json_in_the_managed_prefix() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let dir = if cfg!(windows) {
        home.join(".npm-packages/node_modules/typescript")
    } else {
        home.join(".npm-packages/lib/node_modules/typescript")
    };
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("package.json"),
        r#"{"bin":{"tsc":"b/tsc","tsserver":"b/s"}}"#,
    )
    .unwrap();
    let rec = Arc::new(RecordingRunner::new());
    let ctx = Ctx {
        runner: rec.clone(),
        home,
        ..Ctx::default()
    };
    let installed = BTreeMap::from([(
        "typescript".to_string(),
        Installed {
            version: "5".into(),
            pinned: false,
            source: None,
        },
    )]);
    let bins = NpmProvider::with_bin("/n/npm")
        .bins(&ctx, &installed)
        .unwrap();
    assert_eq!(
        bins.iter().map(|b| b.bin.as_str()).collect::<Vec<_>>(),
        ["tsc", "tsserver"]
    );
    assert!(bins[0].path.to_string_lossy().contains(".npm-packages"));
    assert_eq!(rec.count(), 0, "reads files, runs nothing");
}

#[test]
fn an_explicit_prefix_wins() {
    let rec = Arc::new(RecordingRunner::new());
    rec.on(&["ls"], Output::ok("{\"dependencies\":{}}"));
    let mut ctx = Ctx {
        runner: rec.clone(),
        ..Ctx::default()
    };
    ctx.env
        .insert("NPM_CONFIG_PREFIX".into(), "/custom/prefix".into());
    let tmp = tempfile::tempdir().unwrap();
    let bin = tmp.path().join("npm");
    std::fs::write(&bin, "").unwrap();
    NpmProvider::with_bin(&bin).installed(&ctx).unwrap();
    assert_eq!(
        rec.commands()[0]
            .env
            .get("NPM_CONFIG_PREFIX")
            .map(String::as_str),
        Some(&*"/custom/prefix".replace('/', std::path::MAIN_SEPARATOR_STR))
    );
}
