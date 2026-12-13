# repo-schema Specification

## Purpose
Defines the layout of a dots repository and the schemas of its TOML files (`dots.toml`, bundles, packages, `machine.toml`). It also defines the strict, versioned parsing rules that make a typo an error instead of silently doing nothing.

## Requirements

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

### Requirement: Self-contained packages
Every path a package references SHALL resolve inside its own directory. A `//`-prefixed repo-root path SHALL be accepted only with a lint warning, and SHALL block `add --copy` of that package.

#### Scenario: Escaping path
- **WHEN** a package file entry uses `src = "../shared/x"`
- **THEN** loading fails with `path-escapes-package`

### Requirement: Strict versioned parsing
Every schema file SHALL declare `schema = 1`. Parsing SHALL reject:
- unknown keys (with a "did you mean" hint);
- wrong value types;
- unsupported schema numbers.

Each error SHALL report `file:line:column`.

#### Scenario: Future schema
- **WHEN** a package declares `schema = 2`
- **THEN** loading fails with `schema-unsupported`, and the hint names the dots version that supports it

### Requirement: Repo manifest dots.toml
`dots.toml` SHALL accept these keys:
- `schema`, `requires_dots`, `name`
- `[priority.<platform-key>]` lists
- `[tags]` (name → description, optional `recommended`)
- `[paths]` (per-platform path variables)
- `[platforms.<key>] parent`
- `[providers.<id>]` (user-defined providers)
- `[provider.<id>]` (built-in provider options)
- `[settings.<pkg>]` (repo-scope setting values)
- `[[upstream]]`
- bundle `recommended` markers

#### Scenario: dots version too old
- **WHEN** `requires_dots = ">=0.3"` and the binary is 0.2.1
- **THEN** every command except `--version` and `doctor` fails with `dots-too-old`

### Requirement: Bundle schema
A bundle file SHALL accept these keys:
- `schema`, `description`
- `include` (other bundles)
- `packages` (names, or `{name, when}` entries)
- `[settings.<pkg>]`
- `recommended`
- `[platform."<key>"]` tables

The resolved package set SHALL be a set. A package included through several paths SHALL be included if any path's condition is true.

#### Scenario: Duplicate inclusion
- **WHEN** both `cli` and `base` list `ripgrep`
- **THEN** the package set contains `ripgrep` once, and `dots why ripgrep` shows both paths

### Requirement: Package schema
A package file SHALL accept these keys:
- `schema`, `name`, `description`, `when`
- `bin`/`bins`, `version`, `requires`, `after`, `conflicts`, `replaces`, `prefer`, `providers_only`
- `[providers.<id>]`, `[[files]]`, `[settings.<key>]`, `[env]`, `[hooks]`, `[integrity]`, `integrity`
- `[platform."<key>"]`
- `[origin]` (written by dots only)

A package with no `[providers]` table SHALL be treated as supported by every provider in the priority list, unless `providers_only = true`.

#### Scenario: Minimal package
- **WHEN** `packages/ripgrep/package.toml` contains only `schema`, `name` and `bin = "rg"`
- **THEN** it resolves with the first available provider in the platform priority list

#### Scenario: Hand-written origin
- **WHEN** a user edits `[origin]`
- **THEN** `dots lint` reports `origin-modified`, because `origin` is an identity field

### Requirement: Machine file
`~/.config/dots/machine.toml` SHALL accept these keys:
- `root`, `profile`, `bundles`, `tags`, `exclude`, `platform_extra`
- `[facts]` overrides
- `[settings.<pkg>]`

This file SHALL never be read from or written into the repo.

#### Scenario: Excluded package
- **WHEN** `exclude = ["spotify"]` and a selected bundle lists `spotify`
- **THEN** `spotify` is not installed, and `status --all` shows it as `excluded`

### Requirement: Committed machine profiles
When `machine.toml` sets `profile = "<name>"`, or the hostname matches `machines/<name>.toml`, that profile SHALL be applied first. The local `machine.toml` SHALL override it key by key.

#### Scenario: Profile plus local tweak
- **WHEN** the profile lists bundles `[base, cli]` and `machine.toml` sets `bundles = { add = ["gaming"] }`
- **THEN** the effective bundles are `base, cli, gaming`

### Requirement: Lint
`dots lint` SHALL check without changing anything:
- schemas;
- unknown tags, facts and platform keys;
- fragment collisions;
- `//` escapes;
- script packages that have no `check`;
- directives in strict JSON;
- links to files that contain directives;
- stale and redundant overrides.

It SHALL exit 1 on errors and 0 when there are only warnings.

#### Scenario: Unknown tag
- **WHEN** a condition references `tag = "wrok"` and `[tags]` declares `work`
- **THEN** lint fails with `unknown-tag` and suggests `work`

### Requirement: Poke in the package schema
The `[[files]]` table of a package file, and of an override, SHALL accept a boolean `poke`. A non-boolean value SHALL be `schema-wrong-type`.

#### Scenario: Wrong type
- **WHEN** an entry declares `poke = "yes"`
- **THEN** parsing fails with `schema-wrong-type` at that line

### Requirement: Lint rejects poke outside link
`dots lint` SHALL report `poke = true` on an entry whose effective mode is not `link` as the error `poke-not-link`, naming the package, the `dst`, the mode and the file and line. It SHALL exit 1. `poke = false` on any mode SHALL NOT be reported.

#### Scenario: Poke on a copy
- **WHEN** an entry has `mode = "copy"` and `poke = true`
- **THEN** `dots lint` exits 1 with `poke-not-link`, and its hint says that `poke` applies only to `link` entries

#### Scenario: Poke false on a render
- **WHEN** an entry has `mode = "render"` and `poke = false`
- **THEN** lint reports nothing for it

### Requirement: Package names do not start with @
A package name SHALL NOT start with `@`, because names starting with `@` are reserved for dots' own built-in owners (such as the `@dots` services). A package directory whose name starts with `@` SHALL fail to load with `schema-name-mismatch`. The hint SHALL say that the `@` prefix is reserved.

#### Scenario: Reserved prefix
- **WHEN** a repo has `packages/@dots/package.toml`
- **THEN** loading fails with `schema-name-mismatch` and the hint says that `@` is reserved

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
