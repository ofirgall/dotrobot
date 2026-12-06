# link-watcher Specification

## Purpose
Lets applications that watch their config folder without following symlinks see edits made behind a dots `link`: a watcher process bumps the timestamp of the link itself whenever its source in the repo changes.

## Requirements

### Requirement: Watch set from the ownership ledger
`dots watch` SHALL watch exactly the owned `link` records in `<state>/files.json` that carry `poke = true`. For each one it SHALL watch the link's fully resolved source (through `<state>/active`), recursively when the source is a directory. Records without `poke`, and records of other modes, SHALL NOT be watched.

#### Scenario: Only poke entries are watched
- **WHEN** the ledger holds a poke link `~/.config/herdr-app` and a plain link `~/.config/ghostty/config`
- **THEN** `dots watch --list` shows only `~/.config/herdr-app` and its resolved source in the checkout

#### Scenario: No poke entries
- **WHEN** no record carries `poke`
- **THEN** `dots watch` watches nothing, keeps running and reloads when the ledger changes

### Requirement: Poke the link on a source change
When a path at or under a watched source is created, modified, removed or renamed, `dots watch` SHALL set the access and modification times of the corresponding link to now without following it (lutimes). It SHALL NOT relink, rewrite or follow the link, and SHALL NOT touch the source.

#### Scenario: Edit a linked file
- **WHEN** a poke entry links `~/.config/herdr-app/config.toml` and the user edits `packages/herdr-app/config.toml`
- **THEN** the link's own mtime moves forward, its target is unchanged, and `dots plan` and `dots verify` stay clean

#### Scenario: Edit inside a linked folder
- **WHEN** a poke entry links the directory `~/.config/herdr-app` and `packages/herdr-app/themes/dark.toml` changes
- **THEN** the link `~/.config/herdr-app` is poked

#### Scenario: Plain links are left alone
- **WHEN** the source of a link without `poke` changes
- **THEN** that link's timestamps are unchanged

### Requirement: Ignored paths
`dots watch` SHALL ignore events for any path with a `.git` component and for editor temporary files: names ending in `~`, `.swp`, `.swx` or `.tmp`, names starting with `.#`, vim's `4913` probe, and `.DS_Store`. An event that consists only of ignored paths SHALL NOT poke anything.

#### Scenario: Vim swap file
- **WHEN** only `packages/herdr-app/.config.toml.swp` changes under a watched source
- **THEN** no link is poked

#### Scenario: Git internals
- **WHEN** a watched source directory contains `.git/` and only files under it change
- **THEN** no link is poked

### Requirement: Grouped pokes
`dots watch` SHALL group events and poke each affected link once per quiet window of about 200 ms, however many events arrived for it in that window.

#### Scenario: Atomic save burst
- **WHEN** an editor writes a temp file, renames it over the source and changes its mode within 50 ms
- **THEN** the link is poked once, about 200 ms after the last event

### Requirement: Reload on ledger change
`dots watch` SHALL reload its watch set when `<state>/files.json` or the `<state>/active` link changes. Sources that are no longer in the set SHALL stop being watched, and new ones SHALL start being watched, without restarting the process.

#### Scenario: Entry removed
- **WHEN** a poke entry is removed from the repo and `dots apply` runs while `dots watch` is running
- **THEN** later edits to its former source poke nothing

#### Scenario: Entry added
- **WHEN** `poke = true` is added to an existing link and `dots apply` runs
- **THEN** `dots watch` starts poking that link without a restart

#### Scenario: Active root switched
- **WHEN** `dots use` points `<state>/active` at another checkout
- **THEN** the watcher watches the sources in the new checkout

### Requirement: Watcher robustness
A watched source that does not exist SHALL be skipped and retried at the next reload, with a warning on stderr. A link that is missing or no longer a symlink SHALL NOT be created or modified. A failure on one entry SHALL NOT stop the others. `dots watch` SHALL take no dots lock and SHALL never write `files.json`.

#### Scenario: Link replaced by a file
- **WHEN** the user replaced a poke link with a regular file, and its source then changes
- **THEN** the regular file is left untouched and the watcher keeps running

### Requirement: Built-in watcher service
dots SHALL run `dots watch` as a background service of its own, through the same manager machinery as package services (a launchd agent on macOS, `systemd --user` on Linux), with a unit dots generates and owns. Apply SHALL enable and start it while at least one desired entry has `poke`, and SHALL take it down and remove its unit when none does.

#### Scenario: First poke entry
- **WHEN** a repo gains its first `poke = true` entry and `dots apply` runs on macOS
- **THEN** a dots-owned LaunchAgent that runs `dots watch` is written, enabled and started after the files phase

#### Scenario: Last poke entry removed
- **WHEN** the last `poke` entry is removed and `dots apply` runs
- **THEN** the watcher service is stopped and disabled, and its unit is removed

#### Scenario: Repo without poke
- **WHEN** no entry has ever had `poke`
- **THEN** plan, apply and status show no watcher service

#### Scenario: Windows
- **WHEN** a poke entry is desired on Windows
- **THEN** the entry is linked and recorded, and status reports the watcher service as inert on this platform

### Requirement: Watcher service in status
`dots status` SHALL report the watcher service's state (`running`, `stopped` or `failed`) whenever it is desired or still owned, read with the same single call per manager as other services. A desired watcher that is not running SHALL make status not `ok`.

#### Scenario: Watcher crashed
- **WHEN** poke entries exist and the watcher service has failed
- **THEN** `dots status` shows the dots watcher as `failed`, and `dots apply` starts it again

### Requirement: Watch set listing
`dots watch --list` SHALL print the current watch set (each link and its resolved source, and whether the source exists) and exit 0. With `--json`, it SHALL print one `dots/watch@1` document. `--json` without `--list` SHALL be a usage error.

#### Scenario: JSON listing
- **WHEN** `dots watch --list --json` runs with one poke entry
- **THEN** stdout holds one `dots/watch@1` document with one entry naming `dst`, `src` and `exists`
