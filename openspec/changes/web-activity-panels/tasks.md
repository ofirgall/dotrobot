# Tasks

## 1. Shared activity helpers

- [x] 1.1 Add a markdown parser and an allowlist HTML sanitizer to `web/package.json`, and verify `bun install --frozen-lockfile` and `bun run build` succeed
- [x] 1.2 `app/panels/_activity/markdown.tsx`: raw HTML off, allowlist sanitize, http/https/mailto links only, `target="_blank" rel="noopener noreferrer"`, images replaced by their alt text. Verify with bun tests feeding XSS payloads (`onerror`, `javascript:`, `<script>`, `<iframe>`, `<form>`, data URLs) and ordinary markdown
- [x] 1.3 `app/panels/_activity/diff.tsx`: unified diff with line numbers and `+`/`-` symbols. Verify with a test on a canned diff
- [x] 1.4 Add the allowlist block to `server/dots.ts` (queries and runs per design D5), and verify with bun tests that each allowed argv passes and that `adopt --layer x`, `restore ../x` and a `--note` over 2,000 characters are refused

## 2. Todo

- [x] 2.1 `panels/todo/`: grouped by package, pending first, a collapsed closed section with its count, `requires` badges, `/todo/<id>` routing (catch-all for ids with `/`), and the `attention` function (`pending`). Verify with app tests on a canned `todo` report
- [x] 2.2 Selected action: sanitized markdown, and done (with a note), skip, reopen and self-checks via `run()`. Verify with app tests using a fake `run()` that each action sends the exact argv
- [x] 2.3 Selection after done or skip (next open action, or the previous one when it was the last) and after reopen (stays). Verify with app tests covering both cases

## 3. Files

- [x] 3.1 `panels/files/`: file items from `status --all`, attention first, state and mode, `?path=` selection, and the `attention` function. Verify with app tests on a canned report
- [x] 3.2 Details: owning package (linked to `/packages/<pkg>`) and the difference (from `status <pkg>` file items). Verify with an app test on a canned `status <pkg>` report
- [x] 3.3 Actions: Adopt and Put back with a confirmation showing the diff ("no" default), and Edit via `openEditor("<pkg>:<src>")`. Verify with app tests (cancel runs nothing; confirm sends `adopt <dst>` / `apply <pkg> --files-only --yes`; Edit shows the stub message)

## 4. History

- [x] 4.1 `panels/history/`: runs newest first with time, command, changes and failures, and the `attention` function. Verify with an app test on a canned `log` report
- [x] 4.2 Run page `/history/<run>`: its changes from `entries[]`, failed first. Verify with a canned run that has 5 changes and 2 failures
- [x] 4.3 "Undo this run": a confirmation naming the run and its change count, "no" default, then `restore <run>`. Verify with app tests for confirm and cancel

## 5. Overrides

- [x] 5.1 `panels/overrides/`: scope, address, and stale/redundant marks with the lint message (from `lint`), plus the `attention` function. Verify with app tests on canned `override list` and `lint` reports
- [x] 5.2 Details: before and after values with the file and line (`show <address> --effective`), and Diff via `override diff <address>` in the diff viewer. Verify with an app test on canned reports
- [x] 5.3 Edit via `openEditor(<address>)`, and verify the stub message shows before `web-editor` lands

## 6. Integration

- [x] 6.1 Manual check on a real repo: mark a todo done and reopen it, adopt a deliberately modified file, undo that adopt run from History, and diff an override. Each shows its command line and headline, the views refresh on their own, and no CSP violations appear in the console
  - Done on a fixture repo in Chrome. `adopt` changes the repo, not the machine, so it records no run; the run undone from History was a Put back (`apply k --files-only --yes`). `restore` succeeded but records no run of its own, so it does not appear as the newest run (CLI behaviour, see design Risks). Found and fixed two foundation bugs on the way: asset URLs were relative, so deep links such as `/todo/k/perm` loaded a blank page (`publicPath: "/"` in `scripts/build.ts`), and the nav hid every attention count because `status --all` is `ok: false` (exit 2) whenever something needs attention (`nav.ts` now uses `failed()`).
