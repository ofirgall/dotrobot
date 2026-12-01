# Spec Delta

## ADDED Requirements

### Requirement: Reopen a manual action
`dots todo reopen <id>` SHALL set a done, skipped or automatically closed action back to pending on this machine, recording the time. Reopening an action that is already pending SHALL succeed and change nothing. An unknown id SHALL fail like the other `todo` subcommands.

#### Scenario: Undo a tick
- **WHEN** `karabiner/permissions` is done and `dots todo reopen karabiner/permissions` runs
- **THEN** `dots todo` lists it as pending again

#### Scenario: Already pending
- **WHEN** `dots todo reopen` runs on a pending action
- **THEN** it exits 0 and the state file is unchanged

### Requirement: Action bodies in the list JSON
`dots todo --json` SHALL include each action's markdown body (without frontmatter) in a `body` field, so the whole list can be read in one call.

#### Scenario: Body in the list
- **WHEN** `dots todo --json` runs
- **THEN** every action object has a `body` string equal to the one `dots todo show <id> --json` returns
