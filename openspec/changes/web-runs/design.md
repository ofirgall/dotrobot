# Design

## Context

See proposal.md for motivation. This change builds on contracts fixed by `web-foundation`:

- **D7 run API:** `POST /api/run {argv}` returns `{runId}` or 409 `busy`. WebSocket `run` messages have the phases `started`, `event` and `finished`, and the stub never sends `event`.
- **D4 allowlists** live in `server/dots.ts`.
- **D5 shared UI**, the command bar, and `run()` on the client.

Those shapes do not change here. This change adds an executor, two endpoints and one client-to-server WebSocket message.

### Cross-change assumptions (as merged)

`cli-events` and `sudo-askpass` are merged; the contract is [`docs/events.md`](../../../docs/events.md) and `schemas/dots-events.schema.json` (`dots/events@1`). Generated types for it: `bun run gen-types` writes `EventsReport` into `web/app/lib/types.gen.ts`. Recorded streams are in `web/test/fixtures/events/` (`record.sh` regenerates them from the real binary). What this change relies on:

- `dots <cmd> --events` writes NDJSON to stdout; **every** event has `event` and `t_ms`. The first line is `started` with `schema`, `command`, `run_id` (journal run id, or null for `--dry-run` and usage errors; the field is `run_id`, not `run`) and `dots_version`. The last line is `result` with `report` (the `--json` envelope) and `exit`, written for every invocation. A second SIGINT writes a minimal `result` (error `interrupted`, exit 130) within 500 ms; if the pipe is blocked it may be missing, which the executor handles as `events-truncated`.
- `--events` conflicts with `--json` (exit 64) and implies `--no-input`; a plan that needs confirmation without `--yes` ends in a `confirmation-required` result.
- Event names: `planned`, `batch-started`, `output`, `batch-finished`, `phase-started`, `file-done`, `setting-done`, `service-done`, `hook-started`, `hook-done`, `shim-done`, `sudo`, `check-done`, `result`. Step ids are `batch:<n>`, `hook:<pkg>/<event>`, `file:<pkg>:<dst>`. Batches can run concurrently, so `output` lines of different steps interleave. A `pre_install` hook has `hook-done` but no `hook-started`, and its output carries the batch's step. `restore` emits only `started` and `result`. `--dry-run` emits no `planned`.
- `sudo` events come before any step except as noted: `prompting` then `authorized|denied`; cached credentials give `authorized` (`method: cached`) with no `prompting`. `method` is `cached|terminal|askpass|null`. `denied` (askpass, `reason: declined`) arrives early, before work; `skipped` is emitted once, just before `result`, with `reason` (`declined|no-prompt-available|not-requested|dependency-not-applied`), `steps[]` (`name`, `what`, `provider`) and `hint` (the `--sudo-only` command). The password never appears.
- CLI flags (`crates/dots-cli/src/cli.rs`): `apply [pkg|bundle…] [--files-only|--packages-only] [--with-sudo|--sudo-only] [--yes] [--dry-run] [--allow-downgrade] [--root] [--events]`; `upgrade [pkg…|--all] [--provider] [--commit] [--with-sudo|--sudo-only] [--events]` (no `--yes` and no `--dry-run`: it does not ask and has no preview); `restore <run-id> [--events]` (no `--yes`); `todo check [--events]`.

## Goals / Non-Goals

**Goals:**
- A run shown within 100 ms of each event, smooth with thousands of output lines.
- Runs that survive page reloads, closed tabs and dropped WebSockets.
- Exactly one place that turns events into UI state, so the TUI's view of a run can later share the same event model.

**Non-Goals:**
- Persisting runs across server restarts. History (`dots log`) is the durable record.
- Running more than one action at a time (D7 keeps one).
- Entering passwords in the page.

## Decisions

### R1. Executor selection

`server/runs.ts` keeps the D7 stub for quick actions and adds an events executor for `apply`, `upgrade`, `restore` and `todo check`. Both produce the same `run` messages. The events executor spawns `dots <argv> --events --color never` plus the base flags (no `--json`), in its own process group, with stdout read line by line.
- Each parsed line becomes `{type:"run", runId, phase:"event", event}`.
- The `result` line becomes the `finished` message: `report` is the envelope, `exit` is the process's exit code.
- If the process exits without a `result` line (a crash), the server synthesizes a `finished` with `exit` set to the real code and a report holding one error, `events-truncated`.
- A line that does not parse is kept as an `output` event with `step: "raw"`, so nothing is lost.

