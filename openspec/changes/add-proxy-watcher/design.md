# Design

## Context

See proposal.md for the problem. These facts about the code today shape the approach:

- A `link` record in `<state>/files.json` (`dots_files::ledger::Record`) stores `dst` and `link_target`, and the target goes through `<state>/active` (file-management: "Links go through the active root"). The real source is found by resolving `link_target`. Records do not store `src` separately.
- `ops::plan_in` turns an `Ok` link into `Action::Unchanged`, and `ops::apply` returns early for `Unchanged`, so the record is never rewritten. A flag recorded only by `write()` would never reach links that already exist.
- `dots-services` handles package `[service]` tables: `services_phase::services_for` builds `Service`s, `unit_entry` links the package's unit as an owned file, `services.json` remembers what dots enabled, and `plan_teardown` takes down orphans. `config_hash` fingerprints restart a service when its inputs change.
- `docs/errors.md` and `schemas/*.schema.json` are generated from `dots-core` (`cargo run -p dots-core --example gen-errors-doc`), and `dots-core/tests/generated.rs` checks that they are current. The package schema lives in `dots-model/src/defs.rs` (`FILE_ENTRY`).
- `files.json` is frozen at `LEDGER_SCHEMA = 1` by `dots-cli/tests/compat.rs`.
- The repo has no `AGENTS.md`. The conventions followed here come from the existing code and the earlier OpenSpec changes.

## Goals / Non-Goals

**Goals:**
- No cost for anyone who does not use `poke`: no new service, no change in output, and no new crate on hot paths other than `dots watch`.
- The watcher acts only on links dots owns and has flagged. It never writes repo content or the ledger.

**Non-Goals:**
- Windows support (lutimes on symlinks, junctions and hardlinks behave differently). `poke` is recorded but inert there.
- Poking `render`/`copy` outputs. Those dsts are real files or links into `gen/`, and dots rewrites them on apply, which already produces an event at the dst.
- Watching application-owned paths (`reverse`).
- Per-entry debounce settings, or poking individual files inside a linked directory.

## Decisions

### D1. The watcher reads the ledger, not the repo
`dots watch` builds its set from `files.json` records with `mode = link` and `poke = true`. It resolves `link_target` with `canonicalize` (which follows `<state>/active` into the checkout).
- *Why*: the ledger is what is actually deployed on this machine, after conditions, platforms and overrides. Loading the repo would need the whole resolve pipeline and facts in a long-lived process, and would run ahead of apply.
- *Alternative*: resolve the repo at startup. Rejected: it is slower, it could poke links that apply has not made yet, and every repo edit would need a reload.

### D2. Record `poke` even when the link is unchanged
`Record` gains `#[serde(default, skip_serializing_if = "is_false")] poke: bool`. `ResolvedFile` and `FileStep` carry `poke`. After the file steps run, the files phase updates the `poke` of every desired link record whose step was `Unchanged` and whose flag differs (one ledger load and save). This is not a plan action, so `plan` stays clean, as the file-management delta requires.
- *Alternative*: treat a `poke` difference as `Action::Update`. Rejected: it would show a no-op relink in `plan`, `plan --check` would fail for a metadata change, and the link would be rewritten for no reason.
- `skip_serializing_if` keeps every existing ledger byte-identical and leaves `LEDGER_SCHEMA` at 1, so the compat golden does not change.

### D3. Validation lives in the model and lint
`FILE_ENTRY` gets `("poke", Ty::Bool)`. The check that `poke` is only on `link` runs on the effective entry, after platform tables and overrides, where the mode is known: `resolve_entry` refuses it with `poke-not-link`, and `lint_cmd` reports the same code. `poke-not-link` is registered in `dots-core::errors` with message, hint and provenance (`file`, `line`), and `docs/errors.md` is regenerated.

