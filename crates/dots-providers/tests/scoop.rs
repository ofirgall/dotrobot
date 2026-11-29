//! The scoop provider against a fake `scoop` (any OS).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use dots_providers::scoop::ScoopProvider;
use dots_providers::{Cmd, Ctx, Op, OpKind, Output, Provider, Result, Runner, Spec};
use dots_testkit::{ConformanceFixture, RecordingRunner, conformance_test};

#[derive(Debug, Default)]
struct FakeScoop {
    apps: BTreeMap<String, String>,
    held: BTreeSet<String>,
    buckets: BTreeSet<String>,
}

#[derive(Debug, Default)]
struct Fake(Mutex<FakeScoop>);

impl Runner for Fake {
    fn run(&self, cmd: &Cmd) -> Result<Output> {
        let mut s = self.0.lock().unwrap();
        let arg = |i: usize| cmd.args.get(i).cloned().unwrap_or_default();
        match arg(0).as_str() {
            "export" => {
                let apps: Vec<String> = s
                    .apps
                    .iter()
                    .map(|(n, v)| {
                        let info = if s.held.contains(n) {
                            "Held package"
                        } else {
                            ""
                        };
                        format!(
                            "{{\"Info\":\"{info}\",\"Source\":\"main\",\"Name\":\"{n}\",\"Version\":\"{v}\"}}"
                        )
                    })
                    .collect();
                Ok(Output::ok(&format!(
                    "{{\"buckets\":[],\"apps\":[{}]}}",
                    apps.join(",")
                )))
            }
            "status" => Ok(Output::ok(
                "Name Installed Version Latest Version Missing Dependencies Info\n---- ----------------- -------------- -------------------- ----\n",
            )),
            "info" => Ok(Output::ok("Name        : x\nVersion     : 9.9.9\n")),
            "install" => {
                let t = arg(1);
                let t = t.rsplit('/').next().unwrap().to_string();
                let (n, v) = t.split_once('@').unwrap_or((&t, "9.9.9"));
                s.apps.insert(n.into(), v.into());
                Ok(Output::ok("installed\n"))
            }
            "update" => {
                s.apps.insert(arg(1), "9.9.9".into());
                Ok(Output::ok("updated\n"))
            }
            "uninstall" => {
                s.apps.remove(&arg(1));
                s.held.remove(&arg(1));
                Ok(Output::ok("uninstalled\n"))
            }
            "hold" => {
                s.held.insert(arg(1));
                Ok(Output::ok(""))
            }
            "unhold" => {
                s.held.remove(&arg(1));
                Ok(Output::ok(""))
            }
            "bucket" => {
                s.buckets.insert(arg(2));
                Ok(Output::ok(""))
            }
            _ => Ok(Output::fail(2, "unexpected")),
        }
    }
}

conformance_test!(scoop_conforms, {
    let fx = ConformanceFixture::new("present-pkg", "absent-pkg").exact_version("2.0.0");
    let bin = fx.sandbox_dir().join("home/scoop/shims/scoop.cmd");
    std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
    std::fs::write(&bin, "").unwrap();
    let fake = Fake::default();
    fake.0
        .lock()
        .unwrap()
        .apps
        .insert("present-pkg".into(), "1.0.0".into());
    let fx = fx.backend(Arc::new(fake));
    (ScoopProvider::for_ctx(&fx.ctx()), fx)
});

fn op(kind: OpKind, spec: Spec, version: Option<&str>) -> Op {
    Op {
        kind,
        spec,
        version: version.map(str::to_string),
    }
}

fn plan(p: &ScoopProvider, o: Op) -> Vec<Vec<String>> {
    p.plan(&[o]).unwrap().into_iter().map(|a| a.argv).collect()
}

