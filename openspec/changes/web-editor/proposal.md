# Proposal

## Why

Editing in the web UI is a stub (`web-foundation` D8 answers "editing is not available yet"). The TUI can hand the terminal to `$EDITOR`; a browser can't. Users want both options: fix a TOML key right in the page, or jump to their real editor for bigger work. Both have to go through `dots edit` (change `cli-edit`) so that dots stays the only thing that writes repo files, with its path checks, conflict detection and lint.

## What Changes

- Every place a panel offers editing (a package, a file of a package, a bundle, an override, a todo, the machine config) gets an **Edit** button with two choices: **Edit here** and **Open in editor**. Which one the button does by default is set in `ui.toml`; out of the box it is Edit here.
- **Edit here** opens an editor in the page, at its own address (`/edit/<target>`), with syntax highlighting for TOML, Markdown, JSON and YAML (others as plain text). The editor code loads only when first opened, and each language loads only when needed.
- **Saving** (button, Cmd-S or Ctrl-S) writes through `dots edit <target> --write --expect <sha>`. Lint problems in the saved file show at their lines. If the file changed on disk since it was opened, the save is refused and the page offers to reload, keep my version (save over it), or show a diff.
- **Live awareness:** if the file changes on disk while it is open and unchanged in the page, it reloads quietly. If it has unsaved changes, a banner offers the same three choices.
- **Unsaved changes** are protected: leaving the editor or closing the tab asks first.
- **Open in editor** starts the editor command from `ui.toml` with the file's path, or the system's default app for text files when none is set. The page then follows the file through the existing live invalidation.
- The content-security policy stays strict for scripts. Editor styles are allowed through a per-response nonce, not `'unsafe-inline'`.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `web-ui`: replaces "Editing entry point" (which said editing is not available) with the two edit modes, saving through `dots edit`, conflicts, lint results, on-disk changes and the unsaved-changes guard. (`web-ui` is created by `web-foundation`; this delta changes it.)
- `terminal-ui`: `ui.toml` gains a `[web]` table with `edit` (default edit mode) and `editor` (external editor command).

## Impact

- `web/server/edit.ts`: implements `POST /api/edit/read|write|open` on `dots edit`; allowlist patterns in `server/dots.ts`; the `[web]` settings arrive as server arguments.
- `dots-cli/src/web.rs`: reads `[web]` from `ui.toml` (with the existing `UiConfig` parser) and passes it to the server.
- `web/server/security.ts`: per-response nonce in `style-src`, injected into `index.html`.
- `web/app/`: the `edit/` route, the CodeMirror editor (lazy chunk), the Edit button and menu component used by panels, the banners and dialogs, a diff view (lazy).
- `web/package.json`: CodeMirror 6 packages (`@codemirror/view`, `state`, `lang-markdown`, `lang-json`, `lang-yaml`, `legacy-modes` for TOML, `merge`, `lint`).
- `dots-ui`: `ui.toml` parsing accepts the `[web]` table.
- Depends on `web-foundation` (D8 contract) and `cli-edit` (`dots edit`). Archive after both.
