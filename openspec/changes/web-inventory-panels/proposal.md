# Proposal

## Why

`web-foundation` ships `dots web` with a shell, Home and placeholders for every other view. In the browser you still can't see which bundles and packages this machine has, why each one is here, or what the machine itself looks like to dots. The TUI answers all of that. This change brings those answers to the web, with things a terminal can't give: an address for every package and bundle, links to follow between them, and wide multi-section detail pages.

## What Changes

- **Packages view** (`/packages`): every package in state sections. A top-level "Needs attention" section covers every folder and shows each package's category. Category folders can be opened (`/packages?folder=desktop/linux`). Packages that no bundle uses on this machine appear dimmed in a "Not used on this machine" section. A filter matches packages and folder names in every folder below the current one.
- **Package page** (`/packages/<name>`): why it is here (inclusion paths), conditions with their verdict on this machine, the provider choice with its candidates, configuration (each setting's value and where it was set), versions, depends on, needed by (packages and bundles separately, each a link), files and todos (links into the Files and Todo views), recent history, the directory in the repo when the package is in a category folder, and **Apply this package**: the plan is shown first, then it runs on confirmation.
- **Bundles view** (`/bundles`, `/bundles/<name>`): every bundle with its description, package count and whether it applies here, plus category folders. A bundle's page shows what includes it, what it includes, and each package it provides, with its state and, when it does not apply here, the plain-language reason. It also has **Apply this bundle**.
- **Machine view** (`/machine`): the machine's name, platform chain, tags, facts with their sources, the bundles active and skipped here, and the packages skipped here, each skipped entry with its reason.
- **Sources view** (`/sources`, `/sources/<name>`): followed upstreams and copies with how far behind each one is. When `dots sources` is not available, it says sharing is not available yet.
- An attention count for each of these views in the navigation, computed from `status --all`.
- New entries in the server's allowlist: `status <pkg>`, `show <pkg> --effective`, `why <pkg>`, `plan <pkg|bundle>`, `config list` as queries, and `apply <pkg|bundle> --yes` as a run.

Not in this change (possible later changes): a command palette, and a dependency graph view.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `web-ui`: adds the Packages, Bundles, Machine and Sources views and the package and bundle pages. `web-ui` is created by `web-foundation`, which must be archived before this change.

## Impact

- `web/app/panels/packages/`, `web/app/panels/bundles/`, `web/app/panels/machine/`, `web/app/panels/sources/`: each replaces its `NotBuiltYet` placeholder and fills in its `attention.ts`, which `web/app/panels/registry.ts` already imports (the registry itself is not edited).
- New `web/app/panels/_inventory/` with helpers used only by these panels: the category folder tree, the filter across folders, and the plan-then-apply dialog.
- `web/server/dots.ts`: allowlist patterns for the commands above.
- Tests in `web/test/panels/` for each panel, using canned reports.
- Depends on `web-foundation` (registry, `query()`, `run()`, shared `app/ui/`). Runs in parallel with `web-activity-panels`, which edits only its own panels' folders and registry entries. If both edit `registry.ts` and `server/dots.ts`, the conflicts are in separate lines and resolve by keeping both.
- No change to the CLI or the JSON reports.