### R2. Output batching

`output` events are coalesced per run every 50 ms into one `event` of type `output-batch` (`{event:"output-batch", lines:[{step, line, truncated?}]}`; `t_ms` is dropped). It is a server-side event type, not part of `dots/events@1`, sent as a normal `phase:"event"` message (the D7 message shapes do not change); it is typed as `OutputBatch` in `app/lib/wire.ts`. Pending lines are flushed before any other event is forwarded, so order is preserved. Other events are forwarded immediately. This keeps a chatty `brew` from sending thousands of WebSocket frames per second.

### R3. Event log and reattach

- Each run keeps its messages in memory: started, events and finished. Output lines are capped at 20,000 per step; when the cap is hit, the oldest are dropped and a `truncated` marker records how many. The full output is always in dots' own run logs. The server keeps the last 10 runs.
- New client-to-server WebSocket message: `{type: "attach", runId}`. The server replays that run's log to that socket synchronously (one tick, so no live broadcast interleaves), and the socket keeps receiving the live broadcast. The replay begins with the `started` message, so **clients reset their run state on `started`** (this also makes a repeated attach harmless). An unknown run id gets nothing back; the client learns it from `GET /api/runs/<id>` (404 `run-not-found`). Where lines were dropped, the replay puts `{event:"output-truncated", step, dropped}` before the first retained batch holding that step. The client sends `attach` when it opens `/runs/<id>` and again after every reconnect.
- `GET /api/runs/active` returns `{runId, argv, startedAt} | null`, and `GET /api/runs/<id>` returns `{runId, argv, startedAt, phase: "running"|"finished", exit?}` or 404. On load the shell checks for an active run to show the indicator. Both are read-only GETs, and they need the token.

### R4. Stop

`POST /api/run/<id>/stop` sends SIGINT to the run's process group (on Windows, a `CTRL_BREAK_EVENT` to the child's group). Like a first Ctrl-C in a terminal, dots then stops after the current action (cli-events D4), which can take as long as that action does: the provider runner starts each step's commands in their own process group, so the signal does not reach them. Further Stops within 10 s change nothing. After that the next Stop is a second SIGINT, dots' "stop now" (it writes a minimal `result`, exit 130, and exits at once); one more Stop, 10 s after that, sends SIGTERM. Checked against the real binary: a step's own commands keep running after dots exits early (an orphaned `sleep` loop finished on its own), the same as a double Ctrl-C in a terminal; that is CLI behaviour and out of scope here. Answers: 200 `{runId, signal}` (`signal` null when nothing new was sent), 404 `run-not-found`, 409 `run-finished` or `run-not-stoppable` (a stub run). On Windows there are no process groups to signal, so the best effort is to terminate the child. When the server exits it sends SIGTERM to the active run's group and SIGKILL after 2 s. The view shows "Stopping after the current step…" until `finished` arrives, and after 10 s the button offers "Stop now". Exit 130 is shown as "Interrupted", not as a failure.

### R5. Plan, confirm, run

1. Button: Apply (`apply [targets]`) or Upgrade (`upgrade <pkg>…|--all`).
2. Apply: query `plan [targets] --json` through the query API (a read). Render it grouped by phase (packages by provider batch, files, settings, services, hooks), with sudo steps marked. **Upgrade has no preview in the CLI** (`dots upgrade` has no `--dry-run`), so its plan comes from `outdated [names] --json`, which lists what would be upgraded; the dialog says so.
3. While the dialog is open, an `invalidate` that covers the plan's key refetches it, and if the step list differs the dialog shows "The plan changed". Confirm is disabled until the refetch lands.
4. Confirm sends `run(["apply", …targets, "--yes", …(includeSudo ? ["--with-sudo"] : [])])`, or `run(["upgrade", …names | "--all", …(includeSudo ? ["--with-sudo"] : [])])` (no `--yes`: `upgrade` never asks), and navigates to `/runs/<id>`.

Allowlist patterns added in `server/dots.ts`:
- `apply [<name>…] --yes [--with-sudo]`
- `upgrade (<name>…|--all) [--with-sudo]` (names and `--all` are mutually exclusive)
- `restore <run-id>` (existing; the CLI has no `--yes` for it)
- `todo check`

