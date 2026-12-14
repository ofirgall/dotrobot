# Proposal

## Why

After `web-foundation`, the web UI can tell you that things need attention but can't act on them. Pending manual actions, drifted files, past runs to undo and overrides to check are what you come back to dots for. The TUI covers them in its Todo, Files, History and Overrides panels. This change brings them to the browser, where markdown instructions, diffs and run details have room to be read properly.

## What Changes

- **Todo view** (`/todo`, `/todo/<id>`): manual actions grouped by package, pending first, then done, skipped and automatically closed ones folded into one collapsed section. The selected action's markdown is rendered and **sanitized**, because todo markdown can come from followed upstream repos. Actions: mark done (with an optional note), skip, reopen, and run the self-checks (`dots todo check`). After done or skip, the selection moves to the next open action.
- **Files view** (`/files`, `/files?path=<dst>`): managed files, those that need attention first, each with its state and mode. Details show the owning package (linked) and the difference from what dots would write. Actions: **Adopt** the file's current content (`dots adopt <path>`, confirmed, "no" by default), **Put dots' version back** (`dots apply <pkg> --files-only --yes`, confirmed), and **Edit** the source through the edit entry point.
- **History view** (`/history`, `/history/<run>`): runs from `dots log`, newest first, with time, command, number of changes and number of failures. A run's page lists each change, failed steps first. **Undo this run** runs `dots restore <run>` after a confirmation, with "no" as the default.
- **Overrides view** (`/overrides`, `/overrides?address=<a>`): overrides with their scope (repo or machine), their address, and whether they are stale or redundant (with the lint message). Details show the value before and after, and the file and line that set it. Actions: **Diff** (`dots override diff`) and **Edit** through the edit entry point.
- An attention count for each of these views, from `status --all`, `todo` and `lint`.
- New entries in the server's allowlist for these queries and actions.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `web-ui`: adds the Todo, Files, History and Overrides views, their actions, and the sanitizing of rendered markdown. `web-ui` is created by `web-foundation`, which must be archived before this change.

## Impact

- `web/app/panels/todo/`, `files/`, `history/`, `overrides/`: each replaces its `NotBuiltYet` placeholder and fills in its `attention` function in `registry.ts`, editing only those four entries.
- New `web/app/panels/_activity/` (used only by these panels): the sanitizing markdown renderer and the diff viewer.
- `web/server/dots.ts`: an allowlist block for these commands.
- New web dependencies: a markdown parser and an HTML sanitizer (bundled; nothing at run time).
- Tests in `web/test/panels/`, including sanitizer tests with hostile markdown.
- Depends on `web-foundation`. Runs in parallel with `web-inventory-panels` (separate folders; conflicts in `registry.ts` and `server/dots.ts` are line-local). The Edit actions call the foundation's `openEditor()`, which says "Editing is not available yet" until `web-editor` lands; no change here is needed when it does.
- No change to the CLI or the JSON reports.
