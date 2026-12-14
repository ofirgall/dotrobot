# Spec Delta

## ADDED Requirements

### Requirement: The events flag
`apply`, `upgrade`, `restore` and `todo check` SHALL accept `--events`, which writes the run as a stream of JSON events (see `run-events`). `--events` together with `--json` SHALL be a usage error (exit 64). Any other command given `--events` SHALL fail with exit 64. These flags extend the `apply`, `upgrade`, `restore` and `todo` rows of the signature table, and the shell completions offer `--events` for those commands.

#### Scenario: Events with JSON
- **WHEN** `dots apply --events --json` runs
- **THEN** the exit code is 64 and the error names both flags

#### Scenario: Unsupported command
- **WHEN** `dots status --events` runs
- **THEN** the exit code is 64
