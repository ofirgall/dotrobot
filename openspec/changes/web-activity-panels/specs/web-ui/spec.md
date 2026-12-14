# Spec Delta

## ADDED Requirements

### Requirement: Todo view
The Todo view SHALL list manual actions grouped by package, pending ones first, with done, skipped and automatically closed ones in one collapsed section that says how many it holds. Each action SHALL have its own address at `/todo/<id>`, and each action's `requires` badges SHALL be shown.

#### Scenario: Closed actions folded
- **WHEN** the Todo view opens with one done action
- **THEN** the done action is hidden in a collapsed "1 done, skipped or closed automatically" section, and opening that section shows it

### Requirement: Todo actions
The selected action SHALL offer: mark done, with an optional note (`dots todo done <id> [--note <text>]`); skip (`dots todo skip <id>`); reopen a closed action (`dots todo reopen <id>`); and run the self-checks (`dots todo check`). After an action is marked done or skipped, the selection SHALL move to the next open action, or to the one before it when it was the last. After a reopen, the selection SHALL stay on it.

#### Scenario: Done then reopen
- **WHEN** the user marks a pending action done and then reopens it from the closed section
- **THEN** `dots todo done <id>` runs and the next open action is selected; then `dots todo reopen <id>` runs and the reopened action stays selected

### Requirement: Rendered markdown is sanitized
Todo markdown SHALL be rendered as formatted text with raw HTML, scripts, event handlers, `javascript:` and other non-http(s) links, iframes, forms and remote images removed. Links SHALL open in a new tab without access to the page.

#### Scenario: Hostile todo from a followed source
- **WHEN** a todo's markdown contains `<img src=x onerror=alert(1)>` and `[x](javascript:alert(1))`
- **THEN** the rendered todo contains neither the handler nor the `javascript:` link, and no script runs

#### Scenario: Ordinary markdown
- **WHEN** a todo has headings, lists, code blocks and an https link
- **THEN** they are rendered, and the link opens in a new tab

### Requirement: Files view
The Files view SHALL list managed files, those that need attention first, each with its state and mode. A file's details SHALL show the owning package, linked to its page, and the difference between the file on disk and what dots would write.

#### Scenario: Modified file first
- **WHEN** `~/.claude/settings.json` is `modified`
- **THEN** it is listed in the first section, and its details show the difference

### Requirement: Files actions
A file's details SHALL offer: adopt the file's current content (`dots adopt <path>`); put dots' version back (`dots apply <pkg> --files-only --yes`); and edit the source through the edit entry point. Adopt and put back SHALL ask for confirmation first, showing the difference they will apply, with "no" as the default.

#### Scenario: Adopt after confirmation
- **WHEN** the user chooses Adopt on a modified file and confirms
- **THEN** `dots adopt <path>` runs and the page shows its command line and headline

#### Scenario: Cancelled adopt
- **WHEN** the user chooses Adopt and leaves the confirmation at its default
- **THEN** nothing runs

### Requirement: History view
The History view SHALL list runs from `dots log`, newest first, each with its time, command, number of changes and number of failures. A run's page at `/history/<run>` SHALL list each change of the run, failed steps first.

#### Scenario: Run with failures
- **WHEN** a run had 5 changes and 2 failures
- **THEN** its row shows both counts, and its page lists the 2 failed steps first

### Requirement: Undo a run
A run's page SHALL offer "Undo this run", which runs `dots restore <run>` only after a confirmation that names the run and how many changes it undoes, with "no" as the default.

#### Scenario: Confirmed undo
- **WHEN** the user chooses "Undo this run" and confirms
- **THEN** `dots restore <run>` runs and the History view refreshes with the restore as the newest run

### Requirement: Overrides view
The Overrides view SHALL list overrides with their scope (repo or machine), their address, and whether they are stale or redundant, with the lint message as the reason. An override's details SHALL show the value before and after the override, and the file and line that set it.

#### Scenario: Stale override
- **WHEN** an override's target no longer exists
- **THEN** it is marked stale, with the lint message as its reason

### Requirement: Overrides actions
An override's details SHALL offer Diff (`dots override diff <address>`), shown as a diff in the page, and Edit through the edit entry point.

#### Scenario: Diff an override
- **WHEN** the user chooses Diff on an override
- **THEN** the page shows the output of `dots override diff <address>` as a diff
