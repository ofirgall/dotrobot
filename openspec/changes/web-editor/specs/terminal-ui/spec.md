# Spec Delta

## ADDED Requirements

### Requirement: Web preferences
`ui.toml` SHALL accept a `[web]` table for `dots web` with:
- `edit` (`here` or `external`, default `here`): what the Edit button does;
- `editor` (a command line, no default): the external editor; the file path is added as its last argument.

Unknown keys and invalid values SHALL be reported with the file and line, and the defaults used.

#### Scenario: Invalid edit mode
- **WHEN** `[web] edit = "vim"`
- **THEN** the error names `ui.toml` and the line, and `here` is used

#### Scenario: External by default
- **WHEN** `[web] edit = "external"` and `editor = "zed"`
- **THEN** the Edit button in `dots web` opens the file in `zed`
