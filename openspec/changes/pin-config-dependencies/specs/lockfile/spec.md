## MODIFIED Requirements

### Requirement: Pin and unpin
`dots pin <pkg> [<version>]` SHALL:
- set `version` in the package file, preserving its formatting;
- apply the provider's native pin where the provider supports one.

For a package whose provider declares `min_rev` (a git working copy, a cargo crate from a git branch, or a script with `repo`), `dots pin <pkg> <commit>` SHALL set `min_rev` instead of `version`, and SHALL refuse a commit that `min_rev` contains (a lower minimum) unless `--allow-downgrade` is passed. Without `<commit>`, it SHALL set `min_rev` to the installed commit, with the rules of `--from-build`. `--from-build [<pkg>...]` and `--staged` SHALL behave as the `config-dependency-pins` capability states.

`dots unpin <pkg>` SHALL reverse both. For a `min_rev` package it SHALL remove `min_rev`.

#### Scenario: Native pin
- **WHEN** `dots pin bottom 0.10.2` runs and bottom is installed through brew
- **THEN** `package.toml` has `version = "0.10.2"` and `brew pin bottom` was executed

#### Scenario: Lowering a minimum needs the flag
- **WHEN** `herdr-app` has `min_rev = "4b58117"` and `dots pin herdr-app 2bffc21` runs, where `2bffc21` is an ancestor of `4b58117`
- **THEN** the command exits 1, says `min_rev` would go down, and names `--allow-downgrade`; with `--allow-downgrade` it writes `min_rev = "2bffc21"`

#### Scenario: Raising a minimum by hand
- **WHEN** `dots pin herdr-app 9c1d2e3` runs and `9c1d2e3` is a descendant of the current `min_rev`
- **THEN** `package.toml` has `min_rev = "9c1d2e3"` and no flag was needed
