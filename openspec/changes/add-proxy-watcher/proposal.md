# Proposal

## Why

Apps that hot-reload by watching their config folder miss edits made behind a dots `link`. macOS FSEvents and Linux inotify report a change at the file's real path, which is inside the repo, not at the symlink. A watcher that does not follow symlinks never sees the edit, whether the entry links a file or a whole folder. herdr-app watching `~/.config/herdr-app` is the known case. A manual check confirmed the fix: bumping the link's own timestamp with `touch -h <dst>` (`lutimes`, nothing is relinked) makes the app see a change at the link path and reload. `dots verify` and `dots plan` stay clean, because they compare only the link target.

## What Changes

- **`poke = true` on a `[[files]]` entry** (opt-in, per entry). It is valid only when the effective mode is `link`. On any other mode it is a schema error, and `dots lint` reports it as `poke-not-link`. Apply records the flag on the entry's record in `<state>/files.json`, even when the link itself is unchanged.
- **`dots watch`**: a new foreground command. It reads `files.json`, recursively watches the real source of every poke entry (the `notify` crate), and ignores `.git/` and editor temp files. It groups changes over about 200 ms, then bumps the timestamp of each affected link with `lutimes`. It reloads its watch set when `files.json` or `<state>/active` changes, which happens after `apply` and `use`. `dots watch --list [--json]` prints the watch set.
- **A built-in background service** runs `dots watch` through the existing `dots-services` machinery: a launchd agent on macOS, a `systemd --user` unit on Linux. dots generates and owns its unit. Apply enables it while at least one desired entry has `poke`, and takes it down through the normal orphan teardown when none does. `dots status` shows its state like any other service. On Windows it is inert (out of scope). Built-in services use the owner name `@dots`, so package names starting with `@` are now rejected.
- Docs and contracts: the package schema (`defs.rs`), the command JSON schemas (`dots/watch@1`, plus additive `poke` and service-row fields where they appear), README, `docs/commands.md`, `docs/errors.md` (generated from `dots-core`) and CHANGELOG.
- Tests built on the testkit: an edit under a poke entry bumps the link's timestamp, links without `poke` are left alone, and a removed entry stops being watched.

## Capabilities

### New Capabilities
- `link-watcher`: the `dots watch` process and its background service. It decides which links get poked, how source events map to links, what is ignored, how events are grouped, how the watch set is reloaded, and when the service is enabled and reported.

### Modified Capabilities
- `file-management`: `[[files]]` gains `poke`, valid only for `link`, and recorded in the ownership ledger.
- `repo-schema`: the package schema accepts `poke` in `[[files]]`, lint rejects it on non-link entries, and package names cannot start with `@`.
- `cli-surface`: the command tree and signature table gain `watch`.
- `services`: besides package-declared services, dots manages one built-in service of its own (the link watcher). It is enabled from desired state, not from a `[service]` table.

## Impact

- **Code**:
  - `dots-model`: `FileEntry.poke` and the schema entry in `defs.rs`.
  - `dots-files`: `ResolvedFile.poke`, `Record.poke` (additive, `skip_serializing_if` false, so `LEDGER_SCHEMA` stays 1), and a ledger refresh for unchanged links.
  - `dots-services`: support for a dots-generated unit.
  - `dots-cli`: the `watch` handler, the built-in service in `services_phase.rs`, `status`, and lint.
  - `dots-core`: the error code, the command entry and the schema.
- **Dependencies**: `notify` (new workspace dependency), and the `fs` feature of `rustix` for `lutimes`.
- **Compatibility**: everything is additive. Ledgers without `poke` read as `false`. Repos that never use `poke` see no new service and no change in output.
- **Platforms**: macOS and Linux. On Windows, `poke` parses and is recorded, the service is reported as inert, and `dots watch` exits with a clear message.
- **Note**: the request asked to follow the repo's `AGENTS.md` conventions, but there is no `AGENTS.md` (or `CLAUDE.md`) in the repository. This change follows the conventions the repo shows instead: the prior OpenSpec changes, the generated `docs/errors.md` and schemas, and the CHANGELOG style.
