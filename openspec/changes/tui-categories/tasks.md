# Tasks

## 1. Inventory paths (dots-cli, dots-core)

- [x] 1.1 Add `path` (the package's repo-relative dir) to package items in `dots status --all --json` (`crates/dots-cli/src/status.rs`), and `path` (the bundle's repo-relative file) to each bundle in `crates/dots-cli/src/inventory.rs::bundles`. Leave it out for unmanaged and orphan items. Verify with a CLI test on a categorized repo: `ripgrep` has `"path": "packages/cli/ripgrep"`, bundle `mac-desktop` has `"path": "bundles/mac/mac-desktop.toml"`, and an unmanaged item has no `path`.
- [x] 1.2 Declare both fields in `crates/dots-core/src/commands.rs` (status schema), regenerate `schemas/` with `cargo run -q -p dots-core --example gen-errors-doc`, and record the additive change with `DOTS_UPDATE_COMPAT=1 cargo test -p dots-cli --test compat`. Verify the compat test passes without the env var.

## 2. Folder navigation (dots-tui)

- [x] 2.1 Add `Node::Folder(ViewId, String)` with crumb = last path segment and key including the path; the Packages and Bundles panels own their folder nodes and query only `status_all()`. Verify with a unit test: crumbs for `desktop/linux` read `Packages › desktop › linux`.
- [x] 2.2 Add the shared `panels::folders` helper (category from `path`, direct subfolders with item and attention counts, direct items). Verify with unit tests: nested categories, top-level items, items without `path`, and an empty result for a flat repo.
- [x] 2.3 Packages panel: top-level list (Needs attention from every folder with the category shown, Categories folder rows, top-level packages in state sections, Installed-not-in-repo) and folder panes (subfolders, then state sections). Verify with snapshots on a new `crates/dots-tui/tests/fixtures/categories.json` at 120 and 80 columns: top level, inside `cli/`, inside `desktop/linux/`. Verify that the existing flat snapshots are unchanged.
- [x] 2.4 Bundles panel: folder rows, then "Applies here" / "Not on this machine" per folder. Verify with snapshots of the Bundles top level and `mac/`.
- [x] 2.5 Filter: expose the per-node filter to panels through `Ctx`; with a filter set, Packages and Bundles list panes show every item in the subtree flat with its category, plus matching folders. Verify with a test: typing `/rip` on the top-level Packages list shows `ripgrep` with `cli`, and Enter opens it.
- [x] 2.6 Package details header shows the package's `path` (from the inventory, falling back to the definition file's directory). Verify with a snapshot of `ripgrep`'s details showing `packages/cli/ripgrep`.

## 3. Docs and integration

- [x] 3.1 Document folder navigation and the filter behaviour where the TUI is described (README section on `dots ui` and `docs/commands.md`), and add a CHANGELOG line under v1.2.0. Verify by reading the rendered sections.
- [x] 3.2 Run `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`; all green.
- [x] 3.3 Run `dots ui` against `~/dotfiles` (categorized) and capture a screen of the Packages top level and one folder to confirm the layout on real data.

## 4. Follow-ups from real data

- [x] 4.1 Add `unselected` (name, path of every repo package no active bundle reaches) to `dots status --all --json`; declare it in the status schema, regenerate schemas, record the additive compat change, update goldens. Verify with a CLI test: a package only in an unused bundle is in `unselected` with its path and not in `items`.
- [x] 4.2 TUI: list unselected packages dimmed in their folder under "Not used on this machine", count them in folder package counts (not attention), never in Needs attention; flat repos unchanged. Verify with fixture snapshots of a folder holding only unselected packages.
- [x] 4.3 TUI: the top-level category column fits the longest category; version text is shortened first. Verify with a snapshot where a nested category would previously be cut.
