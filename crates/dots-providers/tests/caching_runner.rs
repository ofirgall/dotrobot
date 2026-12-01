//! `CachingRunner`: the read-only commands a report asks are answered from `<dir>/<key>.json`
//! while fresh; `force` asks again; `invalidate` forgets everything.

use std::sync::Arc;
use std::time::Duration;

use dots_providers::{CachingRunner, Cmd, Output, Runner};
use dots_testkit::RecordingRunner;

fn setup(ttl: u64, force: bool) -> (Arc<RecordingRunner>, CachingRunner, tempfile::TempDir) {
    let tmp = tempfile::tempdir().unwrap();
    let inner = Arc::new(RecordingRunner::new());
    inner.on(&["/bin/probe"], Output::ok("answer\n"));
    inner.on(&["/bin/missing"], Output::fail(127, "not found"));
    let c = CachingRunner::new(
        inner.clone(),
        tmp.path().join("probes"),
        Duration::from_secs(ttl),
        force,
    );
    (inner, c, tmp)
}

fn probe() -> Cmd {
    Cmd::new("/bin/probe").arg("--version").cacheable()
}

#[test]
fn a_warm_answer_asks_nobody() {
    let (inner, c, _t) = setup(900, false);
    assert_eq!(c.run(&probe()).unwrap().stdout, "answer\n");
    assert_eq!(c.run(&probe()).unwrap().stdout, "answer\n");
    assert_eq!(inner.count(), 1);
}

#[test]
fn a_failing_command_is_remembered_too() {
    let (inner, c, _t) = setup(900, false);
    let cmd = Cmd::new("/bin/missing").cacheable();
    assert_eq!(c.run(&cmd).unwrap().status, 127);
    assert_eq!(c.run(&cmd).unwrap().status, 127);
    assert_eq!(inner.count(), 1);
}

#[test]
fn only_cacheable_commands_are_cached() {
    let (inner, c, _t) = setup(900, false);
    let cmd = Cmd::new("/bin/probe").arg("--version");
    c.run(&cmd).unwrap();
    c.run(&cmd).unwrap();
    assert_eq!(inner.count(), 2);
}

#[test]
fn another_command_line_is_another_answer() {
    let (inner, c, _t) = setup(900, false);
    c.run(&probe()).unwrap();
    c.run(&Cmd::new("/bin/probe").arg("-V").cacheable())
        .unwrap();
    c.run(&probe().env("A", "1")).unwrap();
    assert_eq!(inner.count(), 3);
}

#[test]
fn an_expired_answer_is_asked_again() {
    let (inner, c, _t) = setup(0, false);
    c.run(&probe()).unwrap();
    c.run(&probe()).unwrap();
    assert_eq!(inner.count(), 2);
}

#[test]
fn force_asks_again_and_stores_the_new_answer() {
    let (inner, c, t) = setup(900, true);
    c.run(&probe()).unwrap();
    c.run(&probe()).unwrap();
    assert_eq!(inner.count(), 2, "--refresh ignores what is stored");
    // what it stored is there for the next, unforced reader
    let reader = CachingRunner::new(
        inner.clone(),
        t.path().join("probes"),
        Duration::from_secs(900),
        false,
    );
    reader.run(&probe()).unwrap();
    assert_eq!(inner.count(), 2);
}

#[test]
fn invalidate_forgets_every_answer() {
    let (inner, c, t) = setup(900, false);
    c.run(&probe()).unwrap();
    CachingRunner::invalidate(&t.path().join("probes"));
    c.run(&probe()).unwrap();
    assert_eq!(inner.count(), 2);
}

#[test]
fn a_timed_out_command_is_not_stored() {
    let tmp = tempfile::tempdir().unwrap();
    let inner = Arc::new(RecordingRunner::new());
    inner.on(
        &["/bin/slow"],
        Output {
            status: -1,
            timed_out: true,
            ..Output::default()
        },
    );
    let c = CachingRunner::new(
        inner.clone(),
        tmp.path().join("probes"),
        Duration::from_secs(900),
        false,
    );
    let cmd = Cmd::new("/bin/slow").cacheable();
    c.run(&cmd).unwrap();
    c.run(&cmd).unwrap();
    assert_eq!(inner.count(), 2);
}