`--sudo-only` is not offered in the page, since it is the terminal hand-off.

### R6. Client run model

`app/runs/model.ts` is a pure reducer `reduceRun(state, message)` over the `run` messages (not a Solid store; `app/lib/api.ts` keeps each run's state in a signal and exposes it as `client.runState(runId)`, for the last 5 runs it sees, broadcast or replayed). It holds: phases with totals (from `planned` and `phase-started`), steps keyed by id in start order with state, duration, per-package results and output lines (capped at 20,000 per step, with a dropped count; `output-truncated` adds to it), the current steps (batches can overlap), the sudo state (`none|prompting|authorized|denied` with method and reason; `skipped` with reason, steps and hint is kept separately because `denied` arrives early and `skipped` later), the `check-done` list and the result (`exit`, `report`, `interrupted` when exit is 130). It resets on `started`, so replays are idempotent. Events without a step id get synthesized ids (`setting:<pkg>:<label>`, `service:<pkg>:<service>`, `shim:<pkg>:<bin>`); a `pre_install` hook creates its step on `hook-done`; unparseable lines show as a `raw` step. Unknown events and fields are ignored. Being pure, it is tested with the recorded streams.

The view (`/runs/<id>`, `app/runs/RunView.tsx`, routed in `Shell.tsx` before the `*` route) renders steps and each step's output in virtualized lists (`WindowedList`), with ANSI escapes stripped (`--color never` should make that a no-op). It sends `attach` on open; the client re-sends it for every attached run that has not finished after each reconnect. Auto-scroll pauses when the user scrolls up, with a "Jump to latest" control. `prefers-reduced-motion` turns off spinners. A WebSocket close does not reject the waiter of an events run (it outlives the page): the client re-attaches and resolves from the replay; quick (stub) runs still reject. When this tab starts an events run (`startRun`, or `run` from any panel), the client calls its `onOwnRunStarted` listeners and the shell navigates to `/runs/<id>`. The plan dialog (`app/runs/PlanDialog.tsx`) shows the sudo checkbox for apply only when the plan has sudo steps; for upgrade, `outdated` carries no sudo information, so the checkbox is always shown.

### R7. Header and title

The shell header gets Apply, Upgrade and an active-run chip. These are added to the shell layout component, not to any panel, so the panel changes don't conflict with this one. While a run is active, `document.title` becomes `▶ 7/23 apply — dots`, and `✓`/`✗` when it ends. The chip (`app/runs/RunHeader.tsx`) shows the command line and links to `/runs/<id>`; it starts from `GET /api/runs/active` on load and then follows the `run` messages (`started` shows it, `finished` hides it). Apply and Upgrade are disabled while a run is active; a refused second action (409 `busy`) shows "A run is active" with a link to the run in the plan dialog (the command bar's one-line notice stays plain text). The title is `▶ <done>/<total> <verb> — dots` (done and total summed over the reducer's phases), then `✓ <verb> — dots` on exit 0, `■` on exit 130 (stopped) and `✗` for any other exit. The result stays for 30 s, or until the user navigates away from the finished run's page, whichever is first; then the normal title is restored. The run summary links to `/history/<run>` when `started.run_id` is set (that route belongs to `web-activity-panels`, and the link works once it lands).

## Risks / Trade-offs

- [The event names or shapes in `cli-events`/`sudo-askpass` differ from the assumptions above] → Task 1.1 checks them first. The reducer is the only consumer, so a rename is a one-file change.
- [The server restarts mid-run and the child is orphaned] → The child runs in its own process group, and the server kills that group on exit. dots' run lock and journal still record what happened, and History shows it.
- [Memory use of the event logs] → Output is capped per step and only 10 runs are kept.
- [The plan shown is not exactly what runs (a race between the last refetch and confirm)] → The window is small and the same as in a terminal. A plan-hash guard would need a new CLI flag and is out of scope.
- [The askpass dialog appears on the machine running the server, not where the browser is (SSH tunnel)] → `sudo-askpass` reports `unavailable` when there is no GUI session, and the page shows the terminal hand-off.

## Migration Plan

Additive. Rolling back means the stub executor is used again.

## Open Questions

- Whether to offer a desktop notification (Notification API) when a long run ends in a background tab. It can be added without changing the specs above.
