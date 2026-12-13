# Spec Delta

## ADDED Requirements

### Requirement: Inventory carries repo paths
In `dots status --all --json`, each package item that comes from the repo SHALL carry `path`, its repo-relative directory, and each bundle SHALL carry `path`, its repo-relative file, categories included. Items with no definition in the repo (unmanaged, orphans) SHALL NOT carry `path`.

#### Scenario: Nested package and bundle
- **WHEN** `ripgrep` lives in `packages/cli/ripgrep/` and bundle `mac-desktop` in `bundles/mac/mac-desktop.toml`
- **THEN** the `ripgrep` item has `"path": "packages/cli/ripgrep"` and the `mac-desktop` bundle has `"path": "bundles/mac/mac-desktop.toml"`

#### Scenario: Unmanaged item
- **WHEN** a brew formula is installed that no package declares
- **THEN** its item has no `path`

### Requirement: Unselected packages in the inventory
`dots status --all --json` SHALL include an `unselected` list: every package defined in the repo that no bundle used on this machine reaches, each with its `name` and `path`. These packages are not inventory items and do not change `counts`. Human output is unchanged.

#### Scenario: Linux-only bundle on a Mac
- **WHEN** `packages/desktop/linux/hyprland/` is only in bundle `linux`, which this Mac does not use
- **THEN** `unselected` has `{"name": "hyprland", "path": "packages/desktop/linux/hyprland"}` and `items` has no `hyprland`
