# Spec Delta

## ADDED Requirements

### Requirement: Poke flag on link entries
A `[[files]]` entry SHALL accept `poke = true | false` (default `false`). It SHALL be valid only when the entry's effective mode, after platform tables and overrides, is `link`. `poke` SHALL NOT change what is linked, the drift state, `plan` or `verify`. It only asks the link watcher to bump the link's timestamp when its source changes.

#### Scenario: Poke on a link
- **WHEN** `packages/herdr-app/package.toml` declares `src = "herdr-app"`, `dst = "~/.config/herdr-app"`, `poke = true`
- **THEN** apply links the folder exactly as without `poke`, and the entry is watched

#### Scenario: Poke on another mode
- **WHEN** an entry declares `mode = "render"` and `poke = true`
- **THEN** loading the package fails with `poke-not-link`, naming the file and line

#### Scenario: Override changes the mode
- **WHEN** a repo override turns a `poke = true` link entry into `mode = "copy"`
- **THEN** the effective entry fails with `poke-not-link`

### Requirement: Poke recorded in the ledger
Apply SHALL record `poke` on the entry's record in `<state>/files.json`, and SHALL update that record when only `poke` changes, even though the link is unchanged and the plan shows no file step for it. A record without `poke` SHALL read as `false`. The ledger schema version SHALL stay unchanged.

#### Scenario: Flag added to an existing link
- **WHEN** `poke = true` is added to a link that is already in place and `dots apply` runs
- **THEN** the link is not rewritten, and its record in `files.json` now has `"poke": true`

#### Scenario: Flag removed
- **WHEN** `poke` is removed from that entry and `dots apply` runs
- **THEN** the record no longer carries `poke`

#### Scenario: Older ledger
- **WHEN** `files.json` was written by a dots without this change
- **THEN** it loads, every record reads `poke = false`, and no watcher service is planned on that account
