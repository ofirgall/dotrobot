## ADDED Requirements

### Requirement: Git clone destination
`[providers.git]` SHALL accept `dst`, the directory of the clone. `~` SHALL expand to the home directory, and `dst` SHALL be inside the home directory. Without `dst`, the clone SHALL be `<data>/git/<name>` as before. When `dst` exists and is not a git clone of the declared `url`, the install SHALL fail without changing it, and the error SHALL name the directory and the remote it found.

#### Scenario: Clone in a workspace folder
- **WHEN** a package declares `[providers.git] url = "git@github.com:me/app.git"` and `dst = "~/workspace/app"`, and the folder does not exist
- **THEN** `plan` shows `git clone git@github.com:me/app.git <home>/workspace/app`

#### Scenario: Folder holds something else
- **WHEN** `dst` exists and is a clone whose `origin` is a different repository
- **THEN** the install fails naming `dst` and the `origin` it found, and nothing in the folder changes

#### Scenario: Destination outside home
- **WHEN** a package declares `dst = "/opt/app"`
- **THEN** loading the package fails with a schema error naming the key

### Requirement: Git working copies
`[providers.git]` SHALL accept `branch`. A clone with a `branch` SHALL be a working copy that the user may edit. dots SHALL clone it at that branch when it is missing. On an upgrade, dots SHALL fetch and fast-forward the branch only when the clone has no uncommitted changes and that branch is checked out. Otherwise it SHALL leave the clone as it is and the plan SHALL say why (`local changes`, `on branch <other>`). dots SHALL never reset, stash, rebase, switch branches in, or delete a working copy. A fast-forward that is not possible (the branch diverged) SHALL fail the action and leave the clone unchanged. `branch` and `rev` SHALL be mutually exclusive.

#### Scenario: Clean clone follows its branch
- **WHEN** the clone is clean and on `master`, and the remote `master` has new commits
- **THEN** the upgrade runs `git pull --ff-only` in the clone

#### Scenario: Local edits are kept
- **WHEN** the clone has uncommitted changes
- **THEN** the plan shows the package with `local changes, not pulled`, and nothing in the clone changes

#### Scenario: Diverged branch
- **WHEN** the clone is clean on `master` but has local commits that the remote `master` does not have, and the remote has moved too
- **THEN** the action fails with the `git pull --ff-only` error and the clone is unchanged

#### Scenario: Branch and rev together
- **WHEN** a package declares both `branch` and `rev` in `[providers.git]`
- **THEN** loading the package fails with a schema error naming both keys

### Requirement: Git build step
`[providers.git]` SHALL accept `build`, a command that SHALL run in the clone after it is cloned or updated, and on any install or upgrade of the package. `check`, `uninstall`, `shell` and `timeout` SHALL have the meaning they have for the `script` provider, and the build SHALL get the script runtime environment. The plan SHALL show the build command. Its output SHALL go to `<state>/logs/<run>/<pkg>.build.log`. When `check` is declared, it SHALL pass after a successful build. Otherwise the action fails with `check-failed-after-install`. A package from a shared source SHALL list its `build` command in the code review, and a source with `scripts = "deny"` SHALL refuse the package.

#### Scenario: App built with make
- **WHEN** a package declares `branch = "master"`, `build = "make install"` and `check = "test -d /Applications/App.app"`, and the clone is missing
- **THEN** `plan` shows the clone followed by `make install` run in `dst`, and after the build `check` must pass

#### Scenario: Build fails
- **WHEN** `build` exits non-zero
- **THEN** the action fails, the error links `<pkg>.build.log`, and the recorded built commit does not change

#### Scenario: Build in the review
- **WHEN** `dots add` follows a package from a source and the package declares `build`
- **THEN** the review lists the `build` command before anything runs

### Requirement: Built commit
For a git package with `build`, the installed version SHALL be the commit of the last successful build, abbreviated to 7 characters, with `-dirty` appended when the clone had uncommitted changes at build time. dots SHALL record it only after the build and `check` succeed. The package SHALL be installed only when the record exists and `check` (when declared) passes. With `branch`, `latest` SHALL be the remote branch tip (`git ls-remote <url> refs/heads/<branch>`). The package SHALL be outdated when the latest commit differs from the built commit and the clone would be pulled, or when the clone's HEAD (or its uncommitted state) differs from what was built. `dots.lock` SHALL record the built commit as the row's `rev`. A branch-following package SHALL NOT be moved back to an older locked `rev`: on a fresh machine it is built from the branch tip and the plan shows the lock row moving.

#### Scenario: Remote moved
- **WHEN** dopamine was built from `4f67db6`, the clone is clean on `master`, and the remote `master` is at `7b6249b`
- **THEN** `dots outdated` lists dopamine `4f67db6 -> 7b6249b`, and `apply` pulls, builds and records `7b6249b`

#### Scenario: Local commit
- **WHEN** the user commits in the clone, so HEAD differs from the built commit
- **THEN** the plan rebuilds the package without pulling, and records the new HEAD

#### Scenario: Built with uncommitted changes
- **WHEN** the clone has uncommitted changes and the package is upgraded
- **THEN** the build runs on the clone as it is and the recorded version is `<sha>-dirty`

#### Scenario: Fresh machine with an older lock
- **WHEN** `dots.lock` has `rev = "4f67db6"` for a branch-following package and the branch tip is `7b6249b`
- **THEN** the clone is made at the branch tip, built, and the plan shows the lock row moving to `7b6249b`

## MODIFIED Requirements

### Requirement: Cargo and uv path and git sources
`[providers.cargo]` SHALL accept `path` (relative to the package dir, run as `cargo install --path`) and `git` with an optional `rev` or `branch`. `branch` SHALL run `cargo install --git <url> --branch <branch>`, and `branch` and `rev` SHALL be mutually exclusive. A `branch` package's latest version SHALL be the remote branch tip (`git ls-remote <url> refs/heads/<branch>`), and the package SHALL be outdated when that commit differs from the commit cargo recorded for the install. `git_fetch_with_cli = true` SHALL set `CARGO_NET_GIT_FETCH_WITH_CLI` for the install. `[providers.uv]` SHALL accept the same `path` and `git` keys (`uv tool install <path>`, `git+ssh://...`). A `path` source's version SHALL be the crate version plus the repo rev, so a change in the repo makes the package outdated.

#### Scenario: Local crate goes outdated
- **WHEN** a cargo package has `path = "herdr-last-tab"` and a commit changes that directory
- **THEN** status shows the package as `outdated`

#### Scenario: Private git crate
- **WHEN** a cargo package sets `git = "ssh://git@github.com/x/y"` and `git_fetch_with_cli = true`
- **THEN** `plan` shows `cargo install --git ...` with `CARGO_NET_GIT_FETCH_WITH_CLI` set

#### Scenario: Fork branch moves
- **WHEN** a cargo package sets `git = "https://github.com/me/herdr"` and `branch = "fork-v0.9.x"`, it was installed from commit `48f9225`, and the remote branch is now at `a1b2c3d`
- **THEN** `dots outdated` lists the package, and the upgrade runs `cargo install --locked --force --git https://github.com/me/herdr --branch fork-v0.9.x herdr`

#### Scenario: Branch and rev together
- **WHEN** a cargo package sets both `branch` and `rev`
- **THEN** loading the package fails with a schema error naming both keys

#### Scenario: uv from git
- **WHEN** a uv package sets `git = "git+ssh://git@github.com/x/y"`
- **THEN** `plan` shows `uv tool install git+ssh://git@github.com/x/y`