### D4. Event pipeline
`notify::recommended_watcher` (FSEvents on macOS, inotify on Linux) in recursive mode on each canonical source. Events go into a channel, and the main loop:
1. drops paths with a `.git` component or an editor-temp name (the spec's list, in one `is_ignored(&Path)`);
2. maps each path to the dsts whose canonical source equals it or is an ancestor of it (a sorted `Vec<(PathBuf src, Vec<PathBuf> dst)>` searched by longest prefix, so nested poke entries both get poked);
3. adds those dsts to a pending set and pushes back a deadline (`now + 200ms`);
4. at the deadline, for each pending dst, `symlink_metadata` checks that it is still a symlink, then calls `rustix::fs::utimensat(CWD, dst, [now, now], AtFlags::SYMLINK_NOFOLLOW)`.

The pipeline is a pure `Batcher { pending, deadline }` driven by a caller-supplied `Instant`, plus `affected(set, path)`, so unit tests need no real filesystem events.
- *Why rustix*: it is already a `dots-cli` dependency (adding the `fs` feature). `filetime` would be an extra crate for one call.
- *Why not `notify-debouncer-full`*: the grouping is about 20 lines when written by hand, and the debouncer's rename tracking is not needed (any event under the source is enough).
- *Feedback loops*: lutimes changes the link's own inode, never its target. A link's real location (`canonicalize(parent).join(name)`) can still sit inside another watched source: nested poke entries, or a cycle through plain directory links. Then a poke would produce an event that pokes again. Each entry therefore records its real location at reload, and events at exactly those paths are ignored. *Rescan*: an FSEvents rescan or an inotify overflow (events lost) pokes every link once. *Recreated sources*: a watch whose root disappears is dropped, and missing sources are retried every few seconds.

### D5. Reloading
The watcher also watches `<state>/` non-recursively. An event naming `files.json` or `active` triggers a reload. `files.json` is replaced by `atomic_write`, so rename events also count. The reload builds the new set, calls `unwatch` on sources that left it and `watch` on new ones, and keeps the pending pokes for dsts that are still in the set. A source that does not exist is kept in a missing list and retried at the next reload, with one stderr warning per reload.

### D6. The built-in service
`services_phase` adds a synthetic `Service { package: "@dots", name: "watch", manager, enabled: true, running: true, unit: Some(<generated>) }` when any desired resolved file has `poke` and the OS is macOS or Linux. On Windows it adds the service to the `inert` list that `status_rows` already returns.
- **Unit**: rendered from a template in `dots-services`. For launchd it is a plist with label `dev.dots.watch`, `ProgramArguments = [<current_exe>, "watch"]`, `RunAtLoad`, `KeepAlive`, `ProcessType = Background`, and `StandardErrorPath = <state>/logs/watch.log`. For systemd it is `dots-watch.service` with `ExecStart=<current_exe> watch` and `Restart=on-failure`. Both set the environment variables that `Dirs::resolve` reads (`HOME` and any `DOTS_*_DIR` or `XDG_*_HOME` in effect), so the agent finds the same state dir as the apply that wrote it.
- **Placement**: the unit text is rendered in memory at plan time and carried as inline content of a `copy`-mode `ResolvedFile` of package `@dots`; nothing is written to the state directory, and only apply writes the file, into the manager's unit directory, so the ledger owns it and removing it is the normal stale-file removal. The unit is added or removed only together with its service: a `--files-only` run (`dots use`, `dots try`) leaves it, and `services.json`, alone. A real file is used rather than a link, because launchd treats symlinked plists in `LaunchAgents` inconsistently. The ledger copy hash detects edits.
- **Restart on change**: the fingerprint for `@dots:watch` in `services.json` is the hash of the unit text, which embeds the exe path. Upgrading or moving the dots binary changes the hash and restarts the service once, through the existing `config_changed` path.
- **Teardown**: when nothing desires `poke`, the service is not in the declared set, so `Ledger::orphans` yields `@dots:watch` and `plan_teardown` stops and disables it. The files phase removes the unit as stale. No new code path is needed.
- *Why `@dots`*: package names come from directory names, and a user may well have a `dots` package that installs dots itself. `@` never appears in package names in practice. Lint will reject a package directory starting with `@`, so the name stays reserved without taking `dots`.
- *Alternative*: a hidden `packages/dots-watch` injected into the resolution. Rejected: it would show up in `status --all` and in `why`, and in every place packages are listed.

### D7. Status and JSON
Service rows already exist in `dots status` and in `dots/status@1`. The watcher row uses the display name `dots watcher` and package `@dots`. The status schema's package field already accepts any string, so the change is additive. `dots watch --list --json` emits `dots/watch@1`: `{ entries: [{ dst, src, exists }] }`. It is registered in `dots-core::commands`, and `schemas/dots-watch.schema.json` is generated.

### D8. Process behaviour
`dots watch` installs a SIGINT/SIGTERM handler with the existing `ctrlc` dependency and exits 0. It takes no dots lock, because apply holds the lock for a long time and the watcher only reads. It logs one line per poke batch to stderr (`poked 2 links`) at the default verbosity, and logs per dst with `-v`.

## Risks / Trade-offs

- [FSEvents coalesces or delays events by up to about 1 s under load] → Pokes may lag, but they are never lost: the watcher's latency adds to FSEvents' own latency. The 200 ms window is a floor, not a promise. The docs say so.
- [inotify watch limits (`fs.inotify.max_user_watches`) on large linked trees] → On `ENOSPC`, log once with the sysctl hint and keep watching what fits. A recursive watch on a config folder is usually small.
- [A linked directory with app runtime files (sockets, logs) inside the repo, ARCHITECTURE P6] → Every write the app makes pokes its own link, and the app may then reload repeatedly. → Document that `poke` belongs on config-only sources, and keep the ignore list fixed in v1. A per-entry ignore setting can come later if needed.
- [The service runs a dots binary that is later deleted] → launchd and systemd report `failed`, status shows it, and the next `apply` rewrites the unit with the new path (D6 restart on change).
- [Apps that react to an mtime change at the symlink but re-read only if the content hash changed] → This is the app's choice, outside dots' control. The poke is harmless.
- [Ledger refresh for unchanged links adds a ledger write to apply] → It is done only when some `poke` flag differs, and as one save.

## Migration Plan

Everything is additive. Older ledgers read `poke = false`, and repos without `poke` change nothing. Rollback: remove `poke` from the entries and run `dots apply`, which takes the service down. An older dots binary ignores the extra record field. It would not tear down a running watcher, so the CHANGELOG notes `launchctl bootout gui/$UID/dev.dots.watch` / `systemctl --user disable --now dots-watch` for anyone who downgrades.

## Open Questions

- The exact launchd label (`dev.dots.watch`) and log location can be adjusted during implementation without changing the specs.
