//! `--events`: the run as newline-delimited JSON (`dots/events@1`).
//!
//! [`EventStream`] writes one object per line to stdout, each with `event` and `t_ms`, and
//! flushes as it goes. It is also the process-wide sink ([`global`]) that the final printer and
//! the interrupt handler write the last `result` line through. [`Fanout`] forwards every
//! `Observer` callback to several observers, so the run log is still written next to the events.

use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Instant;

use dots_engine::{
    Batch, FileStepResult, HookStep, HookStepResult, Observer, Plan, ServiceStepResult,
    SettingStepResult, ShimStepResult, StepRef, StepResult,
};
use dots_providers::LineSink;
use serde_json::{Map, Value, json};

/// The `schema` of the `started` event.
pub const SCHEMA: &str = "dots/events@1";

/// Longest `output` line, in bytes; longer lines are cut and marked `truncated`.
pub const MAX_LINE: usize = 4096;

type Writer = Box<dyn Write + Send>;

pub struct EventStream {
    start: Instant,
    /// `None` once a write failed: the consumer is gone and later events are dropped.
    out: Mutex<Option<Writer>>,
    started: AtomicBool,
    resulted: AtomicBool,
    /// The command named by `started`, for the schema of an interrupt's minimal report.
    command: Mutex<Option<String>>,
}

impl EventStream {
    /// A stream over the process's stdout.
    pub fn stdout() -> EventStream {
        EventStream::new(Box::new(std::io::stdout()))
    }

