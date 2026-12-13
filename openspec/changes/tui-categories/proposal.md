# Proposal

## Why

`packages/` and `bundles/` can now hold category folders (change `package-categories`), and a real repo uses them: the author's has 229 packages in 12 categories and 14 bundles in 4. The TUI (`dots ui`) still shows one flat list per state, so "Up to date" is a single 200-row scroll, and the folders the user organized by are invisible.

## What Changes

- **Packages panel**: the list shows categories as folders, each with its package count and, when any package inside needs attention, an attention count. Opening a folder drills in through the existing columns (breadcrumb `Packages › desktop › linux`), showing its subfolders and its packages in today's state sections. Packages at the top level of `packages/` (no category) are listed next to the folders.
- **Needs attention stays on top**: every package that needs attention is still listed in the top-level "Needs attention" section, whatever folder it is in, with its category shown so it can be found.
- **Bundles panel**: the same folder drill-down for `bundles/` (`common`, `mac`, `linux`, `windows`), with "Applies here" and "Not on this machine" sections inside each folder.
- **Filter searches everything**: typing a filter (`/`) on a Packages or Bundles list matches items in every folder below it, shown flat with their category, not only the folder names.
- **Package details**: the header shows the package's folder in the repo (`packages/cli/ripgrep`).
- **Data**: `dots status --all --json` gains an additive `path` on each package item (its repo-relative directory) and on each bundle (its repo-relative file). Nothing else in the JSON changes.
- A repo without categories looks exactly as today.

Nothing is **BREAKING**: the JSON change is additive, and flat repos render unchanged.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `tui`: the Packages and Bundles panels show categories as folders to drill into, the filter searches inside folders, and package details show the package's folder.
- `status-inventory`: `status --all --json` carries the repo-relative path of each package and bundle.

## Impact

- `dots-cli`: `status.rs` (package items) and `inventory.rs` (`bundles`) add `path`; the status JSON schema in `dots-core/src/commands.rs` declares it; the compat baseline records the additive field.
- `dots-tui`: `nav.rs` (a folder node), `panels/packages.rs`, `panels/bundles.rs`, `panels/mod.rs` (shared folder grouping), `app.rs` (the filter reaches the list builder), the package details header.
- Tests: new `dots-tui` fixture with categories and snapshots for the folder lists, a folder, the filter and the details header; the existing flat snapshots stay unchanged.
