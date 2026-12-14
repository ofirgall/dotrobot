# Design

## Context

See proposal.md for motivation. This change builds on contracts fixed by `web-foundation`:

- **D8 edit hook:** `openEditor(target, mode?)` on the client. `POST /api/edit/open|read|write` on the server, stubbed to answer 501 `edit-not-available`.
- **D4 security:** Host, Origin and token checks, allowlists, and a CSP with `style-src 'self'`.
- **D6 query/invalidation:** `invalidate` messages after any file change, debounced to 150 ms.

The shapes of the hook and the endpoints stay. This change implements them.

### Cross-change contract (`cli-edit` as merged)

Checked in task 1.1 against the real binary; the captured outputs are in `web/test/fixtures/edit/*.json` (`read`, `read-missing-override`, `read-followed`, `read-repo-broken`, `read-override-repo-broken`, `write-success`, `write-create`, `write-conflict`, `write-followed`).

- **Read:** `dots edit <target> [--kind K] --json` returns `data: {target, kind, path, exists, read_only, language, content, sha}`. `kind` is `package | file | bundle | override | todo | machine` (the same names `--kind` takes). `language` is `toml | markdown | json | yaml | text`. When `exists` is false, `sha` is null and `content` is the scaffold (nothing is written). `read_only` is true for items of a followed upstream.
- **Write:** `dots edit <target> [--kind K] --write --expect <sha|none> --json` reads the new content from stdin. On success (exit 0) `data` is the read fields **without `content`**, plus `{written, created, valid, diagnostics: [{severity, code, message, line, col}]}`, where `sha` is the new sha. Diagnostics never turn a success into a failure.
- **Conflict:** exit 1, `ok: false`, error code `edit-conflict`, `data: {target, kind, path, current_sha}`. There is no content: the client re-reads to get it. The server passes this through as HTTP 200 data (the exit code is in the answer).
- **Other refusals** (exit 1, `data: {}`, error in `errors[0]`): `edit-followed-item` (hint: `Run \`dots edit pkg:<name>\` instead...`; for writes and for opening an editor), `edit-unknown-target`, `edit-ambiguous-target` (settled with `--kind`), `edit-outside-target`, `edit-not-text`, `edit-too-large` (over 1 MiB), and `edit-repo-broken`. A missing `--expect` with `--write` is a usage error (exit 64).
- **A repo that does not load (cli-edit D10):** package, `<pkg>:<relpath>`, bundle and `machine` targets resolve from the folders, so a read works and carries the load errors as `warnings`, and a write works (its `valid` and `diagnostics` come from the lint after the write, so fixing the file gives `valid: true`). Override and todo targets fail with `edit-repo-broken`, whose hint names the first load error; the load errors follow it in `errors`. The page can therefore fix a broken `package.toml`.
- Creating a file uses `--expect none`. Writing to a path the target does not resolve to is impossible by construction.
- **Targets:** `<pkg>`, `<pkg>:<relpath>`, a bundle name, an override address, a todo id `<pkg>/<id>`, `machine`; the same strings the panels pass to `openEditor`.
- **Superseded:** `cli-edit` D9 had "Open in editor" run bare `dots edit <t>` with `VISUAL` set to a waiting editor command. This change does not do that (E1, E2): the server gets the path from `--json`, scaffolds a missing file itself with `--expect none`, and spawns the editor itself, so the editor does not need to wait.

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

All three take JSON bodies; the client never sends argv. The server builds the `dots` argv itself from `{target, kind?, expect?}`.