#[test]
fn plan_verbs_and_version_pins() {
    let p = ScoopProvider::with_bin("/s/scoop");
    let rg = || Spec::new("ripgrep");
    assert_eq!(
        plan(&p, op(OpKind::Install, rg(), None)),
        [["/s/scoop", "install", "ripgrep"]]
    );
    assert_eq!(
        plan(&p, op(OpKind::Install, rg(), Some("14.0.0"))),
        [["/s/scoop", "install", "ripgrep@14.0.0"]]
    );
    assert_eq!(
        plan(&p, op(OpKind::Upgrade, rg(), None)),
        [["/s/scoop", "update", "ripgrep"]]
    );
    // No in-place move to an exact version: uninstall, then the versioned install.
    assert_eq!(
        plan(&p, op(OpKind::Upgrade, rg(), Some("14.1.0"))),
        [
            vec!["/s/scoop", "uninstall", "ripgrep"],
            vec!["/s/scoop", "install", "ripgrep@14.1.0"]
        ]
    );
    assert_eq!(
        plan(&p, op(OpKind::Remove, rg(), None)),
        [["/s/scoop", "uninstall", "ripgrep"]]
    );
    assert_eq!(
        plan(&p, op(OpKind::Pin, rg(), None)),
        [["/s/scoop", "hold", "ripgrep"]]
    );
    assert_eq!(
        plan(&p, op(OpKind::Unpin, rg(), None)),
        [["/s/scoop", "unhold", "ripgrep"]]
    );
}

#[test]
fn a_bucket_is_added_once_before_its_installs() {
    let p = ScoopProvider::with_bin("/s/scoop");
    let a = Spec::new("a").source("extras");
    let b = Spec::new("b")
        .source("mine")
        .opt("bucket_url", "https://example.com/mine");
    let c = Spec::new("c").source("extras");
    let ops = [a, b, c].map(|s| op(OpKind::Install, s, None));
    let argv: Vec<Vec<String>> = p.plan(&ops).unwrap().into_iter().map(|a| a.argv).collect();
    assert_eq!(
        argv,
        [
            vec!["/s/scoop", "bucket", "add", "extras"],
            vec!["/s/scoop", "install", "extras/a"],
            vec![
                "/s/scoop",
                "bucket",
                "add",
                "mine",
                "https://example.com/mine"
            ],
            vec!["/s/scoop", "install", "mine/b"],
            vec!["/s/scoop", "install", "extras/c"],
        ]
    );
}

#[test]
fn bad_names_and_buckets_are_refused() {
    let p = ScoopProvider::with_bin("/s/scoop");
    for s in [
        Spec::new("--x"),
        Spec::new("a b"),
        Spec::new("a").source("x/y"),
    ] {
        assert!(p.plan(&[op(OpKind::Install, s, None)]).is_err());
    }
}

#[test]
fn latest_is_one_status_call_then_installed_then_info() {
    let bin = if cfg!(windows) {
        "C:\\s\\scoop.cmd"
    } else {
        "/s/scoop"
    };
    let rec = Arc::new(RecordingRunner::new());
    rec.on(
        &[bin, "status"],
        Output::ok(
            "Name Installed Version Latest Version\n---- ----------------- --------------\nripgrep 14.0.0 14.1.0\n",
        ),
    );
    rec.on(
        &[bin, "export"],
        Output::ok(
            r#"{"apps":[{"Name":"ripgrep","Version":"14.0.0"},{"Name":"fd","Version":"10.2.0"}]}"#,
        ),
    );
    rec.on(&[bin, "info", "newpkg"], Output::ok("Version : 1.0.0\n"));
    let ctx = Ctx {
        runner: rec.clone(),
        ..Ctx::default()
    };
    let p = ScoopProvider::with_bin(bin);
    let specs = ["ripgrep", "fd", "newpkg"].map(Spec::new);
    let m = p.latest(&ctx, &specs).unwrap();
    assert_eq!(m["ripgrep"].version, "14.1.0");
    assert_eq!(m["fd"].version, "10.2.0");
    assert_eq!(m["newpkg"].version, "1.0.0");
    let offline = Ctx {
        offline: true,
        ..ctx
    };
    rec.clear();
    assert!(p.latest(&offline, &specs).unwrap().is_empty());
    assert_eq!(rec.count(), 0);
}
