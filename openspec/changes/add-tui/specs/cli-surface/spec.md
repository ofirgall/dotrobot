# Spec Delta

## ADDED Requirements

### Requirement: The ui command
The command tree SHALL also include `ui`, with the signature `dots ui [--no-mouse]`. It appears in `dots --help` among the inspection commands, and in the shell completions. It accepts the global flags; `--json` is a usage error for it.

#### Scenario: Help lists ui
- **WHEN** `dots --help` runs
- **THEN** `ui` is listed with a one-line description

#### Scenario: JSON is refused
- **WHEN** `dots ui --json` runs
- **THEN** the exit code is 64, and stdout holds one JSON document with a `usage-error`

### Requirement: The todo reopen and status refresh signatures
The signature table SHALL also include `dots todo reopen <id>`, `dots status [<pkg>] [--all] [--strict] [--refresh]` and `dots outdated [<pkg>...] [--refresh]`.

#### Scenario: Reopen usage
- **WHEN** `dots todo reopen` runs without an id
- **THEN** the exit code is 64
