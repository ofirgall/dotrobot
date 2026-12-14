# Design

## Context

See proposal.md for motivation. Constraints from the codebase:

- `dots ui` already follows "parity with the CLI": it only sees `Report`s (`crates/dots-tui/src/backend.rs`) and runs `dots` commands. The web UI keeps that contract, but across a process boundary: the server spawns the `dots` binary.
- Report cost measured on a real setup (229 packages): `status --all` is served from the CLI's cache (~0s, ~200 KB JSON); `todo`, `log`, `facts`, `sources` take 0.15–0.4s (process start plus repo load); `doctor` 1.3s; `outdated` 7s (network).
- Releases ship one binary per target (`install.sh` unpacks `dots-<target>.tar.gz`), and `cargo install` is also used. Anything the web UI needs at run time, other than Bun, must be inside that binary.
- Every command already has a JSON Schema in `schemas/` generated from `dots-core/src/commands.rs`.

This change also fixes the contracts that four wave-2 changes build against in parallel: `web-inventory-panels`, `web-activity-panels` (panel registry, query and run APIs, edit hook), `web-runs` (run API and its WebSocket messages) and `web-editor` (edit hook). Those contracts are spelled out in D5–D8 and must not change shape after this change merges.

## Goals / Non-Goals

**Goals:**
- A local server and app that start in under a second and show cached data at once.
- Fixed, documented contracts for panels, runs and editing.
- Security good enough that a page on another site, or another local user's process without the token, cannot run anything.

**Non-Goals:**
- Remote access, multiple users, TLS. (Through an SSH tunnel it works, but is not designed for.)
- Server-side rendering, SEO, offline/PWA.
- Live run progress (`web-runs`), editing (`web-editor`), and every panel except Home (`web-inventory-panels`, `web-activity-panels`).
- A long-running `dots` RPC process. Spawning per query is fast enough with caching (see Risks).

## Decisions

### D1. Layout and toolchain

```
web/
  package.json          bun workspace root; devDeps only (solid-js 1.9, @solidjs/router 0.16,
                        babel-preset-solid + @babel/core, json-schema-to-typescript, typescript)
  bunfig.toml           registers the Solid JSX plugin for the bundler, dev server and tests
  server/               Bun server (TypeScript)
    main.ts             args, Bun.serve, routes
    security.ts         host/origin/token checks, CSP header
    dots.ts             spawn `dots`, allowlists, base flags
    cache.ts            query cache, in-flight sharing, concurrency limit
    watch.ts            fs watchers -> invalidation
    runs.ts             run API (one at a time)
    edit.ts             edit API (stub, D8)
  app/                  SolidJS single-page app
    index.html          entry (Bun HTML import)
    main.tsx            router, providers
    lib/api.ts          query(), run(), openEditor(), ws client
    lib/types.gen.ts    generated from ../schemas (gitignored)
    lib/states.ts       shared state vocabulary (symbol + word)
    panels/registry.ts  D5
    panels/<id>/        one folder per panel
  scripts/gen-types.ts  schemas/*.schema.json -> app/lib/types.gen.ts (one `<Cmd>Report`
                        per schema, the whole envelope; `StatusAll` = `StatusReport`)
  scripts/solid-plugin.ts  Bun plugin compiling Solid JSX with Babel (`bun-plugin-solid` 1.0
                        cannot parse JSX in `.tsx` and has no default export)
  test/                 bun test suites (server + app logic)
  dist/                 build output (gitignored)
```

- **SolidJS** for fine-grained reactivity: a refetched 200 KB status updates only the rows whose data changed (`reconcile` from `solid-js/store`, keyed by item name). Alternatives: Svelte 5 (close second, more config with Bun), React 19 (largest runtime, re-render model).
- **Bun's own bundler and dev server** (HTML imports, `bun --hot`), no Vite. One tool for install, bundle, dev, test and run.
- **Client-only SPA.** Nothing needs server rendering on localhost.
- **Bun >= 1.2** because HTML imports and `Bun.serve` routes need it. `dots web` checks `bun --version`.

### D2. Build, embed, unpack

