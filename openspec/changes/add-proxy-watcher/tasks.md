# Tasks

## 1. Schema and model: `poke` on `[[files]]`

- [ ] 1.1 Add `poke: bool` to `dots_model::FileEntry` and `("poke", Ty::Bool)` to `FILE_ENTRY` in `defs.rs`. Make sure overrides merge it like the other scalar keys. Verify: a `dots-model` test parses `poke = true`, and `poke = "yes"` fails with `schema-wrong-type` at the right line.
- [ ] 1.2 Reject package names starting with `@` (`schema-name-mismatch` with a hint that the prefix is reserved). Verify: a `dots-model` loader test with `packages/@dots/package.toml`.
- [ ] 1.3 Register `poke-not-link` in `dots-core::errors` (message names package, dst and mode; hint says that `poke` applies only to `link`; provenance `file`, `line`), and regenerate with `cargo run -p dots-core --example gen-errors-doc`. Verify: `cargo test -p dots-core --test generated` passes, and `docs/errors.md` has the new section.
- [ ] 1.4 Carry `poke` into `ResolvedFile` and `FileStep` in `dots-files` (`resolve_entry`, `build_step`), and fail the entry with `poke-not-link` when the effective mode is not `link`. Verify: `dots-files` tests cover a link with poke, render+poke failing, and an override that turns a poke link into copy and fails.
- [ ] 1.5 Report `poke-not-link` from `dots lint` (exit 1). `poke = false` on any mode stays silent. Verify: a `dots-cli` lint test asserts the code, the exit status and the hint for copy+poke, and no finding for render with `poke = false`.

## 2. Ledger: record `poke`

- [ ] 2.1 Add `poke` to `dots_files::Record` with `#[serde(default, skip_serializing_if = "is_false")]`, and set it in `ops::write`. Verify: `dots-cli/tests/compat.rs` goldens are unchanged and `LEDGER_SCHEMA` stays 1. A ledger written by an older dots loads with `poke = false`.
- [ ] 2.2 After the file steps, sync the `poke` of unchanged desired link records whose flag differs, with one load and one save (D2), without adding a plan action. Verify: a `files_apply.rs` test adds `poke = true` to an existing link, `dots plan` shows nothing to do, `dots apply` leaves the link inode unchanged, and `files.json` gains `"poke": true`. Removing the flag drops it again.
- [ ] 2.3 Document `poke` in README (files section) and in the `[[files]]` reference in ARCHITECTURE.md: when to use it, link-only, and keep it on config-only sources. Verify: `cargo test -p dots-cli --test readme` passes.

## 3. `dots watch`

- [ ] 3.1 Add the `notify` workspace dependency, and the `fs` feature to `dots-cli`'s `rustix`. Verify: `cargo build -p dots-cli` passes on macOS, and the Linux docker build passes (`make` target used by CI).
- [ ] 3.2 Write the pure core in a new `dots-cli/src/watch.rs`: build the watch set from the ledger (link + poke, canonical source, `exists`), `is_ignored`, `affected` by longest prefix including nested entries, and a `Batcher` with a 200 ms window driven by an injected `Instant`. Verify: unit tests for the ignore list (`.git/`, `~`, `.swp`, `.swx`, `.tmp`, `.#x`, `4913`, `.DS_Store`), a file entry vs a directory entry, nested entries, a burst grouped into one poke, and two windows giving two pokes.
- [ ] 3.3 Write the loop: `notify` recursive watches on the sources plus a non-recursive watch on `<state>/` for `files.json` and `active`; reload with watch/unwatch diffing; poke via `utimensat(SYMLINK_NOFOLLOW)` only when `dst` is still a symlink; warnings for missing sources; SIGINT/SIGTERM exit 0; no lock taken; never writes. Verify: covered by 3.5.
- [ ] 3.4 Wire up the CLI: `dots watch [--list]` in `cli.rs`, help among the file commands, completions, `--json` only with `--list` (otherwise `usage-error`), `not-implemented` on Windows. Register `dots/watch@1` in `dots-core::commands` and regenerate `schemas/dots-watch.schema.json`. Verify: `cli_contract.rs` and `json_contract.rs` pass with the new command, `completions.rs` goldens are updated, and `dots watch --json` exits 64.
- [ ] 3.5 Write `dots-cli/tests/watch.rs` (macOS and Linux) with the testkit sandbox. It spawns `dots watch` against an applied repo and polls link mtimes with a timeout, and asserts that: (a) editing the source of a poke file entry bumps the link's own mtime and leaves `readlink` unchanged, with `dots plan --check` and `dots verify` clean; (b) editing inside a poke directory link pokes the directory link; (c) a plain link's mtime is unchanged; (d) after removing the poke entry and running `dots apply`, edits to its old source poke nothing; (e) adding `poke` and applying starts poking without a restart; (f) a `.swp` write pokes nothing; (g) `--list --json` validates against the schema. Verify: `cargo test -p dots-cli --test watch` passes locally and in CI.
- [ ] 3.6 Document `dots watch` in `docs/commands.md` (what it pokes, the ignore list, latency notes, inotify limit hint, `--list`). Verify: the doc's examples match `dots watch --help` output.

## 4. Built-in watcher service

- [ ] 4.1 In `dots-services`, render the generated units: a launchd plist (`dev.dots.watch`, `ProgramArguments` with the absolute exe and `watch`, `RunAtLoad`, `KeepAlive`, log path) and a systemd `dots-watch.service` (`ExecStart`, `Restart=on-failure`), both carrying the `Dirs`-relevant environment. Verify: `dots-services` unit tests with goldens for both units.
- [ ] 4.2 In `services_phase.rs`, add the `@dots:watch` service when any desired resolved file has `poke` on macOS or Linux. Write the unit to `<state>/gen/@dots/`, deploy it as a `copy` file of owner `@dots`, fingerprint it with the unit hash, and mark it inert on Windows (D6). Verify: `settings_services.rs` (fake `launchctl`) asserts that the first poke entry writes the plist and runs bootstrap/enable/kickstart after the files phase, that a repeat apply is a no-op, and that a changed exe path restarts it once.
- [ ] 4.3 Teardown: verify through the existing orphan path. A `settings_services.rs` test removes the last poke entry, and apply runs bootout/disable, removes the plist, and `services.json` forgets `@dots:watch`. A package named `dots` with its own `[service]` stays independent.
- [ ] 4.4 Status: show the `dots watcher` row (running/stopped/failed) when it is desired or owned, read in the same single `launchctl print` call, and make status not `ok` when it is desired but not running. Verify: a `status_inventory.rs` test with a fake failed state shows `failed`. The `dots/status@1` schema validates, and a repo without poke has no row (golden unchanged).
- [ ] 4.5 Document the service in `docs/commands.md` (status section) and README: how to see it, logs, and how to stop it by hand when downgrading. Verify: `readme` test passes.

## 5. Release notes and integration

- [ ] 5.1 Add a CHANGELOG entry under v1.1.0 (unreleased): `poke`, `dots watch`, the built-in service, `poke-not-link`, the reserved `@` prefix, `dots/watch@1`, and the downgrade note. Verify: entry present, in the style of neighbouring entries.
- [ ] 5.2 Run the full suite: `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, and the Linux docker tests. Verify: all green, and `openspec validate add-proxy-watcher --strict` passes.
- [ ] 5.3 Manual check on this Mac with herdr-app: set `poke = true` on its link, `dots apply`, confirm that `dots status` shows the watcher running, and that editing `packages/herdr-app/...` hot-reloads the app. Verify: observed reload, noted in the PR description.

## Workflow follow-up

- Archive the change with `/opsx:archive` after review and merge.
