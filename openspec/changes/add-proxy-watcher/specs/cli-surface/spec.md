# Spec Delta

## ADDED Requirements

### Requirement: The watch command
The command tree SHALL also include `watch`, with the signature `dots watch [--list]`. It SHALL appear in `dots --help` among the file commands and in the shell completions. Without `--list` it SHALL run in the foreground until it gets SIGINT or SIGTERM, then exit 0. `--json` SHALL be accepted only with `--list`.

#### Scenario: Help lists watch
- **WHEN** `dots --help` runs
- **THEN** `watch` is listed with a one-line description

#### Scenario: JSON without list
- **WHEN** `dots watch --json` runs
- **THEN** the exit code is 64, and stdout holds one JSON document with a `usage-error`

#### Scenario: Unsupported platform
- **WHEN** `dots watch` runs on Windows
- **THEN** it exits with `not-implemented` and a message saying that the link watcher supports macOS and Linux
