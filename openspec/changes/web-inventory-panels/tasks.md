# Tasks

## 1. Shared inventory helpers

- [x] 1.1 `app/panels/_inventory/tree.ts`: build the folder tree from `items[].path`, `bundles[].path` and `unselected[].path`, with item and attention counts (unselected never counted). Verify with bun tests on a categorized fixture report and a flat one
- [x] 1.2 `app/panels/_inventory/filter.ts`: match item and folder names below a folder, returning a flat list with categories. Verify with bun tests (`rip` finds `cli/ripgrep`; a folder name matches)
- [x] 1.3 Windowed list rendering for long sections, and verify with a test that a 250-row section mounts only the visible rows
- [x] 1.4 Add the allowlist block to `server/dots.ts` (queries: `status <name>`, `show <name> --effective`, `why <name>`, `plan <name>...`, `config list`; run: `apply <name>... --yes`), and verify with bun tests that these pass and that `apply -x` and `apply` without `--yes` are refused

## 2. Packages view and package page

- [x] 2.1 `panels/packages/`: top-level sections with "Needs attention" first (with category), state sections, top-level folders, and "Not used on this machine" dimmed. Fill in `panels/packages/attention.ts` (imported by the registry). Verify with app tests on canned `status --all` reports (categorized and flat)
- [x] 2.2 Folder drill-down via `?folder=`, with a breadcrumb, and the filter via `?q=` kept in the address. Verify that loading `/packages?folder=desktop/linux` and `/packages?q=rip` directly renders the expected rows
- [x] 2.3 Package page `/packages/<name>`: why it is here, conditions and verdicts, provider and candidates, versions, settings with where each was set (`config list`), depends on, needed by (packages and bundles separately), files, todos, recent history, and the directory line only for categorized packages. Verify with app tests on a canned `status <pkg>` report, and the unknown-package error with its code
- [x] 2.4 Links: depends on, needed by, included by and provides go to package and bundle pages; files go to `/files?path=…` and todos to `/todo/<id>`. Verify with a test that each rendered name is a link to the right address
- [x] 2.5 Prefetch `status <pkg>` after a 150 ms hover or focus, and verify with a test that the query fires once and not on fast mouse-overs

## 3. Bundles view and bundle page

- [x] 3.1 `panels/bundles/`: "Applies here" and "Not on this machine" sections, folders, filter, and the `attention` function. Verify with app tests on categorized and flat bundles
- [x] 3.2 Bundle page `/bundles/<name>`: included by, includes, and provided packages with their state and the reason when they don't apply here. Verify with a canned report containing a macOS-only package on Linux

## 4. Apply from a page

- [x] 4.1 `_inventory/apply-dialog.tsx`: fresh `plan <name>`, steps shown, "Nothing to apply" when empty, and on confirm `run(["apply", name, "--yes"])` with the result in the command bar. Verify with app tests using a fake `run()` (confirm runs once; cancel runs nothing; an empty plan never calls `run()`)
- [x] 4.2 Add the Apply action to the package and bundle pages, disabled with a "busy" note while a run is active. Verify with a test against a fake busy state

## 5. Machine and Sources

- [x] 5.1 `panels/machine/`: name, platform chain, tags, facts with sources, bundles active and skipped, packages skipped, with reasons, and the `attention` function (skipped items are not attention). Verify with an app test on a canned `facts` report
- [x] 5.2 `panels/sources/` and `/sources/<name>`: sources and copies with how far behind each is, and "sharing is not available yet" when the command is unavailable. Verify with app tests for both reports

## 6. Integration

- [ ] 6.1 Manual check on a real repo (about 230 packages): `/packages` renders in under 200 ms from the cached `status --all`, drill-down, filter and deep links work after a reload, and applying a package shows the plan and then the headline
  - Checked on the real repo (229 packages): `/packages` renders in about 15 ms from the cached report; folder, filter and package/bundle deep links survive a reload; nav attention counts show; Machine and Sources load; no CSP errors. The Apply dialog showed the fresh plan with "No" focused and Escape cancelled. Left unchecked: the confirmed `apply` was not run on the real machine (it would change it); the confirm path is covered by app tests with the fake run.