- `crates/dots-cli/build.rs`: when `bun` is on PATH and `DOTS_WEB_SKIP` is unset, it runs `bun install --frozen-lockfile` and `bun run build` in `web/` (which runs `gen-types` then `bun build` for the app and the server), and packs `web/dist/` into one archive in `OUT_DIR`. The archive is embedded with `include_bytes!`. Without Bun, it embeds an empty archive and sets a cfg so `dots web` reports `web-not-built`. `rerun-if-changed` covers `web/` sources and `schemas/`.
- `DOTS_WEB_REQUIRED=1` (set in the release workflow) makes `build.rs` fail when Bun is missing or the build fails, so no release ships without the UI.
- The server is bundled too (`bun build server/main.ts --target bun`), so all dependencies are inside `dist/` and nothing is installed at run time.
- At launch, `dots web` unpacks to `<data>/web/<version>-<content-hash>/` unless that directory already exists with a matching marker file. Unpacking writes to a temp directory and renames it into place, so two launches cannot see a half-written app. Older directories are removed on success.
- Alternative considered: ship `web/` next to the binary in the tarball. Rejected because it breaks `cargo install` and can drift from the binary's version.

### D3. Launch (`dots-cli/src/web.rs`)

1. Refuse `--json` (64). Check Bun (`bun-missing`, `bun-too-old`) and the embedded bundle (`web-not-built`).
2. Look for a running instance: `<state>/web/<scope>.json` (scope = hash of repo root, machine config and home, as in the TUI snapshot key), mode 0600, holding `{pid, port, token, version}`. If the pid is alive and `GET /api/health` with the token answers with the same version, open its address and exit 0. Otherwise remove the record.
3. Make a 256-bit token from the OS RNG.
4. Exec `bun <dir>/server.js --dots <current_exe> --port <p|0> --token-fd 3 --record <path> --version <v> [--open] -- <base flags>` (exact interface below). The token goes over an inherited pipe (fd 3), not argv, so other users cannot read it from the process list. On Windows, where fd passing differs, it goes through an environment variable instead.
5. The server binds, writes the record, prints the address on stderr, and opens the browser (`open` / `xdg-open` / `start`) unless `--no-open` was given. On SIGINT/SIGTERM it removes the record and exits 0.

Launcher/server interface, exactly (both sides follow it):

- argv: `bun <dir>/server.js --dots <exe> --port <n> --record <path> --version <dots version> (--token-fd 3 | --token-env DOTS_WEB_TOKEN) [--open] -- <base flags>`. `--port 0` means a free port. `<dots version>` is `CARGO_PKG_VERSION` (e.g. `1.2.0`). Base flags are `--home <p>`, `--machine-config <p>`, `--offline`, each only when given to `dots web`; the server appends them to every `dots` child.
- Token: 64 lowercase hex chars. On fd 3 it is written with no newline and the write end closed; the server reads fd 3 to EOF and trims. On Windows the launcher sets `DOTS_WEB_TOKEN` in the child's environment and passes `--token-env DOTS_WEB_TOKEN`.
- Record (written by the server after binding, created with mode 0600, parent dirs created; removed on SIGINT/SIGTERM): `{"pid": <server pid>, "port": <n>, "token": "<hex>", "version": "<dots version>"}`.
- `GET /api/health` (Bearer token) answers `{"version": "<dots version>", "dots": "<exe path>"}`.
- Address line on stderr: `dots web: http://127.0.0.1:<port>/#t=<token>`.
- Errors the server reports itself (e.g. `port-in-use`) go to stderr in the CLI's human error format, and it exits 1.

`dots web` stays in the foreground (on Unix it `exec`s Bun; on Windows it waits for the child and forwards its exit code).

### D4. Security

- Bind `127.0.0.1` only.
- Every request: Host must equal `127.0.0.1:<port>` or `localhost:<port>`, else 403. If an Origin header is present it must equal `http://<host>`, else 403.
- `/api/*` needs `Authorization: Bearer <token>`. `/ws` needs the WebSocket subprotocol `dots.<token>`, because browsers cannot set headers on WebSocket requests. Comparison is constant-time. Static assets and `index.html` need no token, because they hold no data.
- The token reaches the page in the fragment `#t=<token>`. The app moves it to `sessionStorage` and removes it from the address bar (`history.replaceState`), so it does not end up in bookmarks or screenshots.
- CSP on HTML responses: `default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self' ws://127.0.0.1:<port> ws://localhost:<port>; frame-ancestors 'none'; base-uri 'none'; form-action 'none'`. Plus `X-Content-Type-Options: nosniff` and `Referrer-Policy: no-referrer`.
- Allowlists (`server/dots.ts`): the query and run APIs match the argv against per-command patterns (command, allowed subcommands and flags, positional shapes). Unknown argv gives 400 `command-not-allowed`. Each later change that adds a panel action adds its pattern there.
- Commands run with `--json --no-input --color never` and the base flags. The server never passes argv through a shell.

