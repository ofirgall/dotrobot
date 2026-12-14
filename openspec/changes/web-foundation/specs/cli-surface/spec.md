# Spec Delta

## ADDED Requirements

### Requirement: The web command
The command tree SHALL also include `web`, with the signature `dots web [--port <n>] [--no-open]`. It appears in `dots --help` among the inspection commands, next to `ui`, and in the shell completions. It accepts the global flags; `--json` is a usage error for it.

#### Scenario: Help lists web
- **WHEN** `dots --help` runs
- **THEN** `web` is listed with a one-line description

#### Scenario: JSON is refused
- **WHEN** `dots web --json` runs
- **THEN** the exit code is 64, and stdout holds one JSON document with a `usage-error`

#### Scenario: Bad port
- **WHEN** `dots web --port 70000` runs
- **THEN** the exit code is 64
