# Proposal

## Why

`dots` answers every question one command at a time. Browsing how things relate (a bundle's packages, a package's conditions, configuration and dependencies, what is left to do) means running many commands and reading many reports. A full-screen, yazi-style TUI lets a person explore and act on the whole setup in one place. The CLI and `--json` stay the primary interface for agents and scripts. v1 deferred the TUI (`implement-dots-v1` design D9) on the condition that it reuse the same reports. This change follows on from v1 and ships after it.

## What Changes

- **`dots ui`**: a new full-screen TUI with Miller columns (views | list | details | preview), where moving right drills in. Bare `dots` stays the text dashboard. A `ui.toml` opt-in can make bare `dots` open the TUI on a TTY.
- **Panels**:
  - **Home** (dashboard): problems (load and lint errors, failures in the last apply, doctor findings), packages and bundles with updates, todos left, files that need attention, a count of what is ok.
  - **Bundles**: the packages each bundle provides, with every condition evaluated on this machine and explained in plain words.
  - **Packages**: conditions, configuration with where each value came from, depends on, needed by (packages and bundles, in separate sections), files, todos, and provider choice.
  - **Todo**: a scrollable list with a markdown preview through a configurable external viewer (`bat`, `glow`, ...), with a built-in fallback. One key ticks an item off or on.
  - **Files**, **History**, **Machine**, **Overrides**.
  - **Sources**: a placeholder until `sources --json` exists. It is wired to that command's contract.
- **Parity rules**: the TUI only shows data that some `--json` command returns, and every TUI action has a CLI command. The TUI shows the command it ran.
- **Input**: vim keys (`hjkl`), arrows and mouse (click, double-click, wheel, right-click action menu). The mouse can be turned off. Keys can be rebound in a `[keys]` table.
- **Caching**: expensive data (installed versions, latest versions, upstream revisions) comes from TTL caches and is refreshed on command (`r` / `Ctrl-r` in the TUI, `--refresh` in the CLI). Every JSON report says when its data was checked.
- **CLI additions the TUI needs** (useful on their own as well):
  - `dots todo reopen <id>`, and each action's body in `dots todo --json`;
  - "needed by" (reverse dependencies) and per-condition verdicts in the JSON of `show` and `status <pkg>`;
  - a bundle view in `show` (its packages, and whether each applies here and why);
  - "skipped on this machine, and why" in `facts`;
  - `checked_at` in reports that use cached data, and `--refresh` plus a configurable cache TTL.

## Capabilities

### New Capabilities
- `tui`: the full-screen interactive browser: layout, panels, navigation (keyboard and mouse), actions and how they map to CLI commands, previews, background loading and refresh, behavior on a broken repo and in a terminal that can't run it.

### Modified Capabilities
- `history`: records the command of each run, and adds a per-run summary to `log --json`.
- `manual-actions`: adds `todo reopen`, and the action body in the list JSON.
- `status-inventory`: adds needed-by and condition verdicts in the package views, the bundle view, the skipped-here list in `facts`, data age (`checked_at`), `--refresh` and a configurable cache TTL.
- `terminal-ui`: adds `ui.toml` keys for the TUI (`mouse`, `[keys]`, `previewer`, the home-screen opt-in).
- `cli-surface`: adds the `dots ui` command, and makes its non-TTY and `--json` behavior part of the command contract.

## Impact

- **Sequencing**: starts after `implement-dots-v1` is shipped and archived. The base specs of the modified capabilities only reach `openspec/specs/` when v1 is archived. If `sources --json` (v1 tasks 6.1–6.6) is still missing when this change starts, the Sources panel ships as a placeholder.
- **Code**: a new `dots-tui` crate. `dots-cli` gains the `ui` subcommand and the CLI additions above. The report and query functions in `dots-cli` are moved behind an in-process API that both the handlers and the TUI call.
- **Dependencies**: `ratatui` and `crossterm` (plus a crate that turns ANSI into ratatui text, for external previews). They are used only by `dots-tui`, so the rest of the CLI and its output tiers stay unchanged.
- **Tests**: ratatui `TestBackend` golden snapshots, consistent with the existing golden tests; JSON schema updates for the extended reports (`schemas/`).
- **Docs**: `UX.md` gets a TUI section; `docs/commands.md` and `skill/dots/SKILL.md` gain the new CLI commands. The skill notes that agents should keep using the CLI.
