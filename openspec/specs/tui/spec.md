# tui Specification

## Purpose
Defines `dots ui`, a full-screen terminal browser for the whole setup. It shows the same data the CLI reports as JSON, in drill-down columns, and runs the same commands the CLI offers, so a person can explore and act in one place without leaving the CLI contract.

## Requirements

### Requirement: Parity with the CLI
Everything the TUI displays SHALL come from data that some `dots <command> --json` report contains. Every action the TUI performs SHALL be a `dots` command, and after running one the status bar SHALL show that command line and its result's headline.

#### Scenario: Ticking a todo shows its command
- **WHEN** the user ticks `karabiner/permissions` in the Todo panel
- **THEN** the action is recorded exactly as `dots todo done karabiner/permissions` would record it, and the status bar shows `ran: dots todo done karabiner/permissions`

#### Scenario: Command line accepts CLI syntax
- **WHEN** the user types `:upgrade bottom` and presses Enter
- **THEN** the same command as `dots upgrade bottom` runs

### Requirement: Where the TUI runs
`dots ui` SHALL refuse to start, exiting 64 with a hint to use `dots status`, when stdin or stdout is not a TTY, when `--json` is given, or when `TERM=dumb` or `DOTS_UI=plain` is set. It SHALL never write escape sequences to a pipe. With `NO_COLOR` set it SHALL run without color. On exit, and after a crash, the terminal SHALL be restored.

#### Scenario: Piped
- **WHEN** `dots ui | cat` runs
- **THEN** the exit code is 64, stdout is empty, and stderr suggests `dots status`

#### Scenario: Crash restores the terminal
- **WHEN** the TUI panics
- **THEN** raw mode, the alternate screen and mouse capture are turned off before the error is printed

### Requirement: Broken repo still opens
When the repo fails to load, the TUI SHALL open on Home and list the load errors as problems, each with its file and line. Panels that need the model SHALL show the load error instead of their content.

#### Scenario: Unknown package in a bundle
- **WHEN** `bundles/cli.toml` names a package that does not exist
- **THEN** `dots ui` opens, and Home lists the error with `bundles/cli.toml` and its line

### Requirement: Drill-down columns
The TUI SHALL show columns for views, list, details and, on terminals at least 140 columns wide, a preview of the item highlighted in the details. Opening an item SHALL shift the columns left, and going back SHALL shift them right. Below 100 columns only list and details are shown; below 60 columns, one column with a breadcrumb.

#### Scenario: Walking the dependency graph
- **WHEN** the user opens bundle `cli`, then package `kv`, then its dependency `rust`
- **THEN** the columns show `cli`, `kv` and `rust`, and going back three times returns to the bundle list

#### Scenario: Narrow terminal
- **WHEN** the terminal is 80 columns wide
- **THEN** only the list and details columns are shown

### Requirement: Panels
The views column SHALL list Home, Bundles, Packages, Files, Todo, History, Sources, Machine and Overrides, each with a count of the items that need attention (the count is left out when it is zero). Number keys `1`–`9` SHALL jump to them in that order.

#### Scenario: Attention counts
- **WHEN** 2 todos are pending and 1 file is modified
- **THEN** the views column shows `Todo 2` and `Files 1`

### Requirement: Home dashboard
Home SHALL answer first with a headline ("All good" or "N things need attention"). It SHALL then show, leaving out empty sections:
- problems: load and lint errors, failed steps of the most recent apply, and doctor failures;
- packages with updates, and bundles behind their source;
- todos left, with their `requires` badges;
- files that need attention;
- a one-line count of everything that is ok.

#### Scenario: Failure in the last apply
- **WHEN** the most recent apply failed to install `herdr`
- **THEN** Home lists `herdr` under problems, and opening it shows that run's details in History

#### Scenario: Healthy machine
- **WHEN** nothing needs attention
- **THEN** Home shows "All good" and one count line, with no empty section headings

### Requirement: Bundles panel
The Bundles panel SHALL list every bundle with its description, its package count and whether it applies on this machine. A bundle's details SHALL show what includes it, what it includes, and each package it provides, with the package's state and, for each package that does not apply here, the plain-language reason.

