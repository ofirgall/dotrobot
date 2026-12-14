# Proposal

## Why

`web-foundation` runs actions through a stub that waits for `dots <cmd> --json` to finish: an apply or upgrade that takes minutes shows nothing until it ends, can't be stopped from the page, and can't run steps that need sudo. With `--events` (change `cli-events`) and non-terminal sudo (change `sudo-askpass`), the page can show a run as it happens. Applying and upgrading are the main reasons to open dots at all, so this is where the web UI has to be at its best.

## What Changes

- **Plan first:** Apply and Upgrade (global buttons in the shell header, and the per-package and per-bundle buttons the panels offer) first show the plan (`dots plan --json`, or, for an upgrade, the packages `dots outdated --json` lists (`dots upgrade` has no preview)), grouped by phase, with the steps that need sudo marked. Nothing runs until the user confirms. If the data changes while the plan is open, the plan is fetched again and the page says it changed.
- **Live run view:** after confirming, the page opens the run's own address (`/runs/<id>`) and shows it as it happens. This includes progress for each provider batch, file, setting, service and hook; the live output of the running step; elapsed time; and a final summary with a link to the run in History.
- **Stop:** a Stop button interrupts the run (SIGINT). The run ends the way an interrupted `dots apply` does, and the page says so.
- **Sudo:** a checkbox in the plan includes the steps that need sudo. The page shows whether sudo was already authorized, whether the system password dialog is showing, or whether the steps were skipped. Skipped steps come with a copyable `dots apply --sudo-only` command for a terminal. No password field ever appears in the page.
- **Reattach:** a run continues when its page is closed or reloaded. Opening `/runs/<id>` again, or any page while a run is active, shows it from the start with its progress so far. The header shows that a run is active.
- **Run executor:** `apply`, `upgrade`, `restore` and `todo check` run with `--events`; quick actions keep the `--json` executor. The run API and the WebSocket messages keep the shapes `web-foundation` defined, and use the `event` phase it reserved.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `web-ui`: adds the plan-before-run flow, the live run view, stopping, sudo handling, reattaching to a running run, and the global Apply/Upgrade actions. (`web-ui` is created by `web-foundation`; this delta adds to it.)

## Impact

- `web/server/runs.ts`: the events executor (spawns `dots <argv> --events`, parses NDJSON, batches output lines, keeps an in-memory event log per run, SIGINT on stop), `POST /api/run/<id>/stop`, `GET /api/runs/active`, and a WebSocket `attach` message from client to server.
- `web/server/dots.ts`: run allowlist patterns for `apply`/`upgrade` with `--yes`, `--with-sudo` and targets, plus `restore` and `todo check`.
- `web/app/`: the `runs/` route and its views (plan dialog, run view, summary), Apply/Upgrade buttons in the header, an active-run indicator, and progress in the tab title.
- Depends on `web-foundation` (contracts D5–D7), `cli-events` (`--events`, `dots/events@1`) and `sudo-askpass` (sudo events and the `--with-sudo` path without a terminal). Archive it after all three.
