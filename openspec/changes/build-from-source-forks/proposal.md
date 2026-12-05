## Why

dots cannot install a personal fork that has to be built: a desktop app or tool kept as a working clone you edit in, on a branch you push to. Today each one is a `script` package that re-implements the same clone, pull-only-when-clean, build and "which commit did I build" logic in its own `install.sh` (dopamine), or it has no provider at all and is never installed on a new machine (herdr-app, built with `make install` from `~/workspace/personal/herdr-app`, branch `master`). Rust forks installed with `[providers.cargo] git` can only be pinned to a `rev`, so following a fork branch means bumping the rev by hand (the `herdr` package says so in a comment).

## What Changes

- `[providers.git]` gains the keys for a fork you build from source:
  - `dst`: where the clone lives, for example `~/workspace/personal/herdr-app`. Today the clone always goes to `<data>/git/<name>`, and the existing spec already names `dst` for plugin directories.
  - `branch`: the branch the clone follows.
  - `build`: a command run in the clone after it is cloned or updated, for example `make install`.
  - `check`, `uninstall`, `shell` and `timeout`, with the same meaning as in the `script` provider.
- A clone with a `branch` is a **working copy**. dots clones it when it is missing, and later only fast-forwards it when the clone is clean and on that branch. It never resets, stashes, switches branches or deletes it. A clone with local changes, or on another branch, is built as it is, and the plan says so.
- With `build`, the package's version is the commit it was built from, with `-dirty` when the clone had uncommitted changes. dots records it after a successful build. The package is outdated when the branch on the remote has moved past that commit, or when the clone's own HEAD differs from it (you committed locally).
- The build runs like a script install: the plan shows the command, the output goes to the run's log folder, `check` must pass afterwards, and a package from a shared source lists the build command in its code review (`scripts = "deny"` refuses it).
- `[providers.cargo]` gains `branch`: `cargo install --git <url> --branch <b>`. The package is outdated when the remote branch tip differs from the commit cargo recorded at install. `branch` and `rev` are mutually exclusive.
- Not breaking: a `[providers.git]` table without the new keys behaves exactly as today.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `provider-contract`: the `git` provider gets working-copy clones (`dst`, `branch`) and a `build` step with a recorded built commit. `[providers.cargo]` accepts `branch`, and its outdated check follows that branch.

## Impact

- `crates/dots-model/src/types.rs`: new keys on `GitProvider` and `Cargo`, plus schema validation (`branch` with `rev`, `build` without a git provider, `dst` outside the home directory).
- `crates/dots-providers/src/git.rs`: working-copy install and update, build step, built-commit receipt, `latest` from `ls-remote` of the branch, `stale_reason`.
- `crates/dots-providers/src/cargo.rs`: `--branch`, `latest` and `stale_reason` for a branch.
- `crates/dots-cli/src/providers.rs`: register `dst` instead of the fixed `<data>/git/<name>` path, and pass the new keys through.
- The code review of shared packages (`add-sharing`) includes the `build` command.
- `schemas/` (the package JSON schema), `docs/providers.md`, `ARCHITECTURE.md` and the changelog.
- In the user's dotfiles, outside this repo: `dopamine` moves from `script` to `git` + `build`, `herdr-app` gets a `git` provider, and `herdr` uses `branch` instead of a hand-bumped `rev`.
