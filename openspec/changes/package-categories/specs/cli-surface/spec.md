# Spec Delta

## ADDED Requirements

### Requirement: Category flag on commands that create items
`dots add` (with `--copy`) and `dots eject` SHALL accept `--category <path>`, which places a new package at `packages/<path>/<name>/` and a new bundle at `bundles/<path>/<name>.toml`. `<path>` SHALL be one or more `/`-separated folder names, none empty, `.`, `..` or starting with `.`. Otherwise the command fails with exit 64. These flags extend the `add` and `eject` rows of the signature table.

#### Scenario: Copy into a category
- **WHEN** the user runs `dots add pkg them:ghostty --copy --category term`
- **THEN** the package is written to `packages/term/ghostty/`

#### Scenario: Invalid category
- **WHEN** the user runs `dots add pkg them:ghostty --copy --category ../x`
- **THEN** the exit code is 64 and the error names `--category`

### Requirement: New items default to the flat category
When a command creates a new package or bundle in the repo and `--category` is not given, the item SHALL be written under the category `flat`: `packages/flat/<name>/` or `bundles/flat/<name>.toml`. A command that rewrites an item that already exists in the repo (such as `dots pull` refreshing a copy) SHALL keep the item's current location.

#### Scenario: Copy without a category
- **WHEN** the user runs `dots add pkg them:ghostty --copy`
- **THEN** the package is written to `packages/flat/ghostty/`

#### Scenario: Eject without a category
- **WHEN** the user runs `dots eject bundle:cli` for a followed bundle
- **THEN** the bundle is written to `bundles/flat/cli.toml`

#### Scenario: Existing copy keeps its place
- **WHEN** `ghostty` was copied earlier and now lives at `packages/term/ghostty/`, and `dots pull` merges a newer version into it
- **THEN** it is rewritten in `packages/term/ghostty/`