- `POST /api/edit/read {target, kind?}` runs `dots edit <target> [--kind K] --json` and answers `{exit, report}`.
- `POST /api/edit/write {target, content, expect, kind?}` runs `dots edit <target> [--kind K] --write --expect <sha|none> --json` with `content` on stdin, and answers `{exit, report}`. A conflict is HTTP 200 with `report.ok = false` and error `edit-conflict`, so the client handles it as data. `--write` always comes with `--expect`, which must be 64 lowercase hex characters or `none` (else 400 `bad-request`).
- `POST /api/edit/open {target, kind?}` runs `dots edit <target> --json` to get `path` (never a path from the client). If `exists` is false, it first creates the file with the returned scaffold through `--write --expect none`, so dots stays the only writer and a non-waiting GUI editor cannot lose the scaffold. Then it spawns the external editor detached and answers `{path, created}`. A `read_only` target is refused with `edit-followed-item` (409) carrying dots' hint; a spawn failure or a non-zero exit within 1 s is `editor-failed` naming the command.
- **Target grammar:** a string, no leading `-`, no NUL, at most 512 bytes; otherwise 400 `bad-target`. `kind` is one of the six kinds or absent.
- **Allowlist (defense in depth):** `EDIT_READ` and `EDIT_WRITE` patterns in `server/dots.ts`: `edit <target> --json` and `edit <target> --write --expect <v> --json`, each optionally with `--kind <kind>`. The built argv is checked against them before running. Bare `dots edit <target>`, the terminal mode, is never run by the server because it has no terminal.
- Saves do not take the D7 run lock: a save is a file write that dots guards with `--expect`, not an apply, so it can happen while a run is active. The server serializes writes to the same target. A successful write marks the query cache stale and publishes `invalidate: "all"` (the watcher does too, but nothing relies on it).
- `GET /api/health` gains `editDefault: "here" | "external"`, from the `--edit-default` argument.

### E2. External editor

- `dots web` reads `[web]` from `ui.toml` with `dots-ui`'s `UiConfig` (the lenient parser, so problems are warnings) and passes `--edit-default here|external` and `--editor <cmd>` (only when set, before the `--`) to the server. The server never reads `ui.toml` itself.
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

### E8. Client wiring (as implemented)

- `openEditor(target, mode?)` keeps the D8 signature. With no `mode`, the server's `[web] edit` decides: the client fetches `GET /api/health` once for `editDefault` (falling back to `here`). So panels that call `openEditor(target)` get the configured default without changes.
- `here` navigates to `/edit/<target>` through a navigate function the Shell registers on the client (`client.setNavigate`); each `/`-separated segment is URI-encoded, with `:` kept readable. `external` posts `/api/edit/open {target}` and puts the result or the server's error (`editor-failed`, `edit-followed-item`) in the command bar notice.
- The editor hears `invalidate` messages and reconnects through an additive `client.onInvalidate(fn)` and re-reads per E4. Reads and writes go through `client.editRead` / `client.editWrite`.
- The `/edit/*` route is exempt from the Shell's "The repo could not be loaded" gate: `dots edit` resolves package, package-file, bundle and `machine` targets from the folders when the repo does not load (`cli-edit` D10), so the file that breaks the repo can be fixed in the page. The read's load errors (its `warnings`) are shown above the editor; override and todo targets show `edit-repo-broken`.
- The app is built with absolute asset URLs (`publicPath: "/"`, from `web-activity-panels`), which nested routes like `/edit/ghostty:config/macos` need.
- Follow-up (not in this change's spec): Home lists load errors with file and line but offers no Edit on them. Mapping a load error's file to a target (`packages/**/<name>/package.toml` → `<name>`, `bundles/**/<name>.toml` → `<name>`, other files in a package → `<name>:<relpath>`, the machine file → `machine`) and adding an Edit button to those rows would let a user fix a broken repo from Home in one click.

## Risks / Trade-offs

- [The `cli-edit` shapes differ from the contract above] → Task 1.1 checked them against the real binary. Only `server/edit.ts` and `app/edit/model.ts` depend on them.
- [Coarse invalidation re-reads the open file on unrelated changes] → It's one cheap `dots edit --json` call, and the sha comparison makes it a no-op.
- [The `open -t` / `xdg-open` default may pick an app the user doesn't want] → Set `[web] editor`. The README documents it.
- [Users expect `$EDITOR` to be honored] → Documented. A terminal editor can't run without a terminal, which is exactly why the in-page editor exists.
- [Bundle size] → All CodeMirror code is in lazy chunks. The initial bundle grows only by the Edit button.

## Migration Plan

Additive. Without `[web]` in `ui.toml`, the Edit button edits in the page. Rolling back restores the stub.
