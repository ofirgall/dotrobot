# Tasks

## 1. Align with the CLI changes

- [x] 1.1 Read the merged specs of `cli-events` and `sudo-askpass` and update the event names and shapes in `design.md` (Cross-change assumptions) and the recorded fixtures to match. Verify by running `dots apply --dry-run --events` against a fixture repo and saving its output as `web/test/fixtures/events/*.ndjson`

## 2. Server: events executor

- [x] 2.1 Add the events executor in `server/runs.ts` (spawn `dots <argv> --events` in its own process group, parse NDJSON, map to `run` `event`/`finished` messages, synthesize `events-truncated` when there is no `result`, keep unparseable lines as `raw` output). Verify with bun tests that replay the recorded fixtures through a fake `dots`
- [x] 2.2 Route `apply`, `upgrade`, `restore` and `todo check` to the events executor and everything else to the stub, and verify with a bun test that `todo done x` still uses `--json`
- [x] 2.3 Coalesce output into `output-batch` every 50 ms, and verify with a bun test that 5,000 lines in 100 ms arrive in at most 3 frames, in order
- [x] 2.4 Add the allowlist patterns for `apply`/`upgrade` with `--yes`/`--with-sudo`, `restore <id>` and `todo check` (`upgrade` has no `--yes` or `--dry-run` in the CLI, see design R5), plus `plan` as a read. Verify with bun tests that `--sudo-only` and unknown flags are refused with `command-not-allowed`
- [x] 2.5 Per-run event log (per-step output cap with a `truncated` marker, keep the last 10 runs), the WebSocket `attach` message replaying then streaming, `GET /api/runs/active` and `GET /api/runs/<id>`. Verify with a bun test that a client attaching mid-run receives every earlier message in order, then live ones
- [x] 2.6 `POST /api/run/<id>/stop`: SIGINT to the process group, SIGTERM after 10 s, CTRL_BREAK on Windows. Verify with a bun test that a fake `dots` trapping SIGINT exits 130 and the `finished` message has exit 130
- [x] 2.7 Kill active run process groups when the server exits, and verify with a bun test that stopping the server leaves no child process

## 3. Client: run model and views

- [x] 3.1 `app/runs/model.ts`, a pure reducer from events to the run store (phases, steps, output ranges, sudo states incl. skipped with hint, result). Verify with bun tests over the recorded fixtures (a success, a failed step, an interrupted run, skipped sudo)
- [x] 3.2 Plan dialog: fetch the plan, group by phase, mark sudo steps, the "include steps that need sudo" checkbox, the empty-plan message, refetch on invalidate with "The plan changed" and confirm disabled until it lands. Verify with app tests using canned plans and a simulated invalidate
- [x] 3.3 Run view at `/runs/<id>`: virtualized step list, output pane with auto-scroll that pauses on scroll-up, elapsed time, Stop / "Stopping…", reduced motion. Verify with app tests driving the reducer, plus a manual check with 10k output lines staying responsive
- [x] 3.4 Sudo display (authorized, dialog showing, granted, denied, unavailable) and the skipped list with a copyable `dots apply --sudo-only` command, and no password input anywhere. Verify with app tests for each status
- [x] 3.5 Run summary (headline, changed/failed/skipped counts, failed steps with error sentence and code, History link when `started.run_id` is set). Verify with app tests on the success, failure and interrupted fixtures
- [x] 3.6 Reattach: send `attach` on opening `/runs/<id>` and after every reconnect, and show "run not found" for unknown ids. Verify with an app test that reloads mid-run

## 4. Shell integration

- [x] 4.1 Header Apply and Upgrade (`--all`) buttons going through the plan dialog, plus an export (`startRun(argv)`) that panels use for per-package/bundle Apply. Verify with an app test that clicking Apply opens the plan for `plan --json`
- [x] 4.2 Active-run chip from `GET /api/runs/active` and the `run` messages, "a run is active" on a refused second action, and progress in the tab title. Verify with app tests for the chip, the `busy` message and the title text

## 5. Integration

- [x] 5.1 End-to-end against a fixture repo with a fake provider: `dots web --no-open`, apply from the header, watch the run, reload mid-run, Stop a second run, and check exit 130 and History link. Verify it passes in CI on Linux and macOS
- [ ] 5.2 Manual check on macOS with a real sudo step: the system password dialog appears, the run continues after it, and with no GUI session (`ssh` to the machine with a tunnel) the step is skipped with the hand-off command (not done: needs a real sudo with a password dialog and an SSH session; only the fake sudo was exercised, see the fixtures and the browser check with `fake-sudo-askpass`)

## Workflow follow-up

- Archive after `web-foundation`, `cli-events` and `sudo-askpass` are archived.
