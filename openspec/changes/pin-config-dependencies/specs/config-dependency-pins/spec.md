## Purpose

Lets a repo state the oldest build of a package its config works with, for packages built from a git branch, so that `dots apply` on any machine moves an older build forward while the machine you develop on can stay ahead, and lets the commit that needs a newer build raise that minimum by itself.

## ADDED Requirements

### Requirement: Minimum commit
`[providers.git]` with `branch`, `[providers.cargo]` with `git` and `branch`, and `[providers.script]` with `repo` SHALL accept `min_rev`, a commit id of 7 to 40 hex characters. An install SHALL satisfy the package's spec when its commit contains `min_rev` (`min_rev` is the commit or one of its ancestors). The installed commit SHALL be the built commit for `git`, the commit cargo recorded for `cargo`, and the output of `version` for `script`; ancestry SHALL be read from the clone for `git`, from `repo` for `script`, and from a repository dots fetches the crate's `git` url into for `cargo`. When `min_rev` is not known locally, dots SHALL fetch before deciding; a fetch that fails SHALL make the state unknown, reported as a warning, and SHALL NOT count as satisfied.

#### Scenario: Build is behind
- **WHEN** `herdr-app` declares `branch = "master"` and `min_rev = "4b58117"`, and the built commit is `2bffc21`, an ancestor of `4b58117`
- **THEN** `dots plan` shows `herdr-app` as an upgrade with the reason `built 2bffc21 is older than min_rev 4b58117`

#### Scenario: Build is ahead
- **WHEN** the built commit is a descendant of `min_rev`
- **THEN** the package is satisfied and `dots plan` shows nothing for it

#### Scenario: Unknown commit
- **WHEN** `min_rev` is not in the local clone and the fetch fails
- **THEN** the plan warns that `min_rev` could not be checked, names the package, and does not change it

### Requirement: Apply moves a build to its minimum
When an installed package does not satisfy `min_rev`, `dots apply` SHALL upgrade it like `dots upgrade` would: a working copy is fast-forwarded on its `branch` and built, a cargo crate is reinstalled from its `branch`, a script runs `upgrade`. The working copy rules SHALL hold unchanged: dots SHALL NOT reset, stash, switch branches in or rebase the clone. After the upgrade the installed commit SHALL contain `min_rev`; otherwise the action SHALL fail with `min-rev-not-reached`, naming the commit it reached. A clone that cannot be pulled (local changes, another branch, diverged) and does not contain `min_rev` SHALL fail with `min-rev-not-reached` and the reason, and SHALL stay unchanged. `min_rev` SHALL NOT move an install that already contains it, in either direction.

#### Scenario: Behind and clean
- **WHEN** the clone is clean on `master`, its build is behind `min_rev`, and `origin/master` contains `min_rev`
- **THEN** `dots apply` fast-forwards the clone, runs `build`, and records the new built commit

#### Scenario: Behind with local changes
- **WHEN** the build is behind `min_rev` and the clone has uncommitted changes
- **THEN** `dots apply` fails the package with `min-rev-not-reached` and `local changes, not pulled`, and the clone is unchanged

#### Scenario: Branch tip does not contain the minimum
- **WHEN** the clone fast-forwards to `origin/master` and that commit still does not contain `min_rev`
- **THEN** the action fails with `min-rev-not-reached`, naming the reached commit and `min_rev`

### Requirement: Raise the minimum on commit
`pin_on_commit = true` SHALL be valid only next to `min_rev`. `dots pin --from-build [<pkg>...]` SHALL, for each named package (all `pin_on_commit` packages when none is named), set `min_rev` to the installed commit when that commit is a descendant of `min_rev`. It SHALL leave `min_rev` unchanged and print one line naming the reason when the install is not a clean build of a commit (`-dirty`), the commit is not contained in the remote's `branch`, the commit is `min_rev` or an ancestor of it, or the two have diverged. None of these SHALL be an error: the exit code SHALL be 0. When `DOTS_NO_PIN=1` is set, `--from-build` SHALL change nothing and say so.

#### Scenario: Newer pushed build
- **WHEN** `herdr-app` has `min_rev = "2bffc21"`, `pin_on_commit = true`, and this machine built `4b58117`, which `origin/master` contains
- **THEN** `dots pin --from-build` writes `min_rev = "4b58117"` into `packages/herdr-app/package.toml`

#### Scenario: Older build
- **WHEN** this machine built `2bffc21` and `min_rev` is `4b58117`
- **THEN** `min_rev` is unchanged, the output says `herdr-app: built 2bffc21 is older than min_rev 4b58117, kept`, and the exit code is 0

#### Scenario: Not pushed
- **WHEN** this machine built a commit that `origin/master` does not contain
- **THEN** `min_rev` is unchanged and the output says the commit is not on `origin/master`

#### Scenario: Opt out
- **WHEN** `DOTS_NO_PIN=1 dots pin --from-build` runs
- **THEN** no file changes and the output says pinning was skipped by `DOTS_NO_PIN`

### Requirement: Pinning from a pre-commit hook
`dots pin --from-build --staged` SHALL write each change both to the working tree and to the git index of the repo, changing only the `min_rev` line, so a commit that stages part of `package.toml`, or none of it, gets the new `min_rev` and nothing else. When the staged `package.toml` already changes `min_rev` compared with `HEAD`, that package SHALL be left alone (a hand edit wins). It SHALL NOT run when the repo is in the middle of a merge, rebase or cherry-pick.

#### Scenario: Unrelated unstaged edits
- **WHEN** `packages/herdr-app/package.toml` has an unstaged edit to `description` and the hook raises `min_rev`
- **THEN** the commit contains the new `min_rev` and the old `description`, and the working tree keeps the new `description`

#### Scenario: Hand edit wins
- **WHEN** the staged `package.toml` sets `min_rev = "2bffc21"` where `HEAD` had `4b58117`
- **THEN** `--from-build --staged` leaves that package unchanged

### Requirement: Lint of minimum commits
`dots lint` SHALL reject `min_rev` together with `rev`, `min_rev` on a git or cargo provider without `branch`, `min_rev` on a script provider without `repo`, `pin_on_commit` without `min_rev`, and a `min_rev` that is not 7 to 40 hex characters, naming the package and the keys.

#### Scenario: Minimum without a branch
- **WHEN** a package declares `[providers.git] url = "…"`, `build = "make"` and `min_rev = "4b58117"` but no `branch`
- **THEN** `dots lint` fails naming the package, `min_rev` and `branch`
