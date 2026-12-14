# Spec Delta

## Purpose

Lets a person or a program edit the files dots reads (package and bundle definitions, package files, overrides, manual actions and the machine file) by name, with dots resolving the path, detecting concurrent changes and reporting lint problems in the saved file.

## ADDED Requirements

### Requirement: Edit targets
`dots edit <target>` SHALL resolve:
- a package name to its `package.toml`;
- `<pkg>:<relpath>` to that file inside the package directory;
- a bundle name to its `.toml`;
- an override address to its override file;
- a todo id `<pkg>/<id>` to its manual-action markdown;
- `machine` to the machine file.

#### Scenario: Package file
- **WHEN** `dots edit ghostty:config/macos --json` runs and `ghostty` lives at `packages/term/ghostty/`
- **THEN** `path` is `<root>/packages/term/ghostty/config/macos`

#### Scenario: Todo id
- **WHEN** `dots edit karabiner/permissions --json` runs
- **THEN** `path` is the package's `manual/permissions.md`, and `kind` is `todo`

### Requirement: Unknown and ambiguous targets
A target that resolves to nothing SHALL fail with `edit-unknown-target` and a "did you mean" hint. A target that matches more than one kind SHALL fail with `edit-ambiguous-target`, naming each match, and `--kind package|file|bundle|override|todo|machine` SHALL select one.

#### Scenario: Package and bundle share a name
- **WHEN** a package and a bundle are both named `desktop` and `dots edit desktop` runs
- **THEN** it exits 1 with `edit-ambiguous-target`, and `dots edit desktop --kind bundle` opens the bundle

### Requirement: Paths stay inside the target
A `<pkg>:<relpath>` target SHALL resolve only to a path inside that package's directory after resolving `..` and symlinks; otherwise it SHALL fail with `edit-outside-target`. A target that resolves to a directory SHALL fail with `edit-unknown-target`.

#### Scenario: Escape attempt
- **WHEN** `dots edit ghostty:../../dots.toml --json` runs
- **THEN** it exits 1 with `edit-outside-target` and reads nothing

### Requirement: Followed items are read-only
A target that resolves into a followed upstream SHALL be refused with `edit-followed-item` for writing and for opening an editor. The hint SHALL name the override address to edit instead. Reading with `--json` SHALL be allowed and report `read_only: true`.

#### Scenario: Followed package
- **WHEN** `ghostty` comes from a followed upstream and `dots edit ghostty` runs
- **THEN** it exits 1 with `edit-followed-item`, and the hint suggests `dots edit pkg:ghostty`

### Requirement: Override targets are scaffolded
An override address SHALL resolve to the same file `dots override edit` uses, in the repo scope or, with `--machine`, the machine scope. When the file does not exist, opening an editor SHALL create it with the same scaffold, and remove it again if it is left unchanged.

#### Scenario: New override from the terminal
- **WHEN** `dots edit pkg:ghostty/setting:font_size` runs, no override exists, and the editor exits without changes
- **THEN** no override file remains, and the headline says no changes were made

### Requirement: Opening an editor
Without `--json` or `--write`, `dots edit` SHALL open the resolved file in `$VISUAL`, else `$EDITOR`, else `vi`, wait for it to exit, and report the path, whether it was created, and whether the repo still loads. A failing editor SHALL give `editor-failed`.

#### Scenario: VISUAL preferred
- **WHEN** `VISUAL=code --wait` and `EDITOR=vim` are set and `dots edit ghostty` runs
- **THEN** `code --wait <path>` is run

### Requirement: Reading as JSON
`dots edit <target> --json` SHALL open no editor and report `target`, `kind`, `path`, `exists`, `read_only`, `content`, `sha` (lowercase hex SHA-256 of the bytes, or null when the file does not exist) and `language` (`toml`, `markdown`, `json`, `yaml` or `text`, from the file name).

