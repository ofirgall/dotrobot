# Spec Delta

## ADDED Requirements

### Requirement: The edit command
The command tree SHALL also include `edit`, with the signature `dots edit <target> [--kind <kind>] [--machine] [--write --expect <sha|none>]`. It SHALL appear in `dots --help` among the repo-editing commands next to `override`, and in the shell completions, which SHALL complete package, bundle and todo names, `machine`, and override addresses.

#### Scenario: Help lists edit
- **WHEN** `dots --help` runs
- **THEN** `edit` is listed with a one-line description

#### Scenario: Unknown kind
- **WHEN** `dots edit ghostty --kind thing` runs
- **THEN** the exit code is 64