#### Scenario: Conditional member
- **WHEN** bundle `cli` lists `{ name = "wiremix", when = 'tag = "remote"' }` on a machine without the tag `remote`
- **THEN** `wiremix` is shown as not applying here, with the reason "only on machines tagged remote"

### Requirement: Package details
A package's details SHALL show, in separate sections: why it is here (its inclusion paths), conditions with their verdict on this machine, provider choice, configuration (each setting's value and where it was set), depends on, needed by (packages and bundles listed separately), files and todos. `Tab` SHALL move between sections. Opening an entry under depends on or needed by SHALL open that package or bundle.

#### Scenario: Needed by
- **WHEN** package `kv` requires `rust`, and bundle `dev` lists `rust`
- **THEN** the details of `rust` list `kv` under packages and `dev` under bundles in its needed-by section

#### Scenario: Setting provenance
- **WHEN** setting `kv.github_user` is set in `machine.toml`
- **THEN** the configuration section shows its value and says it was set in `machine.toml`

### Requirement: Todo panel
The Todo panel SHALL list manual actions grouped by package, pending ones first, then done, skipped and automatically closed ones in a collapsed section. The preview SHALL render the highlighted action's markdown. `Space` SHALL toggle the highlighted action between pending and done, `s` SHALL skip it and `c` SHALL run the self-checks.

#### Scenario: Closed actions folded
- **WHEN** the Todo panel opens with one done action
- **THEN** the done action is hidden in a collapsed "1 done, skipped or closed automatically" row, and opening that row shows it

### Requirement: Highlight after a tick
After an action is marked done or skipped, the highlight SHALL move to the next open action (the one before it when it was the last). After an action is reopened, the highlight SHALL stay on it.

#### Scenario: Tick off and on
- **WHEN** the user presses `Space` on a pending action, then `Space` again
- **THEN** it is first marked done (`dots todo done <id>`), and the highlight moves to the next open action; back on it in the closed section, `Space` marks it pending again (`dots todo reopen <id>`) and it stays highlighted

### Requirement: Markdown preview command
Markdown previews SHALL be rendered by the command in `ui.toml` `previewer.markdown`, with the markdown on stdin and `{width}` replaced by the preview width, and its ANSI colors kept. When the setting is absent, the command is missing or it fails, a built-in renderer SHALL be used.

#### Scenario: External viewer
- **WHEN** `previewer.markdown = "bat -l md --color=always --style=plain"` and `bat` is installed
- **THEN** the preview shows `bat`'s colored output

#### Scenario: Viewer missing
- **WHEN** the configured command is not on `PATH`
- **THEN** the preview is rendered by the built-in renderer, and the status bar says the previewer was not found

### Requirement: Files panel
The Files panel SHALL list managed files, with those that need attention first, each with its state and mode. Details SHALL show the owning package and the difference from what dots would write. Actions SHALL be: adopt the file's current content (`dots adopt <path>`), put dots' version back (`dots apply <pkg>`), and edit the source in `$EDITOR`.

#### Scenario: File changed by an app
- **WHEN** `~/.claude/settings.json` is `modified`
- **THEN** it is listed first, and `A` runs `dots adopt ~/.claude/settings.json` after a confirmation

### Requirement: History panel
The History panel SHALL list runs from `dots log`, newest first, each with its time, command, number of changes and number of failures. Details SHALL list each change of the run. "Undo this run" SHALL run `dots restore <run-id>` after a confirmation.

#### Scenario: Run with failures
- **WHEN** a run had 5 changes and 2 failures
- **THEN** its row shows both counts, and its details show the failed steps first

### Requirement: Machine panel
The Machine panel SHALL show the machine's name, platform chain, tags and facts with their sources, the bundles active and skipped here, and the packages skipped here, each skipped entry with its plain-language reason.

#### Scenario: Skipped package
- **WHEN** package `apt` only applies on Linux and the machine runs macOS
- **THEN** the Machine panel lists `apt` as skipped here, with the reason "only on Linux"

### Requirement: Overrides panel
The Overrides panel SHALL list overrides with their scope (repo or machine), their address and whether they are stale or redundant. Details SHALL show the value before and after the override, and the file and line that set it. Actions SHALL be: edit (`dots override edit <address>`) and diff (`dots override diff <address>`).