#### Scenario: Missing override
- **WHEN** `dots edit pkg:ghostty --json` runs and the override file does not exist
- **THEN** `exists` is false, `sha` is null, `content` is the scaffold, and no file is created

### Requirement: Text files only
Reading or writing SHALL be refused with `edit-not-text` when the file or the new content is not valid UTF-8, and with `edit-too-large` when either is larger than 1 MiB.

#### Scenario: Binary file
- **WHEN** `dots edit wallpaper:bg.png --json` runs
- **THEN** it exits 1 with `edit-not-text`

### Requirement: Writing with a conflict check
`dots edit <target> --write --expect <sha|none>` SHALL read the new content from stdin and write it to the resolved path only when the file's current sha equals `<sha>`, or when the file does not exist and `<sha>` is `none`. Otherwise it SHALL fail with `edit-conflict`, write nothing, and report the current sha.

#### Scenario: Changed since read
- **WHEN** a page read `ghostty` with sha `a1…`, the file was saved elsewhere, and the page writes with `--expect a1…`
- **THEN** it exits 1 with `edit-conflict`, the file keeps the other save, and the report holds the current sha

#### Scenario: Create a file
- **WHEN** `dots edit ghostty:config/work --write --expect none` runs and the file does not exist
- **THEN** the file and any missing parent folders inside the package are created

### Requirement: Atomic writes
A write SHALL replace the file atomically, keeping the existing file's permissions, so that a reader never sees a partly written file. `--write` SHALL require `--expect`, and the `--json` envelope SHALL be printed when `--write` is used.

#### Scenario: Missing expect
- **WHEN** `dots edit ghostty --write` runs without `--expect`
- **THEN** the exit code is 64

### Requirement: Lint feedback after a write
After a successful write, `dots edit` SHALL lint the repo and report, in `diagnostics`, the errors and warnings whose provenance points into the written file, each with code, message, line and column when known, plus `valid` (whether the repo still loads) and the new `sha`. Diagnostics SHALL NOT turn a successful write into a failure.

#### Scenario: TOML typo saved
- **WHEN** a write leaves `package.toml` with an unknown key on line 7
- **THEN** the exit code is 0, the file is saved, and `diagnostics` holds `schema-unknown-key` at line 7

### Requirement: Editing a repo that does not load
When the repo fails to load, `dots edit` SHALL still resolve package, `<pkg>:<relpath>`, bundle and `machine` targets from the folders under the repo root, with the same order, `--kind`, path-safety and ambiguity rules, and SHALL read, open an editor and write as for a loaded repo. Override and todo targets SHALL fail with `edit-repo-broken`.

#### Scenario: Discovery from folders
- **WHEN** the repo does not load and `dots edit ghostty` runs
- **THEN** a directory named `ghostty` with a `package.toml` at any depth under `packages/` is the package, and a `*.toml` at any depth under `bundles/` is a bundle named by its stem

#### Scenario: Duplicate names on disk
- **WHEN** the repo does not load and two directories are named `ghostty`
- **THEN** `dots edit ghostty` exits 1 with `edit-ambiguous-target`

#### Scenario: Fix a broken package.toml
- **WHEN** the repo fails to load because of a syntax error in `packages/term/ghostty/package.toml`, `dots edit ghostty --json` runs, and then `dots edit ghostty --write --expect <sha>` runs with fixed content on stdin
- **THEN** the read exits 0 with the broken content and its sha, and the write exits 0 with `valid: true` and no diagnostics

#### Scenario: Still broken after the write
- **WHEN** the written content still has a syntax error
- **THEN** it exits 0 with `valid: false`, and `diagnostics` holds the error with its line and column

#### Scenario: Override target in a broken repo
- **WHEN** the repo does not load and `dots edit pkg:ghostty --json` runs
- **THEN** it exits 1 with `edit-repo-broken`, and the hint names the first load error and says package, bundle, package-file and machine targets still work
- **AND** the report also holds the load errors
