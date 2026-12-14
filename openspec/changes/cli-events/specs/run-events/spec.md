# Spec Delta

## Purpose

Defines the `--events` stream: newline-delimited JSON events that let a program without a terminal follow an `apply`, `upgrade`, `restore` or `todo check` run while it happens, ending with the same report `--json` gives.

## ADDED Requirements

### Requirement: One JSON object per line
With `--events`, stdout SHALL hold only JSON objects, one per line, each with an `event` field (kebab-case) and `t_ms` (milliseconds since the command started). Each line SHALL be written and flushed as soon as its event happens. Nothing else SHALL be written to stdout.

#### Scenario: Parse line by line
- **WHEN** `dots apply --events --yes` runs
- **THEN** every stdout line parses as a JSON object with `event` and `t_ms`

### Requirement: Started first
The first line SHALL be a `started` event with `schema` `"dots/events@1"`, `command`, the run id (`run_id`, null when nothing will be journaled, such as `--dry-run`) and `dots_version`.

#### Scenario: First line
- **WHEN** `dots upgrade --all --events --yes` runs
- **THEN** the first line has `event` `started`, `schema` `dots/events@1` and `command` `upgrade`

### Requirement: Result last
The last line SHALL be a `result` event with `report` (exactly the document `--json` would print for the same run) and `exit` (the process exit code). It SHALL be written for every invocation with `--events`, including usage errors, lock contention and failed plans.

#### Scenario: Same report as --json
- **WHEN** the same run is done once with `--json` and once with `--events`
- **THEN** the `report` of the last event equals the `--json` document, apart from run id and timings

#### Scenario: Lock held
- **WHEN** `dots apply --events --yes` starts while another run holds the lock
- **THEN** the stream is `started` then `result` with `exit` 75 and error code `lock-busy`

### Requirement: Event catalog
A run SHALL emit, as each happens: `planned` (counts of batches, files, settings, services, shims, hooks and sudo steps), `batch-started` and `batch-finished` (with per-package results), `phase-started` (phase and step count, for files, settings and services), `file-done`, `setting-done`, `service-done`, `hook-started`, `hook-done`, `shim-done`, and `output`.

#### Scenario: A batch
- **WHEN** a brew batch installs two packages
- **THEN** the stream has `batch-started` with both names, then their `output` lines, then `batch-finished` with each package's state and duration

### Requirement: Step ids
Every event about a step SHALL carry a `step` id that is unique within the run and the same on its start, output and finish events: `batch:<n>` for a batch, `hook:<package>/<event>` for a hook, `file:<package>:<destination>` for a file step.

#### Scenario: Output belongs to its step
- **WHEN** two batches run at the same time
- **THEN** each `output` line carries the `step` of the batch that printed it

### Requirement: Output lines
Each line a step's command prints SHALL be sent as an `output` event with its `step` and `line`, with terminal escape sequences removed and lines longer than 4096 bytes cut, marked with `truncated: true`.

#### Scenario: Colored tool output
- **WHEN** a tool prints a line with color escapes
- **THEN** the `output` event's `line` holds the text without escape sequences

### Requirement: Sudo event
Sudo state SHALL be reported as a `sudo` event with `state` (`prompting`, `authorized`, `denied` or `skipped`), `method` (`cached`, `terminal`, `askpass` or null), and, for `skipped`, `steps` (each with `name`, `what` and `provider`), `reason` and `hint` (the command that runs them, such as `dots apply --sudo-only`). Sudo steps left alone by a run SHALL be reported in a `skipped` event before `result`.

#### Scenario: Plain apply with sudo steps
- **WHEN** `dots apply --events --yes` has two apt steps and is not given `--with-sudo`
- **THEN** before `result` the stream has a `sudo` event with `state` `skipped`, both steps, and `hint` `dots apply --sudo-only`

### Requirement: Todo checks
`dots todo check --events` SHALL emit a `check-done` event for each action with a check, as its check finishes, with `id` and `result` (`closed`, `reopened` or `not-yet`).

#### Scenario: One check passes
- **WHEN** two pending actions have checks and one passes
- **THEN** the stream has two `check-done` events, one `closed` and one `not-yet`, then `result`

### Requirement: Restore
`dots restore <run-id> --events` SHALL emit `started` and `result`, and MAY emit no events in between.

#### Scenario: Restore stream
- **WHEN** `dots restore r-1 --events` runs
- **THEN** stdout has a `started` line and a `result` line whose `report` is the `dots/restore@1` document

### Requirement: Never prompts
`--events` SHALL imply `--no-input`: a run that needs a confirmation and is not given `--yes` SHALL end with a `result` whose report has the `confirmation-required` status and exit 1, without prompting.

#### Scenario: No --yes
- **WHEN** `dots apply --events` has packages to install
- **THEN** nothing is installed and the result's exit is 1 with a hint to pass `--yes`

### Requirement: No human progress on stderr
With `--events`, the human progress lines SHALL NOT be written to stderr. The run log SHALL still be written as without `--events`.

#### Scenario: Quiet stderr
- **WHEN** `dots apply --events --yes` installs a package
- **THEN** stderr has no progress lines, and the run's `run.log` has the same lines as a normal run

### Requirement: Interrupt
On the first SIGINT, a run with `--events` SHALL stop after the current action and end with `result` with exit 130. On a second SIGINT it SHALL write a final `result` line with exit 130 and an `interrupted` error, then exit 130 at once. When the consumer has stopped reading (a write is blocked on a full pipe), the process SHALL still exit 130 promptly, and MAY end without that line.

#### Scenario: Stop button
- **WHEN** a consumer sends SIGINT once during a batch
- **THEN** the batch finishes, no further batch starts, and the last line is `result` with exit 130

#### Scenario: Second interrupt
- **WHEN** a consumer sends SIGINT twice during a batch and keeps reading
- **THEN** the process exits 130 at once and the last line is `result` with exit 130

### Requirement: Consumer goes away
When writing to stdout fails (the consumer closed the pipe), the run SHALL continue to the end without events, as if `--quiet`, and keep its journal and run log.

#### Scenario: Pipe closed
- **WHEN** the reading process exits in the middle of an apply
- **THEN** the apply completes and its journal entries are written

### Requirement: Compatible evolution
Within `dots/events@1`, new event types and new fields MAY be added. Consumers SHALL ignore events and fields they do not know. Removing or renaming an event or field SHALL change the schema to `@2`. Every event line SHALL be described by `schemas/dots-events.schema.json`.

#### Scenario: Schema covers the stream
- **WHEN** any `--events` run's lines are validated against `schemas/dots-events.schema.json`
- **THEN** every line is valid
