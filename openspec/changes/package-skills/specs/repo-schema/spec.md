# Spec Delta

## ADDED Requirements

### Requirement: Skills policy key on upstreams
An `[[upstream]]` entry SHALL accept `skills = "ask" | "deny"`, with `ask` as the default. Any other value SHALL be an error naming the entry.

#### Scenario: Unknown value
- **WHEN** an upstream has `skills = "allow"`
- **THEN** loading fails and lists `ask` and `deny`

### Requirement: Lint points at the skills section
`dots lint` SHALL warn when a package declares `[providers.agent-skill]` next to another provider, and suggest `[[skills]]`.

#### Scenario: Mixed package
- **WHEN** a package has `[providers.git]` and `[providers.agent-skill]`
- **THEN** lint warns and names `[[skills]]`

## MODIFIED Requirements

### Requirement: Package schema
A package file SHALL accept these keys:
- `schema`, `name`, `description`, `when`
- `bin`/`bins`, `version`, `requires`, `after`, `conflicts`, `replaces`, `prefer`, `providers_only`
- `[providers.<id>]`, `[[files]]`, `[[skills]]`, `[settings.<key>]`, `[env]`, `[hooks]`, `[integrity]`, `integrity`
- `[platform."<key>"]`
- `[origin]` (written by dots only)

A package with no `[providers]` table SHALL be treated as supported by every provider in the priority list, unless `providers_only = true`.

#### Scenario: Minimal package
- **WHEN** `packages/ripgrep/package.toml` contains only `schema`, `name` and `bin = "rg"`
- **THEN** it resolves with the first available provider in the platform priority list

#### Scenario: Hand-written origin
- **WHEN** a user edits `[origin]`
- **THEN** `dots lint` reports `origin-modified`, because `origin` is an identity field
