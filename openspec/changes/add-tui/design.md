# Design

## Context

See proposal.md for the motivation.

- `dots-cli` handlers return a `dots_core::Report`: JSON `data` plus human `blocks`. `dots-ui` renders those blocks in the Plain, Basic and Rich tiers with its own renderer (on `rustix`; no ratatui).
- Everything the panels show is already computed by existing commands on the v1 code line: `status`, `outdated`, `doctor`, `lint`, `show --effective`, `why`, `facts`, `todo`, `override`, `config`, `restore` and the journal. The gaps are listed under "CLI additions" in the proposal.
- `inspect.rs` has a per-provider `LatestCache` (`<cache>/latest/<provider>.json`, a `fetched` timestamp, a 6h `LATEST_TTL_SECS`), and `outdated --refresh` refreshes it. Status must never block on the network (`status-inventory`).
- The codebase is synchronous: no async runtime.

## Goals / Non-Goals

**Goals:**
- A TUI that can never know more than `--json` exposes, and never do more than the CLI can.
- Opens fast: it draws from cache first and fills in from the background.
- Keyboard-complete; the mouse is optional.
- Snapshot-testable, like the existing golden tests.

**Non-Goals:**
- Replacing bare `dots` or the text renderers. The TUI is a separate surface.
- Editing repo TOML in forms. Edits go to `$EDITOR` (`e`), or to the existing commands (`config set`, `override edit`, `pin`).
- Running apply's progress UI inside ratatui (see D5).
- Windows-specific terminal work beyond what crossterm gives for free.

## Decisions

### D1. The TUI reads only `Report.data`, through an injected backend

```
  CLI args --> app::run --> handlers::dispatch --> Report { data, blocks } --> text tiers / --json
                                   ^
  dots ui --> dots_tui::run(&backend)          backend.run(argv) -> Report    (in-process)
                  |                            backend.run_in_terminal(argv) -> exit code
                  +-- reads only report.data   (a child `dots` process, see D5)
```

- `dots-tui` depends only on `dots-core` (for `Report`) and the terminal crates. It defines a `Backend` trait: `run(argv) -> Report` and `run_in_terminal(argv) -> i32`. `dots-cli` implements it by parsing the argv with the same clap command and calling `handlers::dispatch` with JSON output options, so nothing is printed while the TUI owns the screen. `dots-cli`'s `ui` handler calls `dots_tui::run(&backend, opts)`.
- **Why:** a `dots-tui` that depends on `dots-cli` would be a crate cycle (the `dots` binary lives in `dots-cli`). Injecting the backend breaks the cycle. It also enforces the parity rule mechanically: the TUI only ever sees `Report`s, so a panel that needs a field forces that field into the JSON contract (and its schema), and agents get it too.
- **Alternatives:**
  - Shelling out to `dots --json` for every query. It's the purest form of the contract, but costs process startup and a 1–4s repo load per call. It's used only for commands that need the terminal (D5).
  - Passing typed engine structs directly. It's faster to write, but lets the TUI show things the JSON doesn't have, which breaks parity without anyone noticing.

### D2. Actions are CLI commands

- Each TUI action is built as an argv (`["todo", "done", "karabiner/permissions"]`) and run through the backend (D1). The status bar shows `ran: dots todo done karabiner/permissions` along with the result's headline.
- The `:` command line parses exactly the same way as the CLI (clap), so anything typed there can be pasted into a shell.
- **Why:** there is a single code path, so parity holds by construction, and the TUI teaches the CLI.

### D3. Layout: Miller columns over a navigation stack

```
 +--------+--------------+----------------------+------------------+
 | views  | list         | details (sections)   | preview (>=140c) |
 +--------+--------------+----------------------+------------------+
   drill in (l / Enter / Right / double-click): the columns shift left
   back (h / Left / Backspace): they shift right
```

