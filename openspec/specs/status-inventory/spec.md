# status-inventory Specification

## Purpose
Defines the read-only commands that show the whole machine at a glance and answer every "why is X like this" question: status, outdated, why, the binary inventory, which, doctor and facts.

## Requirements

### Requirement: Summary status
`dots status` SHALL print:
- a header with the root, branch, commit, machine, platform and tags;
- per-area counts for packages, files, todos and git sources;
- only the non-ok rows, each with a fix hint.

`--all` SHALL include every row, including inert, excluded and unmanaged ones.

#### Scenario: Attention summary
- **WHEN** 3 packages are outdated and 1 file is modified
- **THEN** the headline reads "4 things need attention", followed by those rows only

### Requirement: Dashboard
`dots` with no arguments SHALL print the same header as `dots status`, then one line per *kind* of problem (for example "3 packages outdated", "1 file modified"), with names truncated and a fix hint per line, then one collapsed line counting what is ok. Its headline SHALL count groups, not items. It SHALL use the same checks and exit code as `dots status`.

#### Scenario: Dashboard counts groups
- **WHEN** 3 packages are outdated and 1 file is modified
- **THEN** `dots` reads "2 things need attention", with one line for the outdated packages and one for the modified file, while `dots status` reads "4 things need attention"

### Requirement: Package deep view
`dots status <pkg>` SHALL show:
- the chosen provider, and why it was chosen;
- the wanted, installed, locked and latest versions;
- the package's files and their states;
- its todos;
- its overrides;
- the most recent entries of its history.

#### Scenario: Provider reason
- **WHEN** fd resolved to cargo because sudo is false
- **THEN** the deep view says "apt skipped: needs root"

### Requirement: Never blocks on the network
`status` SHALL use only cached latest versions. `outdated` SHALL refresh the cache, unless `--offline` is set. The cache TTL SHALL default to 6 hours, and `--refresh` SHALL force a refresh.

#### Scenario: Offline laptop
- **WHEN** there is no network and `dots status` runs
- **THEN** it completes without network calls

### Requirement: Performance target
On a warm cache with 100 packages, `dots status` SHALL complete in under 1.5 seconds using fake providers.

#### Scenario: Benchmark
- **WHEN** the CI benchmark runs status against 100 fake packages
- **THEN** the median runtime is below 1.5 s

### Requirement: Why
`dots why <pkg>` SHALL print every inclusion path as a tree, from the machine through its bundles and requirements down to the package. Each version constraint along a path SHALL be shown with its source.

#### Scenario: Two paths
- **WHEN** rust is required by both kv and jless
- **THEN** both paths are printed

### Requirement: Binary inventory
`dots bins [<pkg|provider>]` SHALL list every executable on PATH, each with its path, owning package, provider, version and a note: shim, shadowed, unmanaged or unknown owner. It SHALL accept the filters `--managed`, `--unmanaged`, `--unknown` and `--shadowed`.

#### Scenario: Unknown owner
- **WHEN** `~/.local/bin/foo` is not owned by any provider
- **THEN** it is listed with package `?` and the note "unknown owner"

### Requirement: Which
`dots which <bin>` SHALL list every copy of `<bin>` on PATH, in PATH order. It SHALL mark the copy that wins, give each copy's owner, and suggest `dots migrate` when the same tool is installed twice.

#### Scenario: Duplicate install
- **WHEN** bat exists from both cargo and apt
- **THEN** the winning copy is marked `▶`, and the other copy's row suggests `dots migrate bat --from apt --to cargo`

### Requirement: Doctor
`dots doctor` SHALL report environment problems, each with a fix:
- missing or unavailable providers;
- dangling links;
- PATH order that shadows managed binaries;
- a lock that is stale or has conflicts;
- sudo problems;
- symlink capability on Windows;
- missing upstream checkouts;
- unknown platform keys.

#### Scenario: Shadowing PATH
- **WHEN** `/usr/bin` comes before `~/.cargo/bin` on PATH
- **THEN** doctor reports which managed binaries are shadowed, and how to fix the order

### Requirement: Facts
`dots facts` SHALL print every detected fact, the platform chain and the tags, each with its source (detected, overridden or declared).

#### Scenario: Overridden fact
- **WHEN** `[facts] sudo = false`
- **THEN** facts shows `sudo false (machine.toml)`

### Requirement: Needed by
The package deep view (`dots status <pkg>`) SHALL list what needs the package, in two groups: packages that require it, each with its version constraint, and bundles that list it. Both groups SHALL be in the JSON (`needed_by.packages`, `needed_by.bundles`).

