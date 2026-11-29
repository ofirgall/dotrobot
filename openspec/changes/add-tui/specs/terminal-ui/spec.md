# Spec Delta

## ADDED Requirements

### Requirement: TUI preferences
`ui.toml` SHALL accept these keys for `dots ui`:
- `mouse` (boolean, default true);
- `home` (`dashboard` or `ui`, default `dashboard`);
- `[previewer]` with `markdown`, `text` and `diff` commands;
- `[keys]`, which maps action names to keys;
- `[cache]` with `installed` and `latest` durations.

Unknown keys and invalid values SHALL be reported with the file and line, and the defaults used.

#### Scenario: Invalid duration
- **WHEN** `[cache] latest = "soon"`
- **THEN** the error names `ui.toml` and the line, and the 6h default is used

### Requirement: Opening the TUI from bare dots
When `home = "ui"` and stdin and stdout are TTYs, bare `dots` SHALL open the TUI. Otherwise bare `dots` SHALL print the dashboard as before. Any argument, `--json` or a non-TTY SHALL always keep the text behavior.

#### Scenario: Agent runs bare dots
- **WHEN** `home = "ui"` and `dots` runs with stdout piped
- **THEN** the text dashboard is printed
