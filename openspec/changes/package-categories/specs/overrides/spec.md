# Spec Delta

## ADDED Requirements

### Requirement: Overrides are keyed by name, not category
In every override location, a package override SHALL be found at `packages/<name>/override.toml` and a bundle override at `bundles/<name>.toml`, where `<name>` is the item's name, whatever category the item sits in. Override locations SHALL NOT use categories. Moving an item between categories SHALL NOT orphan its overrides.

#### Scenario: Override of a categorized package
- **WHEN** `ghostty` lives at `packages/term/ghostty/` and `overrides/packages/ghostty/override.toml` sets `version = "1.2"`
- **THEN** the effective `ghostty` package has version `1.2`

#### Scenario: Machine override survives a move
- **WHEN** `~/.config/dots/overrides/packages/ripgrep/override.toml` exists and the repo moves `packages/ripgrep/` to `packages/cli/ripgrep/`
- **THEN** the override still applies, and `dots override list` reports no stale override
