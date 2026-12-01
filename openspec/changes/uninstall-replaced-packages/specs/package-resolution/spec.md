## MODIFIED Requirements

### Requirement: Binary collisions
Two resolved packages claiming the same binary name or shim SHALL be an error (`binary-collision`), unless:
- one declares `conflicts`, which makes selecting both the error; or
- one declares `replaces`, which drops the other from the set. A copy of the replaced package that dots installed (recorded in the ledger) SHALL be uninstalled by the plan, with the provider that installed it, after the replacing package is installed (or already is). The plan SHALL show it as a removal line with the reason (`replaced by neovim`), `--dry-run` SHALL show it, it SHALL be confirmed like any other removal, and the journal SHALL record it as a `remove` with that reason. A copy that dots did not install SHALL be left installed and reported in the plan.

#### Scenario: Replaces
- **WHEN** `neovim` declares `replaces = ["vim"]` and both are selected
- **THEN** `vim` is removed from the set, nothing collides, and the plan installs only `neovim`

#### Scenario: Replaced package that dots installed
- **WHEN** `neovim` declares `replaces = ["vim"]`, both are selected, and dots installed `vim`
- **THEN** the plan installs `neovim`, then removes `vim` and shows `vim` as a removal with the reason `replaced by neovim`
- **AND** after the apply `vim` is uninstalled, it is no longer recorded as installed by dots, and the journal has a `remove` for `vim` with that reason

#### Scenario: Replacement fails
- **WHEN** the install of `neovim` fails or is skipped
- **THEN** `vim` stays installed

#### Scenario: Replaced package that dots did not install
- **WHEN** `neovim` declares `replaces = ["vim"]`, both are selected, and `vim` is on the machine but dots did not install it
- **THEN** `vim` stays installed and the plan reports that it is kept and why
