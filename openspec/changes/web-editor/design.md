# Design

## Context

See proposal.md for motivation. This change builds on contracts fixed by `web-foundation`:

- **D8 edit hook:** `openEditor(target, mode?)` on the client. `POST /api/edit/open|read|write` on the server, stubbed to answer 501 `edit-not-available`.
- **D4 security:** Host, Origin and token checks, allowlists, and a CSP with `style-src 'self'`.
- **D6 query/invalidation:** `invalidate` messages after any file change, debounced to 150 ms.

The shapes of the hook and the endpoints stay. This change implements them.

### Cross-change assumptions

These match the artifacts of `cli-edit` (its design and `source-editing` spec). Task 1.1 re-checks them against that change as merged:

- `dots edit <target> --json` returns `data: {target, kind, path, exists, read_only, language, content, sha}`. `language` is `toml | markdown | json | yaml | text`. When `exists` is false, `sha` is null and `content` is the scaffold (nothing is written). `read_only` is true for items of a followed upstream; writing them is refused with `edit-followed-item`, whose hint names the override address to edit instead.
- `dots edit <target> --write --expect <sha> --json` reads the new content from stdin. It refuses with error code `edit-conflict`, and then `data.current_sha` holds the sha on disk (the client re-reads to get the content). On success it returns `data: {path, written, created, sha, valid, diagnostics: [{severity, code, message, line, col}]}`. Other refusals: `edit-not-text`, `edit-too-large` (over 1 MiB), `edit-ambiguous-target` (settled with `--kind`).
- Creating a file uses `--expect none` ("the file must not exist yet"). Writing to a path the target does not resolve to is impossible by construction.
- Targets: `<pkg>`, `<pkg>:<relpath>`, a bundle name, an override address, a todo id, `machine`. These are the same strings the panels pass to `openEditor`.

## Goals / Non-Goals

**Goals:**
- Editing feels instant: the editor opens in under 300 ms after its chunk is cached, and saves round-trip in under 500 ms.
- The user never loses typed text: conflicts, disconnects and navigation all keep it.
- No new path from the browser to the filesystem except through `dots edit`.

**Non-Goals:**
- Collaborative editing, multiple open files with tabs, or a file tree (one target at a time).
- Lint as you type (lint runs on save, through dots). Highlighting and bracket matching are client-side only.
- TOML schema completion. It can come later from `schemas/`.

## Decisions

### E1. Server endpoints (`server/edit.ts`)

- `POST /api/edit/read {target}` runs `dots edit <target> --json` and returns the report.
- `POST /api/edit/write {target, content, expect}` runs `dots edit <target> --write --expect <sha|none> --json` with `content` on stdin, and returns the report. A conflict is a normal report with error `edit-conflict`, passed through with HTTP 200 so the client handles it as data.
- `POST /api/edit/open {target}` runs `dots edit <target> --json` to get `path` (never a path from the client). If `exists` is false, it first creates the file with the returned scaffold through `dots edit <target> --write --expect none --json`, so dots stays the only writer and a non-waiting GUI editor cannot lose the scaffold. Then it spawns the external editor detached. A `read_only` target is refused with the override hint.
- Allowlist patterns: `edit <target> --json` and `edit <target> --write --expect <sha|none> --json`, each optionally with `--kind <kind>`. The target must match the target grammar: no leading `-`, no NUL, at most 512 bytes. Bare `dots edit <target>`, the terminal mode, is never run by the server because it has no terminal.
- Saves do not take the D7 run lock: a save is a file write that dots guards with `--expect`, not an apply, so it can happen while a run is active. The server does serialize writes to the same target.

### E2. External editor

- `dots web` reads `[web]` from `ui.toml` with `dots-ui`'s `UiConfig` (the lenient parser, so problems are warnings) and passes `--edit-default here|external` and `--editor <cmd>` to the server. The server never reads `ui.toml` itself.
- The command is split with shell-word rules (no shell is run), and the path is appended as the last argument. With no `editor` set, the default is `open -t <path>` on macOS (default text editor), `xdg-open <path>` on Linux, and `cmd /c start "" <path>` on Windows.
- `$VISUAL` and `$EDITOR` are not used by default. They usually name terminal editors, which can't open without a terminal. Users of GUI editors set `[web] editor`.
- If the spawn fails, or the process exits non-zero within 1 s, the page reports `editor-failed` with the command. A detached GUI editor that keeps running counts as success.

