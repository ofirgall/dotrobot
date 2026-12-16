# Spec Delta

## ADDED Requirements

### Requirement: Skill acceptances in the lock
`dots.lock` SHALL hold one `[[skill]]` entry per accepted followed skill, with `item` (`<alias>:<package>/<skill>`), `sha256` of the accepted content, and the source `rev` it was accepted at. Entries SHALL be sorted and written like the others. Removing an item or its source SHALL remove its entries.

#### Scenario: Accepting writes one entry
- **WHEN** the user accepts skill `fork-msg` of `friend`'s package `app`
- **THEN** the lock gains one `[[skill]]` entry `friend:app/fork-msg`, and no other entry changes

#### Scenario: Lock operations keep acceptances
- **WHEN** `dots upgrade --all` or `dots lock` rewrites the lock
- **THEN** every `[[skill]]` entry is unchanged

#### Scenario: Conflicting acceptances
- **WHEN** `lock --fix` finds two hashes for the same skill in a merge conflict
- **THEN** it keeps neither, reports it, and the skill is held until accepted