### D5. Panel registry (contract for wave 2)

`app/panels/registry.ts` lists all nine panels from the start; each entry points at its folder:

```ts
export type PanelDef = {
  id: "home" | "bundles" | "packages" | "files" | "todo"
    | "history" | "sources" | "machine" | "overrides";
  title: string;
  path: string;                       // "/packages"; sub-routes under path + "/*"
  order: number;                      // nav order, 1..9 (also the 1-9 keyboard shortcuts)
  attention: (s: StatusAll) => number; // computed from the shared `status --all` query
  component: () => Promise<{ default: Component }>; // lazy import of panels/<id>/index.tsx
};
```

- In this change, every panel except `home` is `panels/<id>/index.tsx` exporting `<NotBuiltYet />`. A wave-2 change replaces only its own panels' folders and their `attention` functions, so the two panel changes never edit the same file.
- Panels get data only through `query()` (D6), and act only through `run()` (D7) and `openEditor()` (D8).
- Shared UI building blocks (`app/ui/`): list with sections and keyboard navigation, details layout, state badge (symbol + word), age stamp ("3 min ago", stale styling), command bar showing the last action's command line and headline, confirm dialog with "no" as the default, error sentence with code. Wave-2 panels use these.

### D6. Query API and cache (contract)

- `POST /api/query` `{argv: string[], refresh?: boolean}` returns `{key, report, fetchedAt, stale, exit}`. `report` is the command's JSON envelope unchanged. `key` is the argv joined with NUL.
- Server cache: an in-memory map keyed by argv. A hit returns at once. An entry marked stale is returned with `stale: true`, and a background refetch starts. In-flight queries for the same key are shared. At most 4 `dots` children run at once, and the rest queue.
- Client: `query(argv)` returns a Solid resource backed by a client cache with the same keys. It refetches when the server invalidates the key and the resource is in use, or on `refresh()`. Store updates use `reconcile` so only changed rows re-render.
- The startup queries (`status --all`, `todo`, `log`, `doctor`) are fetched by the server as soon as it starts, before any page asks.

Client signature, as implemented in `app/lib/api.ts`: `query<R extends Report = Report>(argv: readonly string[]): Query<R>`, where `Query<R>` is a callable accessor returning `Answer<R> | undefined` (`Answer` is the `QueryResponse` with a typed `report`; it is a Solid store, so reads are fine-grained) with `readonly loading: boolean`, `readonly error: ApiFailure | undefined` and `refresh(): Promise<void>`. It is resource-like rather than a `createResource`, because a `createResource` throws when read in an error state and hides its value while refetching, and the page must keep the last data visible during refetches and errors. When the server answers from a stale entry (`stale: true`) it sends `invalidate` for that key once the background refetch has stored the new entry, so the client needs no polling.

### D7. Run API and WebSocket messages (contract; `web-runs` replaces the stub)

- `POST /api/run` `{argv: string[]}` returns `{runId}`, or 409 `{code: "busy", runId}` while another run is active.
- WebSocket `/ws`, server to client, JSON messages:

```ts
type ServerMsg =
  | { type: "hello"; version: string; dots: string }
  | { type: "invalidate"; keys: string[] | "all" }
  | { type: "run"; runId: string; phase: "started"; argv: string[] }
  | { type: "run"; runId: string; phase: "event"; event: unknown }   // used by web-runs
  | { type: "run"; runId: string; phase: "finished"; exit: number; report: Report };
```

- Stub in this change: the run executes `dots <argv> --json --no-input` and sends `started` and `finished`, never `event`. The client `run(argv)` returns a promise of the finished message and updates the command bar. `web-runs` swaps the executor for `--events` and adds the `event` phase; panels and messages keep their shape.
- After every finished run the server invalidates `"all"`.