#### Scenario: Required and listed
- **WHEN** `kv` requires `rust >=1.80`, and bundle `dev` lists `rust`
- **THEN** `dots status rust --json` has `kv` with `>=1.80` in `needed_by.packages` and `dev` in `needed_by.bundles`

### Requirement: Depends on
The package deep view SHALL list the package's own requirements, each with its constraint and its current state, in the JSON as `depends_on`.

#### Scenario: Requirement state
- **WHEN** `kv` requires `rust >=1.80` and rust 1.83 is installed
- **THEN** `dots status kv --json` has `rust`, `>=1.80` and state `ok` in `depends_on`

### Requirement: Condition verdicts in plain language
Wherever a `when` condition decides whether something applies (packages, bundle members, bundles), reports SHALL include the expression, its verdict on this machine, and a plain-language sentence. The deep view SHALL print that sentence.

#### Scenario: Tag condition
- **WHEN** a bundle member has `when = 'tag = "remote"'` on a machine tagged `work` and `gui`
- **THEN** the report has the expression, verdict `false`, and text "only on machines tagged remote (this machine: work, gui)"

### Requirement: Bundle inventory
`dots status --all --json` SHALL include a `bundles` list. Each bundle has its name, description, whether it applies here (with the reason), what includes it, what it includes, and its packages, each with its condition verdict and its state.

#### Scenario: Conditional member
- **WHEN** bundle `cli` lists `wiremix` with `when = 'tag = "remote"'` on a machine without that tag
- **THEN** `wiremix` appears under `cli` with `applies: false` and the plain-language reason

### Requirement: Skipped on this machine
`dots facts --json` SHALL include `skipped`: the bundles and packages the repo defines that do not apply on this machine, each with its kind, name and plain-language reason.

#### Scenario: Linux-only package on macOS
- **WHEN** package `apt` only applies on Linux and the machine runs macOS
- **THEN** `skipped` contains `apt` with kind `package` and reason "only on Linux"

### Requirement: Installed-version cache
Installed versions read from providers SHALL be cached per provider with a TTL (default 15 minutes). `status` SHALL use the cached answers while they are fresh. Every `apply` and `upgrade` SHALL replace the cache for the providers it ran.

#### Scenario: Warm cache
- **WHEN** `dots status` ran 5 minutes ago and runs again
- **THEN** no provider is asked for installed versions

#### Scenario: Apply refreshes
- **WHEN** `dots apply` installs a brew package
- **THEN** the next `dots status` shows it installed, even within the TTL

### Requirement: Probe cache
The read-only reports SHALL also cache provider availability probes, service-manager state and provider dependency roots, under the installed-version TTL and `--refresh`. Every `apply`, `upgrade`, `adopt` and `restore` SHALL invalidate them when it ends; `plan` and `apply` SHALL always ask the live state.

#### Scenario: Warm probes
- **WHEN** `dots status` ran 5 minutes ago and `dots doctor`, `dots todo` or `dots status --all` runs
- **THEN** no provider availability probe, service-manager listing or dependency listing is run

#### Scenario: Apply invalidates probes
- **WHEN** `dots apply` ends, within the TTL of an availability probe
- **THEN** the next report runs the probe again

### Requirement: Data age and refresh
Reports that use cached data (`status`, `outdated`) SHALL include `checked_at` (RFC 3339) for installed and latest versions. `--refresh` on `status`, `outdated`, `doctor`, `todo`, `bins` and `which` SHALL ignore every TTL, including the one of the probe answers. The TTLs SHALL be configurable in `ui.toml` `[cache]` (`installed`, `latest`), as durations like `15m` or `6h`.

#### Scenario: Forced refresh
- **WHEN** `dots status --refresh` runs within the TTL
- **THEN** providers are asked again and `checked_at` is the current time

#### Scenario: Custom TTL
- **WHEN** `ui.toml` has `[cache] latest = "1h"`
- **THEN** latest versions older than an hour are fetched again

### Requirement: File differences in the deep view
In `dots status <pkg>`, each file that is not `ok` SHALL include the difference between the file on disk and what dots would write: a structural diff for structured formats and a line diff for text, in the JSON as `diff` (null when there is nothing to compare). The human deep view SHALL print it.

#### Scenario: Modified settings file
- **WHEN** an app changed 2 keys in `~/.claude/settings.json`
- **THEN** `dots status claude --json` has a `diff` for that file showing the 2 keys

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
