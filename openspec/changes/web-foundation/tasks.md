# Tasks

## 1. Command surface

- [ ] 1.1 Add `web` to `COMMANDS` in `dots-core/src/commands.rs` next to `ui`, regenerate `schemas/dots-web.schema.json`, and verify the schema-sync test passes
- [ ] 1.2 Add `Cmd::Web { port: Option<u16>, no_open: bool }` to `dots-cli/src/cli.rs` with `override_usage = "dots web [--port <n>] [--no-open]"`, list it among the inspection commands in help, and verify `dots --help` lists it and `--port 70000` exits 64
- [ ] 1.3 Refuse `--json` for `web` with a `usage-error` report and exit 64, and verify with a test in `crates/dots-cli/tests/web.rs`
- [ ] 1.4 Add `web` (with `--port`, `--no-open`) to the completions and verify the completions tests and golden files pass
- [ ] 1.5 Record `web` in the CLI compat baseline and verify `cli_contract`/`json_contract` tests pass

## 2. Web project scaffold and build

- [ ] 2.1 Create `web/` (package.json, bun.lock, bunfig.toml with the Solid plugin, tsconfig, .gitignore for `dist/` and `app/lib/types.gen.ts`) and verify `bun install --frozen-lockfile` succeeds
- [ ] 2.2 Write `web/scripts/gen-types.ts` (schemas/*.schema.json -> `app/lib/types.gen.ts`) and verify `bun run gen-types` generates types for `status`, `todo`, `log`, `doctor`, and that `tsc --noEmit` passes
- [ ] 2.3 Add `bun run build` (gen-types, app bundle, server bundle with `--target bun` into `dist/`) and verify `dist/` holds `server.js`, `index.html` and assets, with no `node_modules` needed at run time
- [ ] 2.4 Add `crates/dots-cli/build.rs`: bundle when Bun is present and `DOTS_WEB_SKIP` is unset, embed the archive from `OUT_DIR`, set the `web-not-built` cfg otherwise, fail when `DOTS_WEB_REQUIRED=1` and the bundle is missing, and add `rerun-if-changed` for `web/` and `schemas/`. Verify that `cargo build` works both with Bun and with `DOTS_WEB_SKIP=1`
- [ ] 2.5 Document the web dev loop (`bun --hot server/main.ts --dots ../target/debug/dots`) and `DOTS_WEB_SKIP` in `web/README.md`, and verify the documented commands run as written

## 3. Launcher (`dots-cli/src/web.rs`)

- [ ] 3.1 Check Bun: `bun-missing` (exit 1, install hint) and `bun-too-old` (found and required versions), and verify with tests that set PATH to an empty dir or to a fake `bun` printing `1.1.0`
- [ ] 3.2 Report `web-not-built` when no bundle is embedded, and verify with a test build using `DOTS_WEB_SKIP=1`
- [ ] 3.3 Unpack the bundle to `<data>/web/<version>-<hash>/` (temp dir, rename, marker file, remove older dirs), and verify with a unit test that a second unpack is a no-op and that a half-written dir is replaced
- [ ] 3.4 Running-instance record `<state>/web/<scope>.json` (0600): reuse it when its pid is alive and `/api/health` answers with the same version, otherwise replace it. Verify with tests for a live record (opens it and exits 0) and a stale pid (ignored)
- [ ] 3.5 Generate the 256-bit token, pass it on fd 3 (an environment variable on Windows), exec `bun server.js` with `--dots <current_exe>`, the port, the record path, the open flag and the base flags (`--home`, `--machine-config`, `--offline`). Verify with a fake `bun` that records argv and fds
- [ ] 3.6 Document `dots web` in the README (requirements, flags, security model, `bun-missing`), and verify the README examples match `dots web --help`

## 4. Server core

- [ ] 4.1 `server/main.ts`: parse the arguments, read the token from fd 3 or the environment, `Bun.serve` on 127.0.0.1 (a free port or `--port`; `port-in-use` exits 1), serve `index.html`/assets, write the record, print the address on stderr, open the browser unless `--no-open`, and remove the record and exit 0 on SIGINT/SIGTERM. Verify with a bun test that starts it on port 0 and stops it
- [ ] 4.2 `server/security.ts`: Host check, Origin check, Bearer token and WebSocket subprotocol token (constant-time), 405 for non-POST on actions, CSP and the other headers. Verify with bun tests for each 401/403/405 case and the exact CSP header
- [ ] 4.3 `server/dots.ts`: spawn `dots` without a shell, adding `--json --no-input --color never` and the base flags; the query and run allowlists; 400 `command-not-allowed`. Verify with bun tests using the fake `dots` (allowed argv passes, `remove x` refused, base flags appended)
- [ ] 4.4 `server/cache.ts`: cache keyed by argv, stale-while-revalidate, in-flight sharing, at most 4 children, `refresh` adds `--refresh` where the command accepts it, and startup prefetch of `status --all`, `todo`, `log` and `doctor`. Verify with bun tests (two concurrent queries give one spawn; the fifth query waits)
- [ ] 4.5 `POST /api/query` and `GET /api/health` (version, dots path), and verify the response shape against the D6 contract with a bun test
- [ ] 4.6 `server/watch.ts`: watch the repo, state files and machine config (paths from `dots roots --json`/`facts --json`), debounce 150 ms, mark entries stale (not `outdated`, unless the lock file changed), and send `invalidate`, with a polling fallback on watcher errors. Verify with a bun test that touches a file in a temp repo and expects one `invalidate` within 1s
- [ ] 4.7 `server/runs.ts`: `POST /api/run`, one run at a time (409 `busy`), the stub executor with `--json`, `run` started and finished messages, and `invalidate: "all"` after a run. Verify with bun tests for busy, the finished message shape, and the invalidation
- [ ] 4.8 `server/edit.ts`: `/api/edit/open|read|write` answering 501 `edit-not-available`, and verify with a bun test
- [ ] 4.9 WebSocket `/ws` with the subprotocol token, a `hello` message, and a broadcast to all clients. Verify that a client with a wrong token is refused and a valid one receives `hello`

## 5. App shell

- [ ] 5.1 `app/main.tsx` with the router, the token handling (fragment to `sessionStorage`, then `replaceState`), and the "server not reachable" banner with reconnect and refetch. Verify with an app logic test for the token and a manual check that stopping the server shows the banner and restarting it recovers
- [ ] 5.2 `app/lib/api.ts`: `query()` resource with the client cache and `reconcile`, invalidation handling, `refresh()`; `run()`; `openEditor()` (shows "Editing is not available yet" on 501). Verify with bun tests against a fake WebSocket and fetch
- [ ] 5.3 `app/panels/registry.ts` with all nine panels and the `NotBuiltYet` placeholder for every panel but `home`, plus navigation with attention counts (hidden at zero), deep links and the 1–9 shortcuts. Verify with a test that the navigation is built from the registry and that `/packages` loads directly
- [ ] 5.4 Shared UI in `app/ui/`: section list with keyboard navigation, details layout, state badge from `lib/states.ts` (symbol + word, matching the terminal state vocabulary), age stamp and stale styling, command bar, confirm dialog with "no" as the default, error sentence with code. Verify the state badge with a test that checks every state has a symbol and a word
- [ ] 5.5 Light and dark themes from `prefers-color-scheme`, with no inline styles or scripts (CSP-clean). Verify that the browser console reports no CSP violations on load

## 6. Home

- [ ] 6.1 Home from `status --all`, `todo`, `log` and `doctor`: the headline, then problems (load and lint errors with file and line, failed steps of the last apply, doctor failures), updates and bundles behind, todos left, files needing attention, and the ok count, leaving out empty sections. Verify with app tests on canned reports (all good; mixed attention)
- [ ] 6.2 Broken repo: Home lists the load errors, and the other panels show the load error. Verify with a canned report that has a load error
- [ ] 6.3 Each section shows how old its data is, and stale data is styled as stale. Verify with a test using an old `fetchedAt`

## 7. CI, release and integration

- [ ] 7.1 Add `oven-sh/setup-bun` to `ci.yml` (all OSes), run `bun test` and `tsc --noEmit` in `web/`, and verify CI passes
- [ ] 7.2 Add Bun and `DOTS_WEB_REQUIRED=1` to `release.yml`, and verify a release dry run produces binaries where `dots web --help` works and the bundle is present
- [ ] 7.3 Smoke test (Linux and macOS): `dots web --no-open --home <fixture>`, read the address, `/api/health`, `/api/query status --all` with the token, 401 without it, then SIGINT gives exit 0. Verify it passes in CI
- [ ] 7.4 Manual check against a real repo: `dots web` opens Home in under 1s with prefetched data, editing a `package.toml` in an editor updates the page within 1s, and a second `dots web` opens the same server

## Workflow follow-up

- Archive this change before archiving `web-inventory-panels`, `web-activity-panels`, `web-runs` or `web-editor`, since their `web-ui` deltas add to the spec this change creates.