    pub fn new(out: Writer) -> EventStream {
        EventStream {
            start: Instant::now(),
            out: Mutex::new(Some(out)),
            started: AtomicBool::new(false),
            resulted: AtomicBool::new(false),
            command: Mutex::new(None),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Option<Writer>> {
        // A panic while writing must not silence the final line.
        self.out.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn line(&self, event: &str, fields: Value) -> String {
        let mut m = Map::new();
        m.insert("event".into(), Value::String(event.into()));
        m.insert(
            "t_ms".into(),
            Value::from(u64::try_from(self.start.elapsed().as_millis()).unwrap_or(u64::MAX)),
        );
        if let Value::Object(f) = fields {
            m.extend(f);
        }
        let mut s = Value::Object(m).to_string();
        s.push('\n');
        s
    }

    /// Write one event now: `fields` (an object) plus `event` and `t_ms`. A failed write drops
    /// the writer; later events are silently discarded and the run goes on.
    pub fn emit(&self, event: &str, fields: Value) {
        let text = self.line(event, fields);
        let mut guard = self.lock();
        Self::write(&mut guard, &text);
    }

    fn write(guard: &mut Option<Writer>, text: &str) {
        if let Some(w) = guard.as_mut()
            && w.write_all(text.as_bytes())
                .and_then(|()| w.flush())
                .is_err()
        {
            *guard = None;
        }
    }

    /// Whether the writer is still there (no write has failed).
    #[cfg(test)]
    pub fn is_open(&self) -> bool {
        self.lock().is_some()
    }

    /// The command named by `started` (`apply` before that).
    pub fn command_name(&self) -> String {
        self.command
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .unwrap_or_else(|| "apply".to_string())
    }

    /// The first line. Only the first call writes; `run_id` is `None` when nothing is journaled.
    pub fn started(&self, command: &str, run_id: Option<&str>) {
        if self.started.swap(true, Ordering::SeqCst) {
            return;
        }
        *self.command.lock().unwrap_or_else(|e| e.into_inner()) = Some(command.to_string());
        self.emit(
            "started",
            json!({
                "schema": SCHEMA,
                "command": command,
                "run_id": run_id,
                "dots_version": env!("CARGO_PKG_VERSION"),
            }),
        );
    }

    /// The last line: the `--json` document and the exit code. Only the first call writes, so
    /// the interrupt handler and the normal path cannot both end the stream.
    pub fn result(&self, report: Value, exit: i32) {
        if self.resulted.swap(true, Ordering::SeqCst) {
            return;
        }
        self.emit("result", json!({ "report": report, "exit": exit }));
    }

    /// The second SIGINT: end the stream with a minimal `result` (error `interrupted`, exit 130)
    /// if none was written yet, and a `started` before it if none was. Called from the `ctrlc`
    /// handler thread (never from a raw signal context), so taking the mutex is allowed; but
    /// the thread that runs the command may be blocked in a write to a full pipe while holding
    /// it, so the lock is only tried for a short while. Failing to get it means the consumer is
    /// not reading, and the process exits without a line rather than hang.
    pub fn interrupted(&self) {
        let deadline = Instant::now() + std::time::Duration::from_millis(500);
        let mut guard = loop {
            match self.out.try_lock() {
                Ok(g) => break g,
                Err(std::sync::TryLockError::Poisoned(e)) => break e.into_inner(),
                Err(std::sync::TryLockError::WouldBlock) if Instant::now() < deadline => {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                Err(std::sync::TryLockError::WouldBlock) => return,
            }
        };
        let command = self
            .command
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let command = command.unwrap_or_else(|| "apply".to_string());
        if !self.started.swap(true, Ordering::SeqCst) {
            let text = self.line(
                "started",
                json!({
                    "schema": SCHEMA,
                    "command": command,
                    "run_id": null,
                    "dots_version": env!("CARGO_PKG_VERSION"),
                }),
            );
            Self::write(&mut guard, &text);
        }
        if self.resulted.swap(true, Ordering::SeqCst) {
            return;
        }
        let report = dots_core::Report::failure(
            &command,
            dots_core::ExitCode::Interrupted,
            vec![dots_core::Diagnostic::from_code("interrupted", &[])],
        );
        let text = self.line(
            "result",
            json!({ "report": report.envelope(), "exit": dots_core::ExitCode::Interrupted.code() }),
        );
        Self::write(&mut guard, &text);
    }

    /// A step's output line as an `output` event, cleaned (see [`clean_line`]).
    pub fn output(&self, step: &str, line: &str) {
        let (line, truncated) = clean_line(line);
        let mut f = json!({ "step": step, "line": line });
        if truncated {
            f["truncated"] = Value::Bool(true);
        }
        self.emit("output", f);
    }
}

static GLOBAL: OnceLock<Arc<EventStream>> = OnceLock::new();

/// Start the process-wide stream on stdout (the first call wins).
pub fn install() -> Arc<EventStream> {
    GLOBAL
        .get_or_init(|| Arc::new(EventStream::stdout()))
        .clone()
}

/// The process-wide stream, when `--events` is in use.
pub fn global() -> Option<&'static Arc<EventStream>> {
    GLOBAL.get()
}

/// An output line as sent: terminal escape sequences removed, cut at [`MAX_LINE`] bytes (on a
/// character boundary). The flag says whether it was cut.
pub fn clean_line(line: &str) -> (String, bool) {
    let mut s = dots_ui::strip_ansi(line);
    if s.len() <= MAX_LINE {
        return (s, false);
    }
    let mut cut = MAX_LINE;
    while !s.is_char_boundary(cut) {
        cut -= 1;
    }
    s.truncate(cut);
    (s, true)
}

fn opt(f: &mut Value, key: &str, v: Option<Value>) {
    if let Some(v) = v {
        f[key] = v;
    }
}

fn path_str(p: &std::path::Path) -> Value {
    Value::String(p.display().to_string())
}

/// The `Observer` that turns every callback into an event (design D2). The `output` sinks
/// outlive the callback, so it holds the stream by `Arc`.
pub struct Events(pub Arc<EventStream>);

impl Events {
    fn step_id(step: StepRef<'_>) -> String {
        match step {
            StepRef::Batch(b) => format!("batch:{}", b.id),
            StepRef::Hook(h) => format!("hook:{}/{}", h.package, h.event),
        }
    }
}

impl Observer for Events {
    fn planned(&self, plan: &Plan) {
        self.0.emit(
            "planned",
            json!({
                "batches": plan.batches.len(),
                "files": plan.files.len(),
                "settings": plan.settings.len(),
                "services": plan.services.len(),
                "shims": plan.shims.len(),
                "hooks": plan.hooks.len(),
                "sudo": plan.sudo_count(),
                "packages": plan.packages,
            }),
        );
    }

    fn sudo_asking(&self, method: dots_engine::SudoMethod) {
        self.0.emit(
            "sudo",
            json!({ "state": "prompting", "method": method.as_str() }),
        );
    }

    fn sudo_resolved(&self, o: &dots_engine::SudoOutcome) {
        // Nothing tried (`not-requested`, `no-prompt-available`): only `skipped` follows.
        let Some(m) = o.method else { return };
        if o.authorized {
            self.0.emit(
                "sudo",
                json!({ "state": "authorized", "method": m.as_str() }),
            );
        } else {
            // A cancelled dialog or a refused password (`declined`), or a terminal refusal.
            let mut v = json!({ "state": "denied", "method": m.as_str() });
            if let Some(r) = o.reason {
                v["reason"] = json!(r);
            }
            self.0.emit("sudo", v);
        }
    }

    fn sudo_skipped(&self, reason: &'static str, steps: &[dots_engine::SudoItem]) {
        let command = self.0.command_name();
        if let Some(v) = sudo_skipped(steps, reason, &command) {
            self.0.emit("sudo", v);
        }
    }

    fn batch_started(&self, b: &Batch) {
        self.0.emit(
            "batch-started",
            json!({
                "step": Self::step_id(StepRef::Batch(b)),
                "provider": b.provider,
                "instance": b.instance,
                "packages": b.packages,
                "interactive": b.interactive,
                "sudo": b.sudo,
            }),
        );
    }

    fn batch_finished(&self, b: &Batch, results: &[StepResult]) {
        let results: Vec<Value> = results
            .iter()
            .map(|r| {
                let mut v = json!({
                    "package": r.package,
                    "action": r.action,
                    "from": r.from,
                    "to": r.to,
                    "state": r.status.as_str(),
                    "dur_ms": r.dur_ms,
                });
                opt(&mut v, "error", r.error.clone().map(Value::String));
                opt(&mut v, "log", r.log.as_deref().map(path_str));
                v
            })
            .collect();
        self.0.emit(
            "batch-finished",
            json!({ "step": Self::step_id(StepRef::Batch(b)), "results": results }),
        );
    }

    fn files_started(&self, total: usize) {
        self.0
            .emit("phase-started", json!({ "phase": "files", "total": total }));
    }

    fn file_done(&self, r: &FileStepResult) {
        let mut v = json!({
            "step": format!("file:{}:{}", r.step.package, r.step.dst),
            "package": r.step.package,
            "dst": r.step.dst,
            "kind": r.step.kind,
            "ok": r.ok,
            "dur_ms": r.dur_ms,
        });
        opt(&mut v, "detail", r.detail.clone().map(Value::String));
        opt(
            &mut v,
            "error",
            r.error.as_ref().and_then(|d| serde_json::to_value(d).ok()),
        );
        self.0.emit("file-done", v);
    }

    fn settings_started(&self, total: usize) {
        self.0.emit(
            "phase-started",
            json!({ "phase": "settings", "total": total }),
        );
    }

    fn setting_done(&self, r: &SettingStepResult) {
        let mut v = json!({
            "package": r.step.package,
            "label": r.step.label,
            "ok": r.ok,
            "dur_ms": r.dur_ms,
        });
        opt(&mut v, "detail", r.detail.clone().map(Value::String));
        self.0.emit("setting-done", v);
    }

    fn services_started(&self, total: usize) {
        self.0.emit(
            "phase-started",
            json!({ "phase": "services", "total": total }),
        );
    }

    fn service_done(&self, r: &ServiceStepResult) {
        let mut v = json!({
            "package": r.step.package,
            "service": r.step.name,
            "action": r.step.action,
            "ok": r.ok,
            "dur_ms": r.dur_ms,
        });
        opt(&mut v, "detail", r.detail.clone().map(Value::String));
        self.0.emit("service-done", v);
    }

    fn hook_started(&self, h: &HookStep) {
        self.0.emit(
            "hook-started",
            json!({
                "step": Self::step_id(StepRef::Hook(h)),
                "package": h.package,
                "hook": h.event,
            }),
        );
    }

    fn hook_done(&self, r: &HookStepResult) {
        let mut v = json!({
            "step": Self::step_id(StepRef::Hook(&r.step)),
            "package": r.step.package,
            "hook": r.step.event,
            "ok": r.ok,
            "dur_ms": r.dur_ms,
        });
        opt(&mut v, "detail", r.detail.clone().map(Value::String));
        opt(&mut v, "log", r.log.as_deref().map(path_str));
        self.0.emit("hook-done", v);
    }

    fn shim_done(&self, r: &ShimStepResult) {
        let mut v = json!({
            "package": r.step.package,
            "bin": r.step.bin,
            "action": r.step.action,
            "ok": r.ok,
        });
        opt(&mut v, "detail", r.detail.clone().map(Value::String));
        self.0.emit("shim-done", v);
    }

    fn output_sink(&self, step: StepRef<'_>) -> Option<LineSink> {
        let id = Self::step_id(step);
        let stream = self.0.clone();
        Some(Arc::new(move |line: &str| stream.output(&id, line)))
    }
}

/// The `sudo` event of steps a run left alone, `None` when there were none. `hint` is the line
/// the human summary prints.
pub fn sudo_skipped(items: &[dots_engine::SudoItem], reason: &str, command: &str) -> Option<Value> {
    if items.is_empty() {
        return None;
    }
    Some(json!({
        "state": "skipped",
        "method": null,
        "reason": reason,
        "steps": items.iter().map(|i| json!({
            "name": i.name, "what": i.what, "provider": i.kind,
        })).collect::<Vec<_>>(),
        "hint": crate::views::sudo_only_hint(command),
    }))
}

/// Forwards every callback to each child, in order.
pub struct Fanout<'a>(pub Vec<&'a dyn Observer>);

impl Observer for Fanout<'_> {
    fn planned(&self, plan: &Plan) {
        self.0.iter().for_each(|o| o.planned(plan));
    }
    fn sudo_prompt(&self, begin: bool) {
        self.0.iter().for_each(|o| o.sudo_prompt(begin));
    }
    fn sudo_asking(&self, method: dots_engine::SudoMethod) {
        self.0.iter().for_each(|o| o.sudo_asking(method));
    }
    fn sudo_resolved(&self, outcome: &dots_engine::SudoOutcome) {
        self.0.iter().for_each(|o| o.sudo_resolved(outcome));
    }
    fn sudo_skipped(&self, reason: &'static str, steps: &[dots_engine::SudoItem]) {
        self.0.iter().for_each(|o| o.sudo_skipped(reason, steps));
    }
    fn batch_started(&self, batch: &Batch) {
        self.0.iter().for_each(|o| o.batch_started(batch));
    }
    fn batch_finished(&self, batch: &Batch, results: &[StepResult]) {
        self.0.iter().for_each(|o| o.batch_finished(batch, results));
    }
    fn files_started(&self, total: usize) {
        self.0.iter().for_each(|o| o.files_started(total));
    }
    fn file_done(&self, result: &FileStepResult) {
        self.0.iter().for_each(|o| o.file_done(result));
    }
    fn settings_started(&self, total: usize) {
        self.0.iter().for_each(|o| o.settings_started(total));
    }
    fn setting_done(&self, result: &SettingStepResult) {
        self.0.iter().for_each(|o| o.setting_done(result));
    }
    fn services_started(&self, total: usize) {
        self.0.iter().for_each(|o| o.services_started(total));
    }
    fn service_done(&self, result: &ServiceStepResult) {
        self.0.iter().for_each(|o| o.service_done(result));
    }
    fn hook_done(&self, result: &HookStepResult) {
        self.0.iter().for_each(|o| o.hook_done(result));
    }
    fn shim_done(&self, result: &ShimStepResult) {
        self.0.iter().for_each(|o| o.shim_done(result));
    }
    fn hook_started(&self, hook: &HookStep) {
        self.0.iter().for_each(|o| o.hook_started(hook));
    }
    fn output_sink(&self, step: StepRef<'_>) -> Option<LineSink> {
        let mut sinks: Vec<LineSink> = self.0.iter().filter_map(|o| o.output_sink(step)).collect();
        match sinks.len() {
            0 => None,
            1 => sinks.pop(),
            _ => Some(Arc::new(move |line: &str| {
                sinks.iter().for_each(|s| s(line));
            })),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A writer whose bytes the test can read back, and which can be told to fail.
    #[derive(Clone, Default)]
    struct Shared {
        buf: Arc<Mutex<Vec<u8>>>,
        fail_after: Arc<Mutex<Option<usize>>>,
    }

    impl Write for Shared {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            let mut left = self.fail_after.lock().unwrap();
            if let Some(n) = left.as_mut() {
                if *n == 0 {
                    return Err(std::io::ErrorKind::BrokenPipe.into());
                }
                *n -= 1;
            }
            self.buf.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Shared {
        fn lines(&self) -> Vec<Value> {
            String::from_utf8(self.buf.lock().unwrap().clone())
                .unwrap()
                .lines()
                .map(|l| serde_json::from_str(l).unwrap())
                .collect()
        }
    }

    #[test]
    fn one_object_per_line_with_event_and_t_ms() {
        let w = Shared::default();
        let s = EventStream::new(Box::new(w.clone()));
        s.started("apply", Some("r-1"));
        s.emit("planned", json!({ "batches": 2 }));
        s.result(json!({ "ok": true }), 0);
        let raw = String::from_utf8(w.buf.lock().unwrap().clone()).unwrap();
        assert!(raw.ends_with('\n'));
        assert_eq!(raw.lines().count(), 3, "{raw}");
        let l = w.lines();
        assert_eq!(l[0]["event"], "started");
        assert_eq!(l[0]["schema"], SCHEMA);
        assert_eq!(l[0]["command"], "apply");
        assert_eq!(l[0]["run_id"], "r-1");
        assert_eq!(l[0]["dots_version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(l[1]["batches"], 2);
        assert_eq!(l[2]["event"], "result");
        assert_eq!(l[2]["exit"], 0);
        assert_eq!(l[2]["report"]["ok"], true);
        assert!(l.iter().all(|v| v["t_ms"].is_u64()));
        assert!(l[0]["t_ms"].as_u64() <= l[2]["t_ms"].as_u64());
    }

    #[test]
    fn started_and_result_are_written_once() {
        let w = Shared::default();
        let s = EventStream::new(Box::new(w.clone()));
        s.started("apply", None);
        s.started("apply", Some("r-2"));
        s.result(json!({}), 130);
        s.result(json!({}), 0);
        let l = w.lines();
        assert_eq!(l.len(), 2);
        assert_eq!(l[0]["run_id"], Value::Null);
        assert_eq!(l[1]["exit"], 130);
    }

    #[test]
    fn a_failed_write_drops_the_writer_and_never_panics() {
        let w = Shared::default();
        *w.fail_after.lock().unwrap() = Some(2);
        let s = EventStream::new(Box::new(w.clone()));
        s.emit("a", json!({}));
        assert!(s.is_open());
        s.emit("b", json!({}));
        assert!(s.is_open(), "flush counts as no write; both lines landed");
        s.emit("c", json!({}));
        assert!(!s.is_open(), "the failed write dropped the writer");
        s.emit("d", json!({}));
        s.output("batch:1", "x");
        s.result(json!({}), 1);
        assert_eq!(w.lines().len(), 2);
    }

    #[test]
    fn colored_lines_lose_their_escapes() {
        let (l, cut) = clean_line("\x1b[32mgreen\x1b[0m and \x1b]8;;http://x\x07link\x1b]8;;\x07");
        assert_eq!(l, "green and link");
        assert!(!cut);
    }

    #[test]
    fn long_lines_are_cut_at_4096_bytes_on_a_char_boundary() {
        let (l, cut) = clean_line(&"a".repeat(5000));
        assert_eq!(l.len(), 4096);
        assert!(cut);
        let (l, cut) = clean_line(&"é".repeat(3000));
        assert!(cut);
        assert!(l.len() <= 4096 && l.len() % 2 == 0);
        let (l, cut) = clean_line(&"a".repeat(4096));
        assert_eq!(l.len(), 4096);
        assert!(!cut);
    }

    #[test]
    fn output_events_carry_step_line_and_truncated() {
        let w = Shared::default();
        let s = EventStream::new(Box::new(w.clone()));
        s.output("batch:1", "\x1b[1mhi\x1b[0m");
        s.output("batch:1", &"z".repeat(5000));
        let l = w.lines();
        assert_eq!(l[0]["step"], "batch:1");
        assert_eq!(l[0]["line"], "hi");
        assert!(l[0].get("truncated").is_none());
        assert_eq!(l[1]["truncated"], true);
    }

    /// Records every callback it gets, and its output lines.
    #[derive(Default)]
    struct Rec {
        calls: Mutex<Vec<String>>,
        lines: Arc<Mutex<Vec<String>>>,
    }

    impl Observer for Rec {
        fn sudo_prompt(&self, begin: bool) {
            self.calls.lock().unwrap().push(format!("sudo {begin}"));
        }
        fn files_started(&self, total: usize) {
            self.calls.lock().unwrap().push(format!("files {total}"));
        }
        fn settings_started(&self, total: usize) {
            self.calls.lock().unwrap().push(format!("settings {total}"));
        }
        fn services_started(&self, total: usize) {
            self.calls.lock().unwrap().push(format!("services {total}"));
        }
        fn output_sink(&self, _step: StepRef<'_>) -> Option<LineSink> {
            let lines = self.lines.clone();
            Some(Arc::new(move |l: &str| {
                lines.lock().unwrap().push(l.to_string())
            }))
        }
    }

    #[test]
    fn fanout_gives_both_children_every_callback_and_line() {
        let (a, b) = (Rec::default(), Rec::default());
        let f = Fanout(vec![&a, &b]);
        f.sudo_prompt(true);
        f.files_started(3);
        f.settings_started(1);
        f.services_started(2);
        for r in [&a, &b] {
            assert_eq!(
                *r.calls.lock().unwrap(),
                ["sudo true", "files 3", "settings 1", "services 2"]
            );
        }
        let batch = Batch {
            id: 1,
            provider: "p".into(),
            instance: None,
            packages: vec![],
            actions: vec![],
            deps: vec![],
            interactive: false,
            sudo: false,
        };
        let sink = f.output_sink(StepRef::Batch(&batch)).expect("a sink");
        sink("one");
        sink("two");
        for r in [&a, &b] {
            assert_eq!(*r.lines.lock().unwrap(), ["one", "two"]);
        }
        assert!(
            Fanout(vec![&NoSink])
                .output_sink(StepRef::Batch(&batch))
                .is_none()
        );
    }

    struct NoSink;
    impl Observer for NoSink {}
}
