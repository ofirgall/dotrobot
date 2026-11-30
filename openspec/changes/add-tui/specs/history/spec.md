# Spec Delta

## ADDED Requirements

### Requirement: Runs in the log
Each journal run SHALL record the command line that started it (for example `apply`, `upgrade bottom`, `adopt ~/.zshrc`). `dots log --json` SHALL include `runs`, newest first: each run's id, start time, command (null for runs recorded before this was added), number of changes and number of failures.

#### Scenario: Run summary
- **WHEN** `dots apply` made 5 changes, 2 of which failed
- **THEN** `dots log --json` has a run with command `apply`, `changes: 5` and `failures: 2`

#### Scenario: Old runs
- **WHEN** the journal has runs recorded before commands were recorded
- **THEN** those runs are listed with `command: null`