- The state is a stack of `Node`s (View, Bundle, Package, Todo, File, Run, Source, Override). Columns show the top 3 or 4 nodes, depending on width. Below 100 columns only list and details are shown; below 60, a single column with a breadcrumb.
- Package details are made of sections (Why it's here, Conditions, Provider, Configuration, Depends on, Needed by, Files, Todo). `Tab` moves between sections, and a highlighted row inside a section (for example a dependency) is what fills the preview column. Drilling in on it pushes that package, so the dependency graph can be walked like a folder tree.
- **Alternative:** tabs with a fixed layout per panel. Rejected, because it loses graph browsing, which is the main value of the yazi model.

### D4. Background loading and caches

```
  UI thread (event loop, draws)  <--- mpsc ---  worker pool (std threads)
     | requests Load(node), Refresh(kind)          runs query fns, writes caches
     +-- draws the cached value now, marks it stale, swaps it in when the result arrives
```

| Data | Source | Default policy |
|---|---|---|
| Repo model, lock, conditions, settings, todo state, journal | files | loaded live; reloaded when the repo or state changes (mtime check on focus and on `r`) |
| Installed versions | provider `installed()` | new `<cache>/installed/<provider>.json`, TTL 15 min, replaced after every apply |
| Latest versions | existing `LatestCache` | TTL 6h, unchanged |
| Upstream revisions | `sources` (once it exists) | `<cache>/sources/`, TTL 6h |
| Todo self-checks | runs scripts | never automatic; only `c` or after apply |

- The TTLs live in `ui.toml` `[cache]` (`installed = "15m"`, `latest = "6h"`, `sources = "6h"`). They are per-user preferences, not repo policy. The CLI reads the same values.
- Every report that uses a cache gets `checked_at` (RFC 3339) for each area. Panel headers show it as "checked 2h ago", and stale data is drawn muted.
- `r` refreshes the focused panel's data and `Ctrl-r` refreshes all of it, ignoring TTLs. The CLI equivalent is `--refresh` on `status`, `outdated` and (later) `sources`.
- **Alternative:** an async runtime (tokio). Rejected: the codebase and providers are synchronous, and a few threads with channels are enough.

### D5. Apply, upgrade and interactive commands leave the alternate screen

- `a`/`u` first show the plan inside the TUI (using `plan --json`). On confirm, the TUI suspends (leaves the alternate screen, turns raw mode and mouse capture off), runs the normal streamed `apply` as a child `dots` process (`std::env::current_exe()`) with its existing progress, sudo and interactive-step handling, waits for a key, and resumes with refreshed data.
- The same suspend is used for `$EDITOR`, the pager and interactive todo actions.
- **Why:** the existing progress UI, the sudo flow and hand-off to interactive steps already work and are tested. Rebuilding them in ratatui would duplicate the hardest part of the UX.

### D6. Markdown preview through an external command

- `ui.toml` `previewer.markdown`, e.g. `"glow -s auto -w {width} -"` or `"bat -l md --color=always --style=plain"`. The body is passed on stdin, and the output is converted from ANSI to ratatui text and cached per id, revision and width.
- When the command is missing or fails, a built-in renderer (pulldown-cmark: headings, lists, emphasis, code, links) is used.
- The same mechanism is used for file previews and diffs (`previewer.text`, `previewer.diff`), which defaults to the existing structural diff.

### D7. Input: keymap as data, mouse through a hit-test layer

- Default bindings: `hjkl` and arrows, `g`/`G`, `Ctrl-d`/`Ctrl-u`, `J`/`K` (preview), `Tab`, `1`–`8`, `/`, `n`/`N`, `:`, `?`, `Space` (tick), `r`/`Ctrl-r`, `a`, `u`, `d`, `e`, `.` (action menu), `q`/`Esc`. Destructive actions (restore a run, remove an override) are only in the `.` menu and `:`, and always ask to confirm.
- Bindings resolve through a `Keymap` table loaded from defaults merged with `ui.toml` `[keys]`, so the code refers to actions rather than keys.
- Mouse: every drawn region is recorded with an element id each frame. Clicks, double-clicks (a 400 ms window), right-clicks and the wheel are mapped through that table. The wheel scrolls the column under the pointer. Footer hints and the "checked ..." label are clickable.
- `mouse = false` in `ui.toml`, or `--no-mouse`, turns capture off. Help says to hold `Shift` (or `Option` on iTerm2) to select text.

### D8. Plain-language conditions

- Condition verdicts come from the evaluator (`dots-facts` `cond`) as structured data: the expression, each leaf with its fact value, and an overall verdict. A shared phrasing function turns that into text such as "only on machines tagged remote. This machine: no (tags: work, gui)".
- The phrasing lives in `dots-cli` (next to `wording.rs`), so `show` and `status <pkg>` print the same sentence.

### D9. Sources ships as a placeholder until `sources --json` exists

- The panel and the Home "bundle updates" line are coded against the `sharing-sources` JSON contract. When the command reports `not-implemented`, the panel shows "Sharing comes with sources support" and the Home line is left out.
- Because v1 ships before this change, the placeholder is expected to be unused. It exists so this change doesn't depend on the order in which v1 tasks finish.

### D10. Where the TUI refuses to run

- `dots ui` without a TTY, with `--json`, or in the Plain tier (`TERM=dumb`, `DOTS_UI=plain`) exits with a usage error and a hint (`dots status`). It never prints escape sequences into a pipe.
- On a repo that fails to load, it opens on Home with the problems listed. The panels that need the model show the load error instead of their content.

## Risks / Trade-offs

- [Panels push many fields into the JSON contract] → Each new field is added to `schemas/` and covered by the existing JSON contract tests. Fields are only added when a panel or an agent needs them.
- [Moving the query functions out of the handlers is a broad refactor of `dots-cli`] → Done one command at a time, with the golden tests unchanged. It's a no-op for the CLI.
- [ANSI conversion of the external previewer's output can lose formatting or misalign wide characters] → The built-in renderer is used as a fallback; output is cached and drawn with a width-aware wrapper.
- [Mouse capture breaks native text selection] → It can be turned off; Help gives the modifier key to hold.
- [The installed-version cache shows stale "missing"/"ok" after changes made outside dots (e.g. `brew upgrade`)] → It's drawn muted with its age, a 15-minute TTL, and `r` refreshes it. Apply always replaces it.
- [Terminal left broken after a panic] → A panic hook and a drop guard restore the terminal before printing the error.

## Migration Plan

Additive: a new command and new JSON fields, with no change to existing output. Rollback means removing the `ui` subcommand. The CLI additions remain useful on their own.

## Open Questions

- Default previewer when both `glow` and `bat` are installed (prefer `glow`, which renders, over `bat`, which highlights). Settled when we see real output.
- Whether to add a file watcher (notify) instead of mtime checks, if reloading on focus feels slow.
