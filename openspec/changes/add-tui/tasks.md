# Tasks

## 1. CLI additions (backend)

- [x] 1.1 Add `dots todo reopen <id>` (pending again, records the time; no-op on pending; unknown id fails like `done`) and a `body` field on every action in `dots todo --json`. Update `schemas/dots-todo.schema.json`, `docs/commands.md` and the signature table/goldens. Verify with tests for the undo-a-tick, already-pending and body-in-the-list scenarios.
- [x] 1.2 Add structured condition verdicts with a shared plain-language phrasing (tag, os/platform, fact comparisons, `and`/`or`/`not`), and `skipped` (bundles and packages that do not apply here, with kind, name and reason) in `dots facts --json`. Update the facts schema. Verify with unit tests for the phrasing of each condition form, and the Linux-only-package-on-macOS scenario.
- [x] 1.3 Add `depends_on` (constraint and state), `needed_by.packages` (with constraint) and `needed_by.bundles`, and condition verdicts to `dots status <pkg>` (JSON and the human deep view). Update the status schema and goldens. Verify with the required-and-listed and requirement-state scenarios.
- [x] 1.4 Add the `bundles` inventory to `dots status --all --json` (name, description, applies with reason, included_by, includes, packages with verdict and state). Update the schema. Verify with the conditional-member scenario.
- [x] 1.5 Add the per-provider installed-version cache (default TTL 15m, replaced by `apply`/`upgrade` for the providers they ran), `ui.toml` `[cache]` (`installed`, `latest` durations, with file-and-line errors for invalid values), `checked_at` in `status` and `outdated` JSON, and `--refresh` on `status`. Verify with the warm-cache, apply-refreshes, forced-refresh, custom-TTL and invalid-duration scenarios.
- [ ] 1.6 Record the command line of each journal run, and add `runs` (id, start time, command or null, changes, failures; newest first) to `dots log --json`. Update the log schema. Verify with the run-summary and old-runs scenarios.
- [ ] 1.7 Add `diff` (structural for structured formats, line diff for text, reusing the plan/adopt diff code) to non-ok files in `dots status <pkg>` JSON and the human deep view. Verify with the modified-settings-file scenario.

## 2. TUI foundation

- [ ] 2.1 Create the `dots-tui` crate (ratatui, crossterm) with the `Backend` trait (`run(argv) -> Report`, `run_in_terminal(argv) -> i32`), a terminal guard (raw mode, alternate screen, mouse capture, restored on drop and in a panic hook) and a fake backend for tests. Verify that `cargo test -p dots-tui` runs a `TestBackend` snapshot of an empty frame.
- [ ] 2.2 Add the `dots ui [--no-mouse]` command in `dots-cli`: the `Backend` implementation (clap parse plus `handlers::dispatch` with JSON options, nothing printed), the refusal rules (non-TTY, `--json`, `TERM=dumb`, `DOTS_UI=plain`; `NO_COLOR` runs without color), `ui.toml` `home = "ui"` for bare `dots`, help, completions and `docs/commands.md`. Verify with the piped, JSON-is-refused, help-lists-ui and agent-runs-bare-dots scenarios.
- [ ] 2.3 Implement the event loop with background workers (std threads and channels), a per-query result cache with data age, stale drawing, `r` (focused panel) and `Ctrl-r` (everything, passing `--refresh`). Verify with a fake backend that input is handled while a slow query runs, and with the warm-cache and refresh-everything scenarios.
- [ ] 2.4 Implement the drill-down columns over a navigation stack (views | list | details | preview at >=140 columns; list+details below 100; a single column with a breadcrumb below 60), sections with `Tab`, and the views column with attention counts and `1`-`9`. Verify with snapshot tests at 160, 120, 80 and 50 columns, and the walking-the-graph scenario.
- [ ] 2.5 Implement the keymap as data (defaults for vim keys and arrows, `ui.toml` `[keys]` overrides with errors for unknown actions or keys), filtering with `/` and `n`/`N`, help (`?`), the `:` command line (CLI syntax through the backend, with `ran: dots ...` in the status bar), the `.` action menu, and confirmations that default to no. Verify with the arrows-and-vim-keys, rebinding-tick, command-line and undo-a-run scenarios.
- [ ] 2.6 Implement the mouse through a per-frame hit-test table: click to select, double-click to open, the wheel over the column under the pointer, right-click for the action menu, clickable footer hints and data age; off with `mouse = false` or `--no-mouse`. Verify with unit tests that feed synthetic mouse events, and the wheel-over-the-preview and mouse-off scenarios.
- [ ] 2.7 Implement handing the terminal to a child `dots` process (suspend, run, "press any key", resume and refresh) for apply, upgrade, `$EDITOR` and the pager; the plan is shown in the TUI first (`plan --json`). Verify with a test that the guard is released and re-acquired around a fake child, and by running apply from the TUI on a sandbox `--home`.

