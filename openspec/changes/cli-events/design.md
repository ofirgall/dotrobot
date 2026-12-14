# Design

## Context

See proposal.md for motivation, and `specs/run-events/spec.md` for the event catalog and framing. Facts from the code that shape the approach:

- `dots_engine::Observer` (`apply.rs`) already has a callback for every live moment of a run. They are called from the thread driving the run, except that `output_sink(step)` returns a `LineSink` (`Arc<dyn Fn(&str) + Send + Sync>`) that runner threads call for each output line. Today the only implementation is `LiveProgress` (`dots-cli/src/stream.rs`), which draws on stderr and writes `logs/<run>/run.log`.
- `apply` and `upgrade` both go through `reconcile::apply_inner`, which builds `LiveProgress` and calls `apply_observed`.
- `restore` (`restore.rs`) and `todo check` (`todo.rs::check` → `check_all`) do not use an Observer.
- Interrupts: `main.rs` installs `reconcile::on_interrupt`. The first SIGINT during apply sets `STOP`, and the run ends with `Status::Interrupted` → exit 130. Any other SIGINT calls `process::exit(130)` immediately.
- The JSON envelope is built by `to_report` and serialized by the existing `--json` path; the final `result` reuses it.

## Goals / Non-Goals

**Goals:**
- One stream format for every long-running mutating command, which `web-runs`, scripts and agents can consume.
- No change to the engine, `--json`, or the human output without `--events`.

**Non-Goals:**
- Events for read commands (`status`, `outdated`, …), which already answer with one document.
- Live per-item events for `restore`, which is quick and has no step loop to observe.
- Sudo prompting without a terminal (`sudo-askpass`).

## Decisions

### D1. `EventStream` observer plus fan-out

- `dots-cli/src/events.rs`: `EventStream` holds `Mutex<Option<Stdout>>` and the start `Instant`. `emit(value)` adds `t_ms`, writes one line and flushes. On a write error it drops the writer (sets it to `None`), so later events are silently discarded and the run goes on (the "consumer goes away" requirement).
- `Fanout(Vec<&dyn Observer>)` forwards every callback. For `output_sink` it returns a sink that calls each child's sink. With `--events`, `apply_inner` uses `Fanout([LiveProgress::new(ui, stream=false, log), EventStream])`, so `run.log` is written exactly as today and stderr stays quiet.
- Alternative: make `LiveProgress` emit events too. Rejected because it mixes two output contracts in one type, and the TUI-oriented drawing code would grow branches.

### D2. Mapping Observer callbacks to events

| Callback | Event | Fields |
|---|---|---|
| (before planning) | `started` | `schema`, `command`, `run_id`, `dots_version` |
| `planned(plan)` | `planned` | `batches`, `files`, `settings`, `services`, `shims`, `hooks`, `sudo` (counts), `packages` (names) |
| `batch_started(b)` | `batch-started` | `step: "batch:<id>"`, `provider`, `instance`, `packages`, `interactive`, `sudo` |
| `output_sink(Batch\|Hook)` | `output` | `step`, `line`, `truncated?` |
| `batch_finished(b, results)` | `batch-finished` | `step`, `results[]: {package, action, from, to, state, error?, log?, dur_ms}` (state = `StepStatus::as_str`) |
| `files_started(n)` / `settings_started` / `services_started` | `phase-started` | `phase: files\|settings\|services`, `total` |
| `file_done(r)` | `file-done` | `step: "file:<pkg>:<dst>"`, `package`, `dst`, `kind`, `ok`, `detail?`, `error?` (diagnostic), `dur_ms` |
| `setting_done(r)` | `setting-done` | `package`, `label`, `ok`, `detail?`, `dur_ms` |
| `service_done(r)` | `service-done` | `package`, `service`, `action`, `ok`, `detail?`, `dur_ms` |
| `hook_started(h)` / `hook_done(r)` | `hook-started` / `hook-done` | `step: "hook:<pkg>/<event>"`, `package`, `hook`, then `ok`, `detail?`, `log?`, `dur_ms` |
| `shim_done(r)` | `shim-done` | `package`, `bin`, `action`, `ok`, `detail?` |
| `sudo_prompt(true)` | `sudo` | `state: prompting`, `method: terminal` |
| (after run, from the report) | `sudo` | `state: skipped`, `reason`, `steps[]`, `hint` |
| (end) | `result` | `report`, `exit` |

