//! `poke` on file entries: carried into the step and the ledger, and link-only.

use std::fs;

use dots_files::*;
use dots_model::FileEntry;
use serde_json::json;

fn setup() -> (tempfile::TempDir, FilesCtx) {
    let tmp = tempfile::tempdir().unwrap();
    let (home, root) = (tmp.path().join("home"), tmp.path().join("dotfiles"));
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(root.join("pkg")).unwrap();
    fs::write(root.join("pkg/c"), "a = 1\n").unwrap();
    let mut ctx = FilesCtx::new(&home, &home.join(".local/state/dots"), &root, "r1", "run1");
    ctx.chain = vec!["any".into(), "unix".into(), "macos".into()];
    (tmp, ctx)
}

fn resolve(
    ctx: &FilesCtx,
    v: serde_json::Value,
) -> Result<Option<ResolvedFile>, dots_core::Diagnostic> {
    let entry: FileEntry = serde_json::from_value(v).unwrap();
    resolve_entry(
        "pkg",
        &ctx.root.join("pkg"),
        &entry,
        ctx,
        &|_| Ok(true),
        &[],
    )
}

#[test]
fn a_link_with_poke_carries_it_into_the_step_and_the_ledger() {
    let (_t, ctx) = setup();
    // `mode` is absent: the default is link
    let f = resolve(&ctx, json!({ "src": "c", "dst": "~/c", "poke": true }))
        .unwrap()
        .unwrap();
    assert!(f.poke && f.mode == Mode::Link);
    let step = plan(&[f], &ctx).pop().unwrap();
    assert_eq!(step.action, Action::Create);
    assert!(step.poke);
    assert!(
        !serde_json::to_string(&step).unwrap().contains("poke"),
        "plan JSON is unchanged"
    );
    assert!(apply(&step, &ctx).error.is_none());
    let ledger = Ledger::load(&ctx.state);
    assert!(ledger.owned.values().next().unwrap().poke);
    let plain = resolve(&ctx, json!({ "src": "c", "dst": "~/c" }))
        .unwrap()
        .unwrap();
    assert!(!plain.poke);
}

#[test]
fn poke_on_another_mode_fails_with_poke_not_link() {
    let (_t, ctx) = setup();
    // an override that turned the link into a copy looks like this by the time it is resolved
    for mode in ["copy", "render"] {
        let e = resolve(
            &ctx,
            json!({ "src": "c", "dst": "~/c", "mode": mode, "poke": true }),
        )
        .unwrap_err();
        assert_eq!(e.code, "poke-not-link", "{mode}");
        assert!(
            e.message.contains(mode) && e.message.contains("`pkg`"),
            "{}",
            e.message
        );
    }
    let ok = resolve(
        &ctx,
        json!({ "src": "c", "dst": "~/c", "mode": "copy", "poke": false }),
    );
    assert!(ok.unwrap().is_some());
}

#[test]
fn a_ledger_from_an_older_dots_reads_poke_false_and_omits_it_when_false() {
    let old = r#"{"schema":1,"owned":{"/h/x":{"dst":"/h/x","package":"p","mode":"link",
        "root_id":"r","run_id":"u","sha256":null,"link_target":"/t","gen_path":null,
        "marker":null,"comment":null}}}"#;
    let l: Ledger = serde_json::from_str(old).unwrap();
    assert!(!l.owned["/h/x"].poke);
    assert!(!serde_json::to_string(&l).unwrap().contains("poke"));
}
