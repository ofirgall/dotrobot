# Spec Delta

## MODIFIED Requirements

### Requirement: Repository layout
A dots repo SHALL be a git repository containing:
- `dots.toml` at its root;
- optionally `dots.lock`, bundles under `bundles/`, packages under `packages/`, `overrides/`, `machines/<name>.toml`, `machines/<name>/overrides/` and `lib/`.

A package is a directory under `packages/` that holds a `package.toml`, at any depth. A bundle is a `*.toml` file under `bundles/`, at any depth. Folders between `packages/` (or `bundles/`) and the item are categories (see "Categories organize packages and bundles").

The package name SHALL equal its directory name.

#### Scenario: Package name mismatch
- **WHEN** `packages/fd/package.toml` declares `name = "fdx"`
- **THEN** loading fails with `schema-name-mismatch`, naming the file

#### Scenario: Name mismatch inside a category
- **WHEN** `packages/cli/fd/package.toml` declares `name = "fdx"`
- **THEN** loading fails with `schema-name-mismatch`, naming `packages/cli/fd/package.toml`

## ADDED Requirements

### Requirement: Categories organize packages and bundles
Under `packages/`, a directory without a `package.toml` SHALL be a category that dots descends into, at any depth. A directory with a `package.toml` SHALL be a package, and dots SHALL NOT look further inside it for packages. Under `bundles/`, every `*.toml` at any depth SHALL be a bundle named by its file stem. Directories whose names start with `.` SHALL be skipped.

#### Scenario: Nested package
- **WHEN** a repo has `packages/dev/rust/cargo-nextest/package.toml` declaring `name = "cargo-nextest"`
- **THEN** the repo has a package named `cargo-nextest`

#### Scenario: Nested bundle
- **WHEN** a repo has `bundles/desktop/mac.toml`
- **THEN** the repo has a bundle named `mac`

#### Scenario: Package directories are leaves
- **WHEN** `packages/ghostty/package.toml` exists and `packages/ghostty/themes/dark/package.toml` also exists
- **THEN** only `ghostty` is a package; `themes/dark` is part of the `ghostty` package's files

#### Scenario: Flat and categorized together
- **WHEN** a repo has both `packages/ripgrep/package.toml` and `packages/cli/fd/package.toml`
- **THEN** both `ripgrep` and `fd` load

#### Scenario: Empty category
- **WHEN** `packages/old/` holds no `package.toml` at any depth
- **THEN** dots warns `package-missing-manifest` naming `packages/old`, and every other package still loads

### Requirement: Categories do not affect identity
A package's or bundle's name SHALL be its only identity. Bundle members, `machine.toml` selections and excludes, `dots.lock`, addresses, overrides, the journal, upstream item ids and CLI arguments SHALL use the bare name and SHALL NOT mention categories. Moving an item to another category SHALL change nothing dots resolves, installs or records.

#### Scenario: Move between categories
- **WHEN** `packages/ripgrep/` is moved with `git mv` to `packages/cli/ripgrep/` and nothing else changes
- **THEN** `dots.lock` is unchanged, `bundles/base.toml` still lists `ripgrep`, and `dots plan` shows at most a relink of `ripgrep`'s own links (see "A move relinks quietly")

#### Scenario: Category is not addressable
- **WHEN** the user runs `dots why cli/ripgrep`
- **THEN** dots reports an unknown package, as for any name that does not exist

### Requirement: A move relinks quietly
A link or render destination whose symlink is exactly the target dots recorded for the same package and destination SHALL count as dots' own, even when the package's new path asks for another target. `dots plan` SHALL show it as an update with no backup and no `!!`. Such a relink alone SHALL NOT count as a config change, so it SHALL NOT restart the package's services.

#### Scenario: Relink after a move
- **WHEN** dots linked `~/.aerospace.toml` from `packages/aerospace/aerospace.toml`, and the package is then moved to `packages/mac/aerospace/`
- **THEN** `dots plan` shows `~/.aerospace.toml` as an update to the new target, with no backup and no conflict marker

#### Scenario: No restart for a move
- **WHEN** a package with a running service is moved to another category and its config files are unchanged
- **THEN** `dots plan` shows no restart for that service

#### Scenario: A foreign link is still a conflict
- **WHEN** `~/.aerospace.toml` is a symlink to a path dots never recorded for it
- **THEN** `dots plan` shows it as a replace with a backup, as before

### Requirement: Names are unique across categories
Two packages with the same name, or two bundles with the same name, in different folders SHALL fail to load with `duplicate-name`. The error SHALL name both paths. Neither item SHALL load.

#### Scenario: Duplicate package
- **WHEN** a repo has `packages/cli/fd/package.toml` and `packages/work/fd/package.toml`
- **THEN** loading fails with `duplicate-name`, naming both files

#### Scenario: Duplicate bundle
- **WHEN** a repo has `bundles/base.toml` and `bundles/linux/base.toml`
- **THEN** loading fails with `duplicate-name`, naming both files

### Requirement: Real paths in output
Every message, lint finding, provenance line and command output that names the file of a package or bundle SHALL use its real path in the repo, including its categories.

#### Scenario: Lint names the nested file
- **WHEN** `packages/dev/fd/package.toml` references an unknown tag
- **THEN** `dots lint` reports the finding at `packages/dev/fd/package.toml`

#### Scenario: Why shows the real path
- **WHEN** `bundles/desktop/mac.toml` lists `aerospace`, which lives at `packages/mac/aerospace/`
- **THEN** `dots why aerospace` names `bundles/desktop/mac.toml` and `packages/mac/aerospace/package.toml`

### Requirement: Upstream items are found by name
When dots reads a followed or copied source repo, it SHALL locate a package or bundle by name using the same category rules, wherever the item sits in that repo.

#### Scenario: Copy from a categorized upstream
- **WHEN** the source repo keeps `ghostty` at `packages/term/ghostty/` and the user runs `dots add pkg them:ghostty --copy`
- **THEN** dots copies that directory, and the copy's `[origin]` records `packages/term/ghostty` as the source path