- `sudo_prompt(false)` emits nothing in this change. `sudo-askpass` adds a callback that carries the outcome (`authorized` / `denied` with `method`). That change also moves `skipped` from "derived from the report" to that callback; the event shape stays the same.
- `skipped` is derived from the steps with status `skipped-sudo` in the `ApplyReport`, plus the sudo policy. `reason` is `not-requested` for a plain apply, and `hint` is the line `views.rs` already prints (`dots <command> --sudo-only`).
- `pre_install` hooks run inside their batch: the engine reports them only through `hook_done` after the batch, so they get a `hook-done` (step `hook:<pkg>/pre_install`) and no `hook-started`, and their output lines carry the batch's step. Hooks run on their own (`post_install` and the like) get `hook-started`, `output` and `hook-done` with the same step.
- `output` holds what the step's commands print, not the provider's read-only questions: the engine runs its post-install `installed()` check (and the presence check of a failed batch) without the line sink, so probe output such as the script provider's `__dots_installed__` marker never reaches the stream (or `run.log`).
- Output lines: ANSI escape sequences are removed with the stripper already used for logs/TUI (`dots-tui/src/ansi.rs` logic moved or duplicated into `dots-ui`), and lines are cut at 4096 bytes.

### D3. Where `--events` is wired

- `cli.rs`: an `events: bool` flag on `Apply`, `Upgrade`, `Restore`, and the `todo check` subcommand, with `conflicts_with = "json"`. It is not global: clap rejects it on other commands with the existing 64 usage path.
- `Context`/`GlobalOptions` gets `events: bool`. Setting it forces `no_input = true` and `quiet = true` (stderr), and makes the final printer write `{"event":"result",...}` instead of the plain JSON document. The `Report` value itself is unchanged.
- Usage errors: `app.rs` already detects `--json` in the raw argv to format usage errors as JSON. It does the same for `--events`, printing `started` (command from argv, `run_id: null`) and then a `result` line.
- `restore`: `started`, then `result`.
- `todo check`: `check_all` takes an `on_checked: &dyn Fn(&str, CheckResult)` (a no-op for the existing callers), and `EventStream` emits `check-done`. `todo::check` writes `started` itself before the first check, as `apply_inner` does once it has a run id, so `started` precedes every `check-done`; the final printer writes `started` only for commands that never did (`restore`, early failures).

### D4. Interrupt

- First SIGINT: unchanged engine behavior. The run ends with `Status::Interrupted`, and the normal `result` line has exit 130.
- Second SIGINT: `on_interrupt` checks a process-wide `EVENTS: OnceLock<Arc<EventStream>>`. If it's set, it writes a minimal `result` (`{"schema":"dots/<command>@1","ok":false,"data":{},"warnings":[],"errors":[{"code":"interrupted",...}]}`, `exit: 130`) under the stream's mutex, then exits 130. The mutex prevents interleaving with a half-written line. `on_interrupt` runs on the `ctrlc` handler thread, not in a signal context, so it may lock.
- The handler tries the mutex for at most 500 ms. The only way to miss that is a writer blocked on a full pipe, which means the consumer stopped reading; the handler then exits 130 without the line rather than hang the process. A consumer that reads gets the line. If a `result` was already written, nothing more is written; if `started` was not, it is written first (`run_id` null).

### D5. Schema

`dots-core/src/commands.rs` builds `schemas/dots-events.schema.json`: `oneOf` over the event objects, each `additionalProperties: true` (fields may be added). `result.report` references the per-command schemas. The existing schema-sync test covers the new file, and `web-foundation`'s type generation picks it up from `schemas/`.

### D6. Tests

- `crates/dots-cli/tests/events.rs` with the testkit's fake providers:
  - first and last lines;
  - every line validates against the schema;
  - `result.report` equals the `--json` run (normalized);
  - batch → output → finished ordering and step ids under two concurrent batches;
  - skipped sudo event;
  - `--events --json` gives 64; `status --events` gives 64;
  - no `--yes` gives confirmation-required;
  - `lock-busy` gives 75 as a result line;
  - stderr is empty of progress while `run.log` is written;
  - a closed pipe lets the run complete.
- Interrupt test: spawn `dots apply --events --yes` on a slow fake provider. A first SIGINT gives a last line with exit 130; a second SIGINT also yields a valid final line.
- `todo check --events`: `check-done` per action.

## Risks / Trade-offs

- [Event fields freeze a public contract] → Additive-only within `@1`, consumers ignore unknowns, and the schema is checked by tests.
- [High-volume tool output (a cargo build) floods the pipe] → Lines go out as they come, and the consumer batches them (`web-runs` buffers them at about 50 ms). The pipe applying backpressure to the runner thread is acceptable, since it's the same as a slow terminal.
- [`quiet` forced on stderr hides warnings a human would see] → All of them are in `result.report.warnings`. Errors that happen before the run still go to `result`.
- [Shared files with `sudo-askpass`, `cli-edit`, `web-foundation` (`cli.rs`, completions, `schemas/`, `cli-surface` spec)] → Small, line-level conflicts; rebase whichever merges second.

## Migration Plan

Additive flag. Nothing changes without `--events`.