#### Scenario: Stale override
- **WHEN** an override's target no longer exists
- **THEN** it is marked stale, with the lint message as its reason

### Requirement: Sources panel
The Sources panel SHALL list upstream sources with how far behind each one is, using `dots sources --json`. While that command is not implemented, the panel SHALL say that sharing is not available yet, and Home SHALL leave out bundle updates.

#### Scenario: Sources not implemented
- **WHEN** `dots sources --json` reports `not-implemented`
- **THEN** the Sources panel shows that sharing is not available yet, without an error

### Requirement: Cached data and refresh
The TUI SHALL draw from cached data immediately and load fresh data in the background without blocking input. Each panel SHALL say how old its data is, and draw data past its TTL as stale. `r` SHALL refresh the focused panel and `Ctrl-r` everything, ignoring TTLs. Startup results SHALL be kept in `<cache>/tui/` and drawn as stale on the next launch.

#### Scenario: Opening with a warm cache
- **WHEN** `dots ui` starts and cached status data from 10 minutes ago exists
- **THEN** Home shows that data and "checked 10m ago" before the background refresh finishes

#### Scenario: Opening from the launch snapshot
- **WHEN** `dots ui` starts and the previous session left a launch snapshot for the same repo, machine and home
- **THEN** the first frame draws Home from that snapshot, muted with its age, and the fresh results replace it as they arrive

#### Scenario: A snapshot from elsewhere
- **WHEN** the launch snapshot was taken for another repo, machine, home or dots version, or does not parse
- **THEN** it is not shown, and the panels load as on a first launch

#### Scenario: Refresh everything
- **WHEN** the user presses `Ctrl-r`
- **THEN** installed and latest versions are fetched again, regardless of their TTL

### Requirement: Apply and other commands that need the terminal
`a` (apply) and `u` (upgrade) SHALL first show the plan inside the TUI. On confirmation, the TUI SHALL hand the terminal to the normal command (leaving the alternate screen and turning mouse capture off), wait for a key when it finishes, and resume with refreshed data. Editing in `$EDITOR` SHALL work the same way.

#### Scenario: Apply from the TUI
- **WHEN** the user presses `a` and confirms the plan
- **THEN** `dots apply` runs in the normal terminal with its usual progress and prompts, and the TUI returns afterwards with the new state

### Requirement: Keyboard navigation
Every action SHALL be reachable from the keyboard. The defaults SHALL include `h`/`j`/`k`/`l` and the arrow keys for moving, `Enter` to open, `g`/`G` and `Home`/`End`, `Ctrl-d`/`Ctrl-u` and `PgDn`/`PgUp`, `/` to filter with `n`/`N`, `:` for the command line, `.` for the action menu, `?` for help, and `q` to quit.

#### Scenario: Arrows and vim keys are the same
- **WHEN** the user presses `j` or `Down`
- **THEN** the highlight moves down one row in both cases

### Requirement: Confirming destructive actions
Actions that undo or remove (restoring a run, removing an override, adopting over repo content) SHALL be reachable only from the action menu or the command line, and SHALL ask for confirmation, with "no" as the default.

#### Scenario: Undo a run
- **WHEN** the user picks "Undo this run" from the action menu
- **THEN** a confirmation naming `dots restore <run-id>` is shown, and pressing Enter cancels

### Requirement: Mouse
When mouse support is on (the default), a click SHALL select, a double-click SHALL open, the wheel SHALL scroll the column under the pointer, a right-click SHALL open the action menu for the item under the pointer, and footer hints SHALL be clickable. `ui.toml` `mouse = false` or `--no-mouse` SHALL turn mouse capture off.

#### Scenario: Wheel over the preview
- **WHEN** the focus is on the list and the user scrolls the wheel over the preview
- **THEN** the preview scrolls and the focus stays on the list

#### Scenario: Mouse off
- **WHEN** `mouse = false`
- **THEN** the terminal's own text selection works and every action is still reachable from the keyboard

### Requirement: Rebindable keys
Key bindings SHALL be defined by action names, and `ui.toml` `[keys]` SHALL rebind any action (for example `tick = "x"`). An unknown action name or an invalid key SHALL be reported as a `ui.toml` error, and the defaults used.

