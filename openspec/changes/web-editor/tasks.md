# Tasks

## 1. Align with the CLI change

- [x] 1.1 Read the merged `cli-edit` spec and update the response shapes, error codes and target grammar in `design.md` (Cross-change assumptions) to match. Verify by running `dots edit <pkg> --json` and a conflicting `--write` against a fixture repo, and saving both outputs as `web/test/fixtures/edit/*.json`

## 2. Preferences

- [x] 2.1 Accept the `[web]` table (`edit = here|external`, `editor = <command>`) in `dots-ui`'s `UiConfig`, reporting invalid values with file and line and falling back to defaults. Verify with unit tests for valid, unknown-key and invalid-value cases
- [x] 2.2 Pass `--edit-default` and `--editor` from `dots web` to the server, and verify with the fake-`bun` launcher test that both arguments are passed
- [x] 2.3 Document `[web] edit` and `editor` in the README's `ui.toml` section, including why `$EDITOR` is not used, and verify the example parses with `UiConfig`

## 3. Server

- [x] 3.1 Implement `POST /api/edit/read` and `/write` on `dots edit` (content on stdin, conflict passed through as data, writes to the same target serialized). Verify with bun tests against a fake `dots` for success, conflict and create (`--expect none`), and followed-item refusal
- [x] 3.2 Add allowlist patterns for `edit <target> --json` and `edit <target> --write --expect <sha|none> --json`, plus the target grammar (no leading `-`, no NUL, at most 512 bytes). Verify with bun tests that `edit --help`, `edit -x` and bare `edit <t>` are refused
- [x] 3.3 Implement `POST /api/edit/open`: get the path from `dots edit --json`, create a missing file from its scaffold with `--write --expect none` first, refuse `read_only` targets with the override hint, split the editor command without a shell, use the per-OS default when it is unset, spawn detached, and report `editor-failed` on a spawn error or a non-zero exit within 1 s. Verify with bun tests using a fake editor script (success, missing binary, immediate exit 1, missing override created before opening, followed item refused)
- [x] 3.4 Add the per-response CSP nonce for styles in `security.ts` and inject it as `<meta name="csp-nonce">` into `index.html`. Verify with a bun test that two responses carry different nonces and `script-src` is unchanged

## 4. Client editor

- [x] 4.1 `app/edit/model.ts`, pure state for `base`, `doc`, `disk`, dirty and the banner/conflict transitions (E4). Verify with bun tests for each transition (same sha, quiet reload, banner, keep mine, reload, conflict)
- [x] 4.2 `/edit/<target>` route with the lazy CodeMirror chunk, lazy language loading by `language`, the "will be created on save" note for new files, and `EditorView.cspNonce` from the meta tag. Verify with a manual check that the initial bundle size is unchanged and the browser reports no CSP violations while editing
- [x] 4.3 Save via button, Cmd-S and Ctrl-S, then diagnostics in the gutter at their lines (or "no problems"), and Save disabled with a reason while disconnected. Verify with app tests using the fixture responses
- [x] 4.4 Banner and conflict dialog with reload, keep mine and diff, the diff using lazy `@codemirror/merge`. Verify with app tests for each choice, including that keep mine sends `expect` with the disk sha
- [x] 4.5 Unsaved-changes guard: the router before-leave hook with "Stay" as default, `beforeunload` only while dirty, and opening another target while dirty. Verify with app tests for each path

## 5. Edit button

- [x] 5.1 `app/ui/EditButton.tsx` with the default action from `--edit-default` (exposed by `/api/health`) and a menu with both modes, wired to `openEditor`. Verify with app tests that the default follows the setting and the menu overrides it
- [x] 5.2 Replace the D8 client stub: `openEditor(target, "here")` navigates to `/edit/<target>`, and `"external"` calls `/api/edit/open` and shows its error. Verify with an app test that the "Editing is not available yet" message no longer appears

## 6. Integration

- [x] 6.1 End-to-end against a fixture repo: open a package in the page editor, introduce an unknown key and save (diagnostic at the right line), modify the file on disk while dirty (banner), keep mine, and check the disk content. Verify it passes in CI on Linux and macOS
- [ ] 6.2 Manual check of Open in editor with `[web] editor = "code"` and with no editor set on macOS, and that the page updates when the file is saved externally
  - Not done: launching a real editor (`code`, `open -t`) was out of bounds for the automated run. Checked instead in the browser with `[web] editor` set to a fake editor script: `/api/edit/open` created the missing file from its scaffold first, the script got the path as its last argument, and a clean open editor reloaded quietly when the file changed on disk. Still needs a person to try it with `code` and with no editor set.

## Workflow follow-up

- Archive after `web-foundation` and `cli-edit` are archived. This delta's MODIFIED "Editing entry point" requires `web-foundation`'s `web-ui` spec to be in the main specs first.
