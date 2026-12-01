# Tasks

## 1. Plan

- [x] 1.1 `Plan::replaced`: removal (or kept copy with the reason) for each package a selected package replaces, from the ledger
- [x] 1.2 Plan text, plan JSON (`replaced`) and CLI plan view show the removal with the reason
- [x] 1.3 Confirmation, `is_empty`, root detection and `--sudo-only` scope account for it

## 2. Apply

- [x] 2.1 Remove after the replacement succeeded or when it is already installed; never when it failed or was skipped
- [x] 2.2 Update `state.json`, drop lock rows, refresh the installed cache
- [x] 2.3 Journal `remove` with the `reason`; apply JSON removals carry it

## 3. Tests

- [x] 3.1 Un-ignore `a_replaced_package_dots_installed_is_uninstalled`
- [x] 3.2 Engine tests: already installed replacement, failed replacement, other recorded provider, not owned, dry run
- [x] 3.3 CLI test with script providers in a `--home` sandbox
- [x] 3.4 Regenerate the schemas and the compatibility snapshot

## 4. Release

- [x] 4.1 `CHANGELOG.md` v1.0.1 and workspace version 1.0.1