#### Scenario: Rebinding tick
- **WHEN** `[keys] tick = "x"`
- **THEN** `x` toggles a todo and the footer shows `x` for it

### Requirement: Readable wording
States SHALL use the shared state vocabulary with symbol and word, never color alone. Conditions SHALL be shown in plain language with their verdict on this machine. Errors SHALL be shown as sentences, with the error code in the details.

#### Scenario: Monochrome
- **WHEN** the TUI runs with `NO_COLOR=1`
- **THEN** it draws no colors, and every non-ok row shows a symbol and a state word

### Requirement: Categories in the Packages panel
When the repo has category folders under `packages/`, the Packages list SHALL show each top-level category as a folder row with its package count, and the number of its packages that need attention when that is not zero. Packages with no category SHALL be listed beside the folders. Opening a folder SHALL drill in through the columns, showing its subfolders and its packages in the usual state sections.

#### Scenario: Folder rows
- **WHEN** `packages/cli/` holds 40 packages, 2 of them outdated
- **THEN** the Packages list shows a `cli/` row with `40 packages` and `2 need attention`

#### Scenario: Drill into a nested category
- **WHEN** the user opens `desktop/`, then `linux/`
- **THEN** the breadcrumb reads `Packages › desktop › linux` and the list shows the packages of `packages/desktop/linux/` and its subfolders

#### Scenario: Flat repo
- **WHEN** the repo has no category folders
- **THEN** the Packages list looks as it did before categories existed

### Requirement: Attention stays at the top level
The top-level Packages list SHALL keep a "Needs attention" section listing every package that needs attention, from every folder, each with its category shown.

#### Scenario: Outdated package in a folder
- **WHEN** `ripgrep` in `packages/cli/` is outdated
- **THEN** the top-level list shows `ripgrep` under "Needs attention" with its category `cli`, and it is also listed inside `cli/`

### Requirement: Categories in the Bundles panel
When the repo has category folders under `bundles/`, the Bundles list SHALL show them as folder rows with their bundle count, and opening a folder SHALL show its bundles in the "Applies here" and "Not on this machine" sections.

#### Scenario: Bundle folder
- **WHEN** `bundles/mac/` holds `mac-desktop` and `mac-extra`
- **THEN** the Bundles list shows a `mac/` row with `2 bundles`, and opening it lists both bundles

### Requirement: Filter searches inside folders
A filter typed on a Packages or Bundles list SHALL match the items in every folder below that list, shown in one flat list with each item's category, and SHALL also match folder names.

#### Scenario: Filter from the top level
- **WHEN** the user types `/rip` on the top-level Packages list and `ripgrep` lives in `packages/cli/`
- **THEN** `ripgrep` is shown with its category `cli`

### Requirement: Package details show the folder
A package's details SHALL show its directory in the repo when the package sits in a category folder. A package at the top level of `packages/` SHALL show no directory line, so flat repos look as before.

#### Scenario: Nested package
- **WHEN** the user opens `ripgrep`, which lives in `packages/cli/ripgrep/`
- **THEN** the details header shows `packages/cli/ripgrep`

#### Scenario: Top-level package
- **WHEN** the user opens `git`, which lives in `packages/git/`
- **THEN** the details show no directory line

### Requirement: Unselected packages in folders
Packages that no bundle on this machine uses SHALL be listed dimmed in their folder, in a "Not used on this machine" section, and counted in the folder's package count. They SHALL NOT appear in "Needs attention" and do not count toward attention.

#### Scenario: Linux folder on a Mac
- **WHEN** the user opens `desktop/` on a Mac and `packages/desktop/linux/` holds 9 packages only the `linux` bundle uses
- **THEN** a `linux/` folder row shows `9 packages`, and inside it the 9 packages are listed dimmed under "Not used on this machine"

### Requirement: Category column fits
In the top-level "Needs attention" section, the category column SHALL be as wide as the longest category shown, so categories are not cut; the version text is shortened first when space is short.

#### Scenario: Nested category at 140 columns
- **WHEN** `neovim` in `packages/editor/nvim/` needs attention and the list is 140 columns wide
- **THEN** its category reads `editor/nvim` in full
