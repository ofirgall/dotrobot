# Design

## Context

- The TUI reads everything for these panels from one query, `dots status --all --json` (`panels::status_all`). Package rows are the `items` with `area = "packages"`; the Bundles panel reads the `bundles` array built by `dots-cli/src/inventory.rs::bundles`. Neither carries where an item lives, so the TUI cannot group by folder today.
- Navigation is a stack of `nav::Node`s drawn as drill-down columns. `Node::View(ViewId::Packages)` is the list, `Node::Package(name)` a package. Per-node state (cursor, scroll, filter) is keyed by `Node::key()`.
- The filter (`/`) is applied after a pane is built (`App` calls `Pane::filtered`, which keeps matching rows). A pane built as folders therefore cannot find packages inside them by filtering alone.
- The package details pane already looks up the definition file through `show --effective` (`panels::definition_file`), which is real since `package-categories`.

## Goals / Non-Goals

**Goals:**
- Folder drill-down in Packages and Bundles, using the existing columns, breadcrumb, keys and mouse.
- No change for flat repos: same rows, same snapshots.
- One shared folder-grouping helper for both panels.

**Non-Goals:**
- Folder views in other panels (Files, Todo, Home).
- Collapsing or reordering folders, or remembering which are open, beyond the existing per-node cursor state.
- Any category-aware behaviour outside the TUI.

## Decisions

**1. The data: `path` on status items and bundles.**
`status.rs` adds `path` (`Package.rel`) to every package item whose package is in the repo, and `inventory::bundles` adds `path` (`Bundle.path`). Both are declared in `status_data_schema` with a description, and the compat baseline records them as additive (`DOTS_UPDATE_COMPAT=1`). The TUI derives the category by stripping `packages/` (or `bundles/`) and the item's own last segment (or file name). An item without `path` (unmanaged, orphan) has no category.
*Alternative:* a separate `dots status --categories` query. Rejected: it adds a second round trip for data the inventory already has.

**2. A folder node: `Node::Folder(ViewId, String)`.**
The `String` is the category path (`desktop/linux`). Its crumb is the last segment, so the breadcrumb reads `Packages › desktop › linux`. The `Packages` and `Bundles` panels own their folder nodes, and their `queries` stay `status_all()`, so opening a folder needs no new data. The per-node cursor works unchanged because `Node::key()` includes the path.

**3. One grouping helper, `panels::folders`.**
Given items with categories and a current folder (`""` for the top), it returns the direct subfolders (name, item count, attention count) and the items that sit directly in this folder. Packages and Bundles build their panes from it:
- **Packages, top level:** "Needs attention" (every attention item in the repo, with its category as a muted span), then a "Categories" section of folder rows, then the top-level packages in today's sections ("Up to date", "Not on this machine"), then "Installed, not in the repo" (no path, top level only).
- **Packages, inside a folder:** subfolder rows first, then the folder's packages in today's state sections.
- **Bundles:** folder rows, then "Applies here" and "Not on this machine" for the bundles in this folder.

A folder row shows `name/`, `N packages` (or `N bundles`) and, when non-zero, `N need attention` in the warning color, and targets `Node::Folder`. When the repo has no categories at all, there are no folder rows, so the pane is identical to today's.

**4. The filter sees the whole subtree.**
`Ctx` gains `filter(node) -> Option<&str>` from `App`'s per-node filters. When a filter is set on a Packages or Bundles list or folder, the panel builds a flat pane instead: every item in that subtree as a row with its category shown, plus the matching folder rows. `Pane::filtered` then narrows it as today. Rows keep their `target`, so opening a match goes straight to the package or bundle.
*Alternative:* filter only the current folder's rows. Rejected: a filter that cannot find `ripgrep` from the top level is worse than today's flat list.

**5. The details header shows the folder.**
The package details pane shows the item's `path` from the inventory (already loaded with `status_all`) as a muted line under the name. It falls back to the definition file's directory from `show --effective` when the inventory row is missing.

## Risks / Trade-offs

- [Attention items appear twice, at the top and in their folder] → This is intended; the spec says so. The top-level copy shows the category so it is clear which one it is.
- [A large folder (40 VS Code extensions) is still one long list] → Nested categories are the user's tool for that, and the filter searches inside.
- [Building a flat pane per keystroke while filtering] → It is a few hundred rows from data already in memory. No new queries.
- [The snapshot tests depend on the fixture] → The existing `world.json` has no `path`, so it stays flat and its snapshots must not change. A new `categories.json` fixture covers the folder views.

## Migration Plan

Nothing to migrate. Older `dots` JSON without `path` renders flat.
