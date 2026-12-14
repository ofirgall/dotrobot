# Tasks

## 1. Flag and plumbing

- [x] 1.1 Add `--events` (with `conflicts_with = "json"`) to `apply`, `upgrade`, `restore` and `todo check` in `dots-cli/src/cli.rs` and to their usage strings. Verify that `dots apply --events --json` and `dots status --events` exit 64, with tests in `crates/dots-cli/tests/events.rs`
- [x] 1.2 Carry `events` in the global options: force `no_input` and stderr `quiet`, and verify with a test that `dots apply --events` without `--yes` ends with `confirmation-required` and exit 1 without prompting
- [x] 1.3 Add `--events` to the completions for the four commands, and verify the completions golden tests are updated and pass
- [x] 1.4 Update the `cli-surface` signature rows in the compat baseline, and verify the `cli_contract` tests pass

## 2. Event stream core

- [x] 2.1 `dots-cli/src/events.rs`: `EventStream` (`t_ms`, one line per event, flush, a mutex, drops the writer on a write error), with unit tests for line framing and for a failed write not panicking
- [x] 2.2 `started` as the first line and `result` (`report`, `exit`) as the last line through the final printer, including usage errors detected in `app.rs`. Verify with tests for a normal run, a usage error and `lock-busy` (exit 75)
- [x] 2.3 `Fanout` observer (callbacks and combined output sinks). Verify with a unit test that both children get every callback and every line
- [x] 2.4 ANSI stripping and the 4096-byte cut for `output` lines, sharing the stripper with the existing code, and verify with unit tests for colored and long lines

## 3. Mapping the Observer

- [x] 3.1 Map `planned`, `batch_started`, `batch_finished`, `output_sink`, `files/settings/services_started`, `file_done`, `setting_done`, `service_done`, `hook_started`, `hook_done` and `shim_done` per the design table, with the step ids `batch:<n>`, `hook:<pkg>/<event>` and `file:<pkg>:<dst>`. Verify with a fake-provider test asserting the order and step ids for two concurrent batches
- [x] 3.2 `sudo` `prompting` from `sudo_prompt(true)`, and `sudo` `skipped` (steps, reason `not-requested`, hint `dots <command> --sudo-only`) derived from the report before `result`. Verify with a test on a plan with sudo steps and no `--with-sudo`
- [x] 3.3 Wire `EventStream` into `reconcile::apply_inner` through `Fanout` with `LiveProgress` (stream off), for `apply` and `upgrade`. Verify that stderr has no progress lines while `run.log` matches a run without `--events`
- [x] 3.4 Verify that `result.report` equals the `--json` document for the same fixture run, with run ids and durations normalized

## 4. Other commands

- [ ] 4.1 `restore --events`: `started` and `result`. Verify with a test against a fixture backup
- [ ] 4.2 `todo check --events`: an `on_checked` callback through `check_all` (a no-op for existing callers) emitting `check-done` with `closed`, `reopened` or `not-yet`. Verify with a test on two checked actions

## 5. Interrupt and consumer loss

- [ ] 5.1 First SIGINT ends with `result` exit 130, and a second SIGINT writes a minimal `result` (`interrupted`, exit 130) under the stream mutex before exiting. Verify with a process test on a slow fake provider sending one and then two signals
- [ ] 5.2 A closed stdout pipe lets the run complete with its journal written, and verify with a test that closes the reader after `started`

## 6. Schema and docs

- [ ] 6.1 Generate `schemas/dots-events.schema.json` from `dots-core/src/commands.rs` (`oneOf` over the events, additive fields, `result.report` referencing the command schemas). Verify that the schema-sync test passes and that every line of the test runs in groups 2–5 validates
- [ ] 6.2 Document `--events` (the event table, framing, versioning rules, interrupt) in the README or `docs/`, and verify the example stream in the docs validates against the schema

## Workflow follow-up

- `sudo-askpass` adds the live `authorized`/`denied` sudo states to this stream after both changes merge.
- `web-runs` consumes this stream; archive this change before `web-runs`.