### E3. Editor component

- **CodeMirror 6** in a lazy chunk (`app/edit/`), imported the first time an editor opens. Languages are lazy too: `@codemirror/lang-markdown`, `lang-json`, `lang-yaml`, and TOML via `@codemirror/legacy-modes/mode/toml` with `StreamLanguage`. `text` loads nothing extra.
- Alternatives considered:
  - Monaco: about 2 MB, and its web workers need a looser CSP.
  - A plain textarea: no highlighting or gutter.
- Diagnostics use `@codemirror/lint`'s `setDiagnostics`, filled from the save response and mapped from line numbers to positions. They are cleared on the next edit of that line.
- The diff for "show diff" uses `@codemirror/merge`, also lazy, as a side-by-side view of mine against disk. From the diff the user can still pick reload or keep mine.

### E4. Versions and conflict state

The client keeps `base = {sha, content}` (what it last read or saved) and `doc` (the current text). It is dirty when `doc !== base.content`.

- **On `invalidate`** (any key, since D9 is coarse) while an editor is open, re-read through `/api/edit/read`:
  - same sha: nothing to do;
  - different sha and not dirty: replace the text and keep the cursor position by line and column;
  - different sha and dirty: show the banner, keep `doc` and remember `disk = {sha, content}`.
- **Reload** sets `doc` and `base` to `disk`. **Keep mine** saves `doc` with `expect = disk.sha`. **Diff** opens the merge view.
- **Save conflict** (`edit-conflict`): the same three choices, using the `sha` and `content` from the error data.
- **Lost server connection:** the editor stays editable and Save is disabled with a reason. On reconnect, the client re-reads and runs the same logic.

### E5. Unsaved-changes guard

- The router's before-leave hook asks with a confirm dialog, defaulting to "Stay".
- `beforeunload` is set only while dirty, so browsers show their native prompt.
- `openEditor(target, "here")` called while another dirty editor is open also asks first.

### E6. CSP and styles

CodeMirror injects its styles through `style-mod`. That uses constructable stylesheets (`adoptedStyleSheets`), which `style-src` does not block, and falls back to a `<style>` element that takes a nonce from `EditorView.cspNonce`. CodeMirror also sets `element.style` through the CSSOM, which CSP allows. So:

- The server generates a per-response nonce for `index.html`, adds `'nonce-<n>'` to `style-src`, and injects it as `<meta name="csp-nonce" content="<n>">`. The app passes it to `EditorView.cspNonce`.
- `script-src 'self'` is unchanged: no `'unsafe-eval'`, no `'unsafe-inline'`. CodeMirror needs neither.
- `'unsafe-inline'` for styles was rejected. It would weaken the protection the activity panels' markdown rendering relies on.

### E7. Edit button component

`app/ui/EditButton.tsx` (`<EditButton target=… />`) renders the default action and a menu with both modes. Panels from `web-inventory-panels` and `web-activity-panels` already call `openEditor`. Using the button is optional for them, and adopting it is a small follow-up in each panel, not a dependency of this change.

## Risks / Trade-offs

- [The `cli-edit` shapes differ from the assumptions above] → Task 1.1 checks them first. Only `server/edit.ts` and `app/edit/model.ts` depend on them.
- [Coarse invalidation re-reads the open file on unrelated changes] → It's one cheap `dots edit --json` call, and the sha comparison makes it a no-op.
- [The `open -t` / `xdg-open` default may pick an app the user doesn't want] → Set `[web] editor`. The README documents it.
- [Users expect `$EDITOR` to be honored] → Documented. A terminal editor can't run without a terminal, which is exactly why the in-page editor exists.
- [Bundle size] → All CodeMirror code is in lazy chunks. The initial bundle grows only by the Edit button.

## Migration Plan

Additive. Without `[web]` in `ui.toml`, the Edit button edits in the page. Rolling back restores the stub.
