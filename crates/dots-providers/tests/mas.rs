//! The mas provider against a fake `mas` (any OS).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use dots_facts::Facts;
use dots_providers::mas::MasProvider;
use dots_providers::{Availability, Cmd, Ctx, Op, OpKind, Output, Provider, Result, Runner, Spec};
use dots_testkit::{ConformanceFixture, RecordingRunner, conformance_test};

#[derive(Debug, Default)]
struct FakeMas(Mutex<BTreeMap<String, String>>);

impl Runner for FakeMas {
    fn run(&self, cmd: &Cmd) -> Result<Output> {
        let mut s = self.0.lock().unwrap();
        let a: Vec<&str> = cmd.args.iter().map(String::as_str).collect();
        match a[..] {
            ["list"] => Ok(Output::ok(
                &s.iter()
                    .map(|(id, v)| format!("{id}  App {id}  ({v})\n"))
                    .collect::<String>(),
            )),
            ["outdated"] => Ok(Output::ok("111  App 111  (1.0.0 -> 1.5.0)\n")),
            ["install" | "upgrade", id] => {
                s.insert(id.to_string(), "9.9.9".into());
                Ok(Output::ok("Installed\n"))
            }
            _ => Ok(Output::fail(2, "unexpected")),
        }
    }
}

conformance_test!(mas_conforms, {
    let fake = FakeMas::default();
    fake.0.lock().unwrap().insert("111".into(), "1.0.0".into());
    let mut fx = ConformanceFixture::new("111", "222").backend(Arc::new(fake));
    fx.facts.os = "macos".into();
    let bin = fx.sandbox_dir().join("home/.local/bin/mas");
    std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
    std::fs::write(&bin, "").unwrap();
    (MasProvider::for_ctx(&fx.ctx()), fx)
});

fn op(kind: OpKind, id: &str, version: Option<&str>) -> Op {
    Op {
        kind,
        spec: Spec::new(id),
        version: version.map(str::to_string),
    }
}

#[test]
fn plans_install_and_upgrade_by_id() {
    let p = MasProvider::with_bin("/m/mas");
    let a = p.plan(&[op(OpKind::Install, "497799835", None)]).unwrap();
    assert_eq!(a[0].argv, ["/m/mas", "install", "497799835"]);
    let a = p.plan(&[op(OpKind::Upgrade, "497799835", None)]).unwrap();
    assert_eq!(a[0].argv, ["/m/mas", "upgrade", "497799835"]);
    assert!(p.plan(&[op(OpKind::Install, "Xcode", None)]).is_err());
    assert!(
        p.plan(&[op(OpKind::Install, "1", Some("2"))])
            .unwrap_err()
            .to_string()
            .contains("specific version")
    );
}

#[test]
fn latest_is_one_outdated_call() {
    let rec = Arc::new(RecordingRunner::wrapping(Arc::new(FakeMas::default())));
    let tmp = tempfile::tempdir().unwrap();
    let bin = tmp.path().join(".local/bin/mas");
    std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
    std::fs::write(&bin, "").unwrap();
    let ctx = Ctx {
        runner: rec.clone(),
        home: tmp.path().into(),
        ..Ctx::default()
    };
    let p = MasProvider::for_ctx(&ctx);
    let m = p
        .latest(&ctx, &[Spec::new("111"), Spec::new("222")])
        .unwrap();
    assert_eq!(m["111"].version, "1.5.0");
    assert!(!m.contains_key("222"));
    assert_eq!(rec.count(), 1);
}

#[test]
fn only_macos_has_mas() {
    let facts = Facts {
        os: "linux".into(),
        ..Facts::default()
    };
    assert_eq!(
        MasProvider::new().availability(&facts),
        Availability::Unsupported
    );
}
