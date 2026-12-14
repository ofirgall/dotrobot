# dots web

The local web UI behind `dots web`: a Bun server (`server/`) and a SolidJS single-page app (`app/`).
Run from `web/`. Needs Bun >= 1.2.

```sh
bun install --frozen-lockfile   # dependencies (dev only, nothing is installed at run time)
bun run build                   # gen-types, then bundle the app and the server into dist/
bunx tsc --noEmit               # type check
bun test                        # tests
```

`bun run gen-types` writes `app/lib/types.gen.ts` from `../schemas/*.schema.json` (one
`<Cmd>Report` type per command; `StatusAll` is the `status --all` report). The file is generated and
gitignored; `build` runs it first.

## Dev loop

```sh
cargo build -p dots-cli                        # the `dots` binary the server calls
bun run build                                  # the app the server serves
bun --hot server/main.ts --dots ../target/debug/dots
```

The server prints its address (with the access token) on stderr. Without `--token-fd` or
`--token-env` it makes a random token, so the dev loop needs none; a `--hot` reload keeps the port and
token. It serves the app from `dist/`, so rebuild with `bun run build` after changing `app/`. Base
flags for the `dots` children go after `--`, e.g. `-- --home /tmp/h --offline`.

## Server

`dots web` runs `server.js` as specified in design D3 (`--dots --port --record --version
--token-fd 3|--token-env <var> [--open] -- <base flags>`).

- `server/security.ts` Host/Origin/token checks and headers; `dots.ts` spawning and the allowlists
  (`QUERY_ALLOWLIST`, `RUN_ALLOWLIST`: a new action is one `Pattern` entry); `cache.ts` the query
  cache; `watch.ts` invalidation; `runs.ts` the run lock and the (swappable) executor; `edit.ts` the
  edit stub.
- Wire types shared with the app (query, run, WebSocket messages, errors) are in
  `app/lib/wire.ts`; import them with `import type`. `fetchedAt` is milliseconds since the epoch.
- A child that prints no JSON document gives 502 `report-invalid` (not cached); a child that cannot
  be started gives 502 `dots-unavailable`.
- `createServer(options)` in `server/main.ts` starts a server in-process (the tests use it).

## Build output

`dist/` holds `server.js` (the server with all its dependencies bundled), `index.html` and the
app's assets. It runs without `node_modules`: `bun dist/server.js` serves the files next to it.

## Embedding in `dots`

`cargo build -p dots-cli` runs `bun install --frozen-lockfile` and `bun run build` here (via
`crates/dots-cli/build.rs`), packs `dist/` into the binary and silences Bun's output unless the build
fails. Without Bun on PATH, or without this directory, the binary is built without the web UI and
`dots web` reports `web-not-built`.

- `DOTS_WEB_SKIP=1` skips the web build (faster Rust-only iteration).
- `DOTS_WEB_REQUIRED=1` turns a missing Bun, a failed build or `DOTS_WEB_SKIP` into a build error.
  Release builds set it.
