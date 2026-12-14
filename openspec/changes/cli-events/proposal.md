# Proposal

## Why

A program that runs `dots apply` without a terminal sees nothing until the run ends. `--json` prints one document at the end, and the stderr lines are text meant for people. The web UI (`web-runs`), scripts and agents need to follow a run as it happens: which batch is running, what the tool prints, which step failed. The engine already reports every step to an `Observer` (`crates/dots-engine/src/apply.rs`), but only the terminal progress display listens.

## What Changes

- New flag `--events` on `apply`, `upgrade`, `restore` and `todo check`. It writes newline-delimited JSON events to stdout: one object per line, with schema `dots/events@1`.
- The first line is always a `started` event and the last is always a `result` event. `result` carries the command's normal JSON envelope (the same document `--json` prints) and the exit code. A consumer that only reads the last line gets exactly what `--json` gives.
- The events map every existing `Observer` callback: `planned`, `batch-started`, `batch-finished`, `phase-started`, `file-done`, `setting-done`, `service-done`, `hook-started`, `hook-done`, `shim-done`, and `output` (a step's output lines, tagged with the step id). `todo check` adds `check-done` per action.
- A `sudo` event with a fixed shape (`prompting`, `authorized`, `denied`, `skipped`). This change emits `prompting`, and `skipped` from the run's results. The `sudo-askpass` change adds the live `authorized` and `denied` states.
- `--events` implies `--no-input`, so a plan that needs confirmation needs `--yes`. It turns off the human progress lines on stderr; the run log is still written.
- `--events` and `--json` cannot be used together (usage error, 64). `--json` keeps its promise of exactly one document.
- Interrupts: the first SIGINT stops after the current action and the stream ends with a `result` whose exit is 130. A second SIGINT ends the process at once, after writing a minimal `result` line with exit 130.
- Versioning: new event types and new fields may be added within `@1`, and consumers must ignore what they don't know. Renaming or removing an event or field needs `@2`.
- New JSON Schema `schemas/dots-events.schema.json` describing every event line.

## Capabilities

### New Capabilities

- `run-events`: the live event stream of a run: its framing, its first and last lines, the event catalog, step ids, versioning, and how it behaves on interrupt and when the consumer goes away.

### Modified Capabilities

- `cli-surface`: `apply`, `upgrade`, `restore` and `todo check` accept `--events`; it conflicts with `--json`, and every other command rejects it.

## Impact

- `dots-cli`: new `events.rs` (an `Observer` that writes NDJSON, plus a fan-out observer so the run log is still written), `reconcile.rs` and `upgrade.rs` (choose the observer, imply `--no-input`), `restore.rs` and `todo.rs` (`started`/`result`, and `check-done` from `check_all`), `main.rs`/`reconcile.rs` `on_interrupt` (the final line on a second interrupt), `cli.rs` (the flag on four commands, the conflict with `--json`), `app.rs` (usage errors with `--events` end with a `result` line), completions.
- `dots-core`: `commands.rs` generates `schemas/dots-events.schema.json`.
- `dots-engine`: `Observer` is unchanged. The post-install presence check runs without the live line sink, so provider probes are not reported as step output.
- Consumers: `web-runs` reads this stream. `sudo-askpass` adds sudo states to it.
- Shared lists (`cli.rs`, completions, `schemas/`, the `cli-surface` spec) are also touched by `sudo-askpass`, `cli-edit` and `web-foundation`; expect trivial merge conflicts.
