# Spec Delta

## ADDED Requirements

### Requirement: Poke in the package schema
The `[[files]]` table of a package file, and of an override, SHALL accept a boolean `poke`. A non-boolean value SHALL be `schema-wrong-type`.

#### Scenario: Wrong type
- **WHEN** an entry declares `poke = "yes"`
- **THEN** parsing fails with `schema-wrong-type` at that line

### Requirement: Lint rejects poke outside link
`dots lint` SHALL report `poke = true` on an entry whose effective mode is not `link` as the error `poke-not-link`, naming the package, the `dst`, the mode and the file and line. It SHALL exit 1. `poke = false` on any mode SHALL NOT be reported.

#### Scenario: Poke on a copy
- **WHEN** an entry has `mode = "copy"` and `poke = true`
- **THEN** `dots lint` exits 1 with `poke-not-link`, and its hint says that `poke` applies only to `link` entries

#### Scenario: Poke false on a render
- **WHEN** an entry has `mode = "render"` and `poke = false`
- **THEN** lint reports nothing for it

### Requirement: Package names do not start with @
A package name SHALL NOT start with `@`, because names starting with `@` are reserved for dots' own built-in owners (such as the `@dots` services). A package directory whose name starts with `@` SHALL fail to load with `schema-name-mismatch`. The hint SHALL say that the `@` prefix is reserved.

#### Scenario: Reserved prefix
- **WHEN** a repo has `packages/@dots/package.toml`
- **THEN** loading fails with `schema-name-mismatch` and the hint says that `@` is reserved
