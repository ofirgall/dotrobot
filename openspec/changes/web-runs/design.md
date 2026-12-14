# Design

## Context

See proposal.md for motivation. This change builds on contracts fixed by `web-foundation`:

- **D7 run API:** `POST /api/run {argv}` returns `{runId}` or 409 `busy`. WebSocket `run` messages have the phases `started`, `event` and `finished`, and the stub never sends `event`.
- **D4 allowlists** live in `server/dots.ts`.
- **D5 shared UI**, the command bar, and `run()` on the client.

Those shapes do not change here. This change adds an executor, two endpoints and one client-to-server WebSocket message.

### Cross-change assumptions

These match the artifacts of `cli-events` (design D2) and `sudo-askpass` (design, observer mapping). Task 1.1 re-checks them against those changes as merged:

- `dots <cmd> --events` writes NDJSON to stdout. Every line has an `event` field. The first line is `{"event":"started","schema":"dots/events@1","command":...,"run_id":<journal run id or null>,"dots_version":...}`. The last line is always `{"event":"result","report":<the --json envelope>,"exit":<code>}`. Unknown event types are ignored by consumers.
- Event names follow the engine `Observer` (`crates/dots-engine/src/apply.rs`): `planned`, `batch-started`, `batch-finished`, `phase-started` (`{phase: files|settings|services, total}`), `file-done`, `setting-done`, `service-done`, `hook-started`, `hook-done`, `shim-done`, `check-done` (for `todo check`) and `output` (`{step, line, truncated?}`). Step ids are `batch:<n>`, `hook:<pkg>/<event>` and `file:<pkg>:<dst>`.
- `--events` implies `--no-input`. The plan is confirmed by `--yes`.
- From `sudo-askpass`: `--with-sudo` works without a terminal. It first checks `sudo -n true`, then uses askpass (the system dialog), and emits `sudo` events: `{state: "prompting", method}`, then one of `{state: "authorized", method}` (method `cached|terminal|askpass`), `{state: "denied", method, reason: "declined"}` or `{state: "skipped", reason, steps[], hint}`, where `hint` is the hand-off command (`dots <command> --sudo-only`). Without `sudo-askpass` merged, `cli-events` alone emits only `prompting` (terminal) and `skipped` (derived from the report); the view handles both.
- `--events` is accepted by `apply`, `upgrade`, `restore` and `todo check`.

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

`output` events are coalesced per run every 50 ms into one `event` of type `output-batch` (`{lines:[{step, line, truncated?}]}`). This is a server-side envelope type and is documented as such. Other events are forwarded immediately. This keeps a chatty `brew` from sending thousands of WebSocket frames per second.

### R3. Event log and reattach

- Each run keeps its messages in memory: started, events and finished. Output lines are capped at 20,000 per step; when the cap is hit, the oldest are dropped and a `truncated` marker records how many. The full output is always in dots' own run logs. The server keeps the last 10 runs.
- New client-to-server WebSocket message: `{type: "attach", runId}`. The server replays that run's log to that client, then streams it live. The client sends `attach` when it opens `/runs/<id>` and again after every reconnect.
- `GET /api/runs/active` returns `{runId, argv, startedAt} | null`, and `GET /api/runs/<id>` returns the run's summary (argv, phase, exit) or 404. On load the shell checks for an active run to show the indicator. Both are read-only GETs, and they need the token.

### R4. Stop

`POST /api/run/<id>/stop` sends SIGINT to the run's process group (on Windows, a `CTRL_BREAK_EVENT` to the child's group). If the process is still alive 10 s later, a second Stop sends SIGTERM. The view shows "Stopping…" until `finished` arrives. Exit 130 is shown as "Interrupted", not as a failure.

### R5. Plan, confirm, run

1. Button: Apply (`apply [targets]`) or Upgrade (`upgrade <pkg>…|--all`).
2. Query `plan [targets] --json` or `upgrade … --dry-run --json` through the query API (allowlisted as reads). Render it grouped by phase (packages by provider batch, files, settings, services, hooks), with sudo steps marked.
3. While the dialog is open, an `invalidate` that covers the plan's key refetches it, and if the step list differs the dialog shows "The plan changed". Confirm is disabled until the refetch lands.
4. Confirm sends `run(["apply", …targets, "--yes", …(includeSudo ? ["--with-sudo"] : [])])` and navigates to `/runs/<id>`.

Allowlist patterns added in `server/dots.ts`:
- `apply [<name>…] --yes [--with-sudo]`
- `upgrade (<name>…|--all) --yes [--with-sudo]`
- `restore <run-id> --yes`
- `todo check`

`--sudo-only` is not offered in the page, since it is the terminal hand-off.

### R6. Client run model

`app/runs/model.ts` is a pure reducer from events to a Solid store: phases with totals (from `planned` and `phase-started`), steps keyed by id with state, duration and output range, current step, sudo state (from `sudo` events, including `skipped` with its steps and hint), and the result. Being pure, it is tested with recorded event streams. The view renders steps in a virtualized list. Output for a step renders in a virtualized monospace pane, with ANSI escapes stripped (`--color never` should make that a no-op). Auto-scroll pauses when the user scrolls up. `prefers-reduced-motion` turns off spinners and leaves one state change per row.

### R7. Header and title

The shell header gets Apply, Upgrade and an active-run chip. These are added to the shell layout component, not to any panel, so the panel changes don't conflict with this one. While a run is active, `document.title` becomes `▶ 7/23 apply — dots`, and `✓`/`✗` when it ends. The run summary links to `/history/<run>` when `started.run` is set (that route belongs to `web-activity-panels`, and the link works once it lands).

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
