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

The server prints its address on stderr. Under `bun --hot` it serves the app from `dist/`, so
rebuild with `bun run build` after changing `app/`.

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
