# Spec Delta

## ADDED Requirements

### Requirement: Skills are never an installer
`agent-skill` SHALL NOT be a candidate when a package declares another provider. A package that declares `[[skills]]` and no provider, `bin` or `bins` SHALL have nothing to install, like a package with only `[[files]]`.

#### Scenario: Skill-only package
- **WHEN** a package holds only `schema`, `name` and a `[[skills]]` entry
- **THEN** no provider is tried, and its skill is placed

#### Scenario: agent-skill next to git
- **WHEN** a package has `[providers.git]` and `[providers.agent-skill]`
- **THEN** git is chosen whatever the priority list says, and the skill is placed as well