Client signature: `run(argv: readonly string[]): Promise<Finished>`, where `Finished` is the `finished` message (`{type: "run", runId, phase: "finished", exit, report}`). It resolves also for a failing command, and rejects with `ApiFailure` (`code` `busy` with status 409 and `runId`, `command-not-allowed`, or `unreachable`).

### D8. Edit hook (contract; `web-editor` replaces the stub)

- Client: `openEditor(target: EditTarget, mode?: "here" | "external")`, where `EditTarget` is the `dots edit` target string (`ghostty`, `ghostty:config/macos`, a bundle name, an override address, a todo id, `machine`).
- Server: `POST /api/edit/open`, `POST /api/edit/read`, `POST /api/edit/write`. In this change all three answer 501 `{code: "edit-not-available"}`, and the client shows "Editing is not available yet". `web-editor` implements them on top of `dots edit`.

Client signature: `openEditor(target: EditTarget, mode?: "here" | "external"): Promise<void>` with `type EditTarget = string`; it POSTs `{target, mode}` (`mode` defaults to `"here"`) to `/api/edit/open`, shows the 501 notice and resolves, and rejects with `ApiFailure` for any other failure.

### D9. Invalidation (`server/watch.ts`)

- Watch, recursively, the repo root (ignoring `.git` except `HEAD` and `refs`, and `target/`), `<state>/` (only `state.json`, `journal.jsonl` and `todo` state) and the machine config, with `fs.watch`. The repo root comes from `dots roots --json` at start; no report carries the state dir or the machine config path, so the server derives them from `--home` / `--machine-config` and the environment the same way `Dirs::resolve` in dots-core does.
- Changes are debounced for 150 ms, then every cache entry except `outdated` is marked stale, and `invalidate: "all"` is sent. `outdated` is network-bound and only refreshes on demand, or when the lock file changes.
- This is deliberately coarse: telling which reports a file change affects would mean re-implementing dots' model in TypeScript. Refetch cost stays low because only queries in use are refetched, and `status` is cached by the CLI itself.

### D10. Tests

- `bun test` (in `web/test/`): security (host, origin, token, method, CSP header), allowlists, cache sharing and the concurrency limit, invalidation debounce, the run lock. These use a fake `dots` script that records argv and prints canned reports.
- Rust (`crates/dots-cli/tests/web.rs`): `--json` refusal, `bun-missing` via an empty PATH, `web-not-built` via a build cfg test hook, the running-instance record (stale pid ignored), the port range usage error.
- Smoke test (CI on Linux and macOS, when Bun is present): start `dots web --no-open --home <fixture>`, read the address, call `/api/health` and `/api/query status --all` with the token, check a request without the token gets 401, then stop it with SIGINT and check exit 0.

## Risks / Trade-offs

- [Per-query process start (~0.1–0.4s) makes first views slower than the in-process TUI] → Server-side cache, startup prefetch, stale-while-revalidate and in-flight sharing. If this is still too slow, a later change can add a long-running `dots` RPC mode that reuses `CliBackend`, without changing the API.
- [Coarse invalidation refetches more than needed] → Only queries in use refetch, and the CLI's own caches keep `status` cheap. Finer invalidation can come later.
- [Bun on PATH is a new runtime dependency] → Only `dots web` needs it, with clear `bun-missing` / `bun-too-old` errors.
- [`build.rs` running Bun makes `cargo build` slower and depend on the network the first time (`bun install`)] → `DOTS_WEB_SKIP=1` to opt out. The lockfile is frozen, and Bun's cache makes later builds fast.
- [Embedding grows the binary] → The built bundle is about 300 KB compressed.
- [A local process running as the same user can read `<state>/web/*.json` and get the token] → It runs as the user and could run `dots` directly anyway. The record is 0600, so other users can't read it.
- [`fs.watch` recursion differs between platforms (Linux inotify limits)] → Bun's recursive `fs.watch` is used. On a watcher error the server falls back to polling the state files every 2s, and logs it.

## Migration Plan

Additive. A new command, a new directory and CI steps. Rolling back means removing the command. No state migrations.

## Open Questions

- Default port: a random free port (current choice) or a fixed default such as 7979. This can change later without affecting the contracts.
