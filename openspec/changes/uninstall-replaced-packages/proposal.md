# Proposal

## Why

A package that declares `replaces = ["vim"]` drops `vim` from the resolved set, but the plan never removes a `vim` that dots installed earlier. The old copy stays on the machine and keeps competing on `PATH`. v1.0.0 narrowed the spec to match ("a `vim` already on the machine stays installed") and listed the gap under Known issues (scenario audit, G1). The target test `a_replaced_package_dots_installed_is_uninstalled` exists but is ignored.

## What Changes

- A package dropped by `replaces` that dots installed (it owns it in `state.json`, with the provider dots recorded) is uninstalled by the plan, after the replacement is in place. The plan shows a removal line with the reason (`replaced by neovim`), `--dry-run` shows it, apply confirms it like any other removal, and the journal records a `remove` with that reason.
- A replaced package that dots did not install is left alone and reported in the plan and in `plan --json`.
- The ledger (`state.json`), the lock rows and the installed cache follow the removal.
- Plan JSON gains an optional `replaced` array; `apply --json` removals gain an optional `reason`. Both are additive.
- v1.0.1 release: `CHANGELOG.md` and the workspace version.

## Capabilities

### Modified Capabilities
- `package-resolution`: the "Binary collisions" requirement. `replaces` now also uninstalls what dots installed.

## Impact

- `dots-engine`: plan (`Plan::replaced`), apply, plan rendering, journal `reason`.
- `dots-cli`: plan view, the installed-cache refresh after a removal.
- `dots-core`: plan and apply JSON schemas (additive fields).