## 3. Panels

- [ ] 3.1 Home: the headline, problems (load and lint errors with file and line, failed steps of the last run from `log`, doctor failures), updates, todos with badges, files, and the ok count line; it opens on a broken repo. Verify with snapshots for the healthy, failure-in-the-last-apply and unknown-package-in-a-bundle scenarios.
- [ ] 3.2 Bundles: the list with description, count and applies-here, and details with included-by, includes and members with state and plain-language reasons; drilling into a member opens the package. Verify with the conditional-member snapshot.
- [ ] 3.3 Packages: the list (from `status --all`) and details with sections why-it's-here, conditions, provider, configuration with provenance (`config`), depends on, needed by (packages and bundles separately), files and todos; drilling through depends-on and needed-by entries. Verify with the needed-by and setting-provenance snapshots.
- [ ] 3.4 Todo: grouped by package, pending first, collapsed done/skipped/auto section; `Space` toggles done/reopen keeping the highlight, `s` skip, `c` check, `o` opens declared links; the markdown preview through `previewer.markdown` (stdin, `{width}`, ANSI kept, cached by id, revision and width) with a built-in renderer as fallback. Verify with the tick-off-and-on, external-viewer and viewer-missing scenarios.
- [ ] 3.5 Files: attention first, state and mode, details with the owning package and the difference; `A` adopt (confirmed), apply the package, `e` edit the source, `d` diff in the preview. Verify with the file-changed-by-an-app scenario.
- [ ] 3.6 History: runs from `log --json` grouped by run id (time, command, changes, failures), details with failures first, and "Undo this run" (`restore`, confirmed) in the action menu. Verify with the run-with-failures snapshot.
- [ ] 3.7 Machine: name, platform chain, tags, facts with sources, active and skipped bundles, and skipped packages with reasons. Verify with the skipped-package snapshot.
- [ ] 3.8 Overrides: scope, address and stale/redundant marks (from `override` and `lint`), details with before and after values and file and line; edit and diff actions. Verify with the stale-override snapshot.
- [ ] 3.9 Sources: list from `sources --json`, or the not-available-yet message when it reports `not-implemented`; Home leaves out bundle updates in that case. Verify with the sources-not-implemented snapshot.

## 4. Documentation and integration

- [ ] 4.1 Document the TUI: a `UX.md` section (layout, panels, keys, mouse, previewer, caches), the `ui.toml` keys in `docs/`, and a note in `skill/dots/SKILL.md` that agents use the CLI rather than `dots ui`. Verify that the README/docs command test passes with `ui` and `todo reopen`.
- [ ] 4.2 Run the TUI against the real `~/dotfiles` in tmux at 160, 120 and 80 columns: walk every panel, drill bundle → package → dependency, tick and untick a todo, refresh, use the mouse, and quit with the terminal restored. Verify that `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings` pass.

## Workflow follow-up

- Archive `implement-dots-v1` before archiving this change, so the modified capabilities' base specs exist.
