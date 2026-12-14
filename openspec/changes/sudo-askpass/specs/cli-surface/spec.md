# Spec Delta

## ADDED Requirements

### Requirement: Hidden askpass helper
The `dots` binary SHALL act as sudo's askpass helper when dots itself starts it for that purpose. In that mode it SHALL show a password dialog, write only the entered secret to stdout for sudo, and exit non-zero when the dialog is cancelled or no dialog program is available. This mode SHALL NOT be a command in the command tree, and SHALL NOT appear in `dots --help` or the shell completions.

#### Scenario: Not listed
- **WHEN** `dots --help` runs or completions are generated
- **THEN** the askpass helper mode is not mentioned

#### Scenario: Dialog cancelled
- **WHEN** the helper's dialog is cancelled
- **THEN** it writes nothing to stdout and exits non-zero
