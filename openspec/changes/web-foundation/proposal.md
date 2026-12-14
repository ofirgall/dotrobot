# Proposal

## Why

`dots ui` is the only way to browse and act on a whole setup at once, and it lives in a terminal: no deep links, no side-by-side views, no rich diffs or graphs, and nothing to leave open in a browser tab that updates as the machine changes. A local web UI gives the same data and actions a richer surface. This change lays the foundation every web feature builds on, so the panels, the live run view and the editor (later changes) can be built in parallel against fixed contracts.

## What Changes

- New command `dots web [--port <n>] [--no-open]`. It requires `bun` (>= 1.2) on PATH and fails with a hint when it is missing or too old; nothing else in `dots` needs Bun.
- The web app (a Bun server plus a browser single-page app) is built by `dots-cli`'s build script when Bun is available at build time and embedded in the `dots` binary. `dots web` unpacks it once per version under the data dir and runs it with `bun`. A binary built without Bun says so instead of starting.
- The server is local-only: it listens on 127.0.0.1, requires a per-launch token, checks Host and Origin, accepts actions only as POST, and serves a strict Content-Security-Policy.
- The server never reads or writes the setup itself. Every query is a `dots <cmd> --json` child; every action is a `dots` command. Queries are cached, de-duplicated and refetched when files change: the server watches the repo, the state dir and `machine.toml`, and tells open pages over a WebSocket which data went stale.
- A second `dots web` while one is running for the same repo and machine opens the running one instead of starting another.
- The browser app: a shell with navigation for Home, Bundles, Packages, Files, Todo, History, Sources, Machine and Overrides, with attention counts, and a working Home dashboard. The other panels are placeholders that later changes fill in.
- Contracts that wave-2 changes build on, defined and stubbed here: the panel registry, the run API (stub runs commands with `--json`, no live progress) and the edit hook (stub reports editing as not available yet).
- Client types are generated from `schemas/*.schema.json`, so a change in a CLI report's shape fails the web build.
- CI and release builds install Bun; a release build fails if the web bundle is missing.

## Capabilities

### New Capabilities

- `web-ui`: the local web interface: launching it, where it may listen and who may talk to it, how it gets data and runs commands, live invalidation, the app shell, Home, and the extension points the panels, run view and editor plug into.

### Modified Capabilities

- `cli-surface`: the command tree gains `web` with the signature `dots web [--port <n>] [--no-open]`.

## Impact

- `dots-core`: `commands.rs` gains `web` (and its schema `schemas/dots-web.schema.json`, for the usage-error report).
- `dots-cli`: `cli.rs` (the `Web` command), a new `web.rs` (find and check Bun, unpack the bundle, the running-instance record, exec), a new `build.rs` that bundles `web/` with Bun when present, completions, help grouping.
- New top-level `web/` directory: Bun server (TypeScript), SolidJS app, `bun test` suites, type generation from `schemas/`.
- CI (`ci.yml`) and release (`release.yml`) workflows install Bun.
- Docs: README section for `dots web`.
- New runtime dependency, for `dots web` only: `bun` >= 1.2 on PATH. New build-time dependency, optional: Bun for building the bundle.
- Later changes that depend on this one: `web-inventory-panels`, `web-activity-panels`, `web-runs`, `web-editor`. Their `web-ui` deltas apply on top of this change's, so this change is archived first.
