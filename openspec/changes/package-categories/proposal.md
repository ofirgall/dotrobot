# Proposal

## Why

`packages/` and `bundles/` must be flat today: the loader reads only `packages/<name>/package.toml` and `bundles/<name>.toml`. A real repo outgrows that quickly. The author's own repo has 331 package folders side by side, with no way to group them (`desktop/`, `dev/`, `work/`, ...). Users want folders to organize their repo, and those folders must not change what dots sees.

## What Changes

- `packages/` may contain **category folders** of any depth. A directory with a `package.toml` is a package. Any other directory is a category that dots descends into. `packages/dev/rust/cargo-nextest/package.toml` is the package `cargo-nextest`.
- `bundles/` follows the same rule. Any `*.toml` at any depth is a bundle named by its file stem, so `bundles/desktop/mac.toml` is the bundle `mac`.
- **Categories are invisible to dots.** The package name (still equal to its directory name) and the bundle name (file stem) stay the only identity. Bundle members, `machine.toml`, `dots.lock`, addresses (`pkg:<name>`, `bundle:<name>`), overrides, the journal, upstream item ids and every CLI argument use the bare name. Moving an item between categories changes nothing but its path.
- Two packages, or two bundles, with the same name in different folders are a load error (`duplicate-name`) that names both paths.
- Overrides stay keyed by name: `overrides/packages/<name>/` and `overrides/bundles/<name>.toml`, in every override location, wherever the item sits.
- Messages, lint output, `dots why`/`show`/`log` and the like show an item's **real** path (`packages/dev/rust/cargo-nextest/package.toml`), never a guessed `packages/<name>/...`.
- Followed and copied upstreams may use categories too. Items are found by name in the source repo, not by a fixed path.
- New `--category <path>` flag on the commands that create an item in the repo (`dots add --copy`, `dots eject`). The item is written to `packages/<path>/<name>/` (or `bundles/<path>/<name>.toml`). **Without the flag, a new item goes to the category `flat`**: `packages/flat/<name>/`, `bundles/flat/<name>.toml`. An item that already exists in the repo keeps its location when it is rewritten.
- A flat repo keeps working unchanged. Flat and categorized items can live side by side. Moving a repo into categories is plain `git mv`, documented in the README and ARCHITECTURE. No migration command.

Nothing is **BREAKING**: every existing repo is a valid repo with zero categories.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `repo-schema`: the repository layout allows category folders under `packages/` and `bundles/`, names are unique across categories, and lint reports duplicates.
- `overrides`: override locations are keyed by item name regardless of the item's category.
- `cli-surface`: `add` and `eject` take `--category <path>`; the default category for items dots creates is `flat`.

## Impact

- `dots-model`: `repo.rs` (recursive discovery of packages and bundles, duplicate detection, a bundle source path), `effective.rs` and `explain.rs` (display paths), `follow.rs` (collision messages).
- About 79 places across `dots-model`, `dots-resolve` (`lint.rs`, `pass.rs`), `dots-config`, `dots-review` and `dots-cli` (`add`, `eject`, `sources`, `init`, `pin`, `pin_rev`, `migrate`, `history`, `verify`, `integrity`, `inspect`, `agent_skill`, `completions`) build `packages/{name}` or `bundles/{name}.toml` by hand. These must use the item's real path.
- `dots log <pkg>` must follow the package's real directory. Git history across a `git mv` into a category is out of scope (see design).
- Docs: README, ARCHITECTURE §2 and §18.3, `docs/commands.md`, and the error-code docs for `duplicate-name`.
- No change to `dots.lock`, `machine.toml`, the journal or the state formats.
