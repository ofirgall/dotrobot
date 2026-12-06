# Spec Delta

## ADDED Requirements

### Requirement: Built-in services
Besides the services that packages declare, dots SHALL be able to manage services of its own, enabled from desired state rather than from a `[service]` table. A built-in service SHALL use a unit that dots generates. Its unit SHALL be an owned file. It SHALL follow the same order, comparison, ledger and teardown rules as package services, under the owner name `@dots`, which no package can have.

#### Scenario: Teardown like a package service
- **WHEN** a built-in service that dots enabled is no longer desired
- **THEN** apply stops and disables it and removes its unit, as for a package whose `[service]` was removed

#### Scenario: Generated unit points at the running dots
- **WHEN** the watcher unit is written
- **THEN** it runs the absolute path of the dots binary that applied it, with `watch`, and the unit is rewritten (and the service restarted) when that path changes

#### Scenario: A package named dots
- **WHEN** a repo has a package named `dots` that declares its own `[service]`
- **THEN** its service and the built-in watcher are separate, and neither replaces or tears down the other
