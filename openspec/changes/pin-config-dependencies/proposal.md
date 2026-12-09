## Why

Some packages are not tools you upgrade when you feel like it: they are what the repo's config was written against. The herdr-app mods in a dotfiles commit call APIs of a herdr-app build, and the `kv-env` package runs `kv check`, which only a recent kv has. Today nothing in the repo says which build the config needs. A machine that pulls the dotfiles gets the new config with `dots apply` and keeps the old build, because a package that follows a `branch` (or a cargo crate from git without `rev`) is satisfied by any commit, and moving it is `dots upgrade`'s job. The lock does not help: it records what this machine built, and a followed branch never checks out a locked commit. An exact `rev` pin would move other machines, but it fights the machine you develop on (its clone is ahead of the pin between commits) and has to be bumped by hand.

## What Changes

- New key `min_rev` on `[providers.git]` working copies (with `branch`), on `[providers.cargo]` git crates (with `branch`), and on `[providers.script]` packages whose version is a commit of a declared `repo`. It is a **minimum**: an install whose commit contains `min_rev` satisfies the spec, one that does not is wrong and `dots apply` moves it forward, with the working copy's existing rules (fast-forward only, never reset, local changes are not pulled). A clone ahead of `min_rev` is left alone.
- New key `pin_on_commit = true` next to `min_rev`: the repo's pre-commit hook raises `min_rev` to the commit this machine built, in the same commit as the config change.
- `dots pin` learns `--from-build [<pkg>...]` (raise `min_rev` of `pin_on_commit` packages to the built commit), `--staged` (write the change into the git index too, for the hook) and `--allow-downgrade` (lower `min_rev` by hand). Raising never needs a flag; lowering always does. A build that is dirty, not on the remote, older than or diverged from `min_rev` leaves `min_rev` unchanged and prints one line; the commit goes through.
- `DOTS_NO_PIN=1` skips `--from-build` for one commit.
- Not breaking: packages without `min_rev` behave as today; `branch` with `rev` stays an error.

## Capabilities

### New Capabilities

- `config-dependency-pins`: minimum commits for packages built from git (`min_rev`), how `apply` satisfies them, and raising them from the built commit on commit (`pin_on_commit`, `dots pin --from-build`).

### Modified Capabilities

- `lockfile`: `Pin and unpin` covers git-built packages (`min_rev` instead of `version`), `--from-build`, `--staged` and `--allow-downgrade`.
- `cli-surface`: the `pin` signature gains `--from-build`, `--staged` and `--allow-downgrade`.

## Impact

- `crates/dots-model`: `min_rev` and `pin_on_commit` on `GitProvider`, `Cargo` and `Script` (plus `repo` on `Script`), and lint rules (`min_rev` with `rev`, `min_rev` without `branch`, `pin_on_commit` without `min_rev`, script `min_rev` without `repo`).
- `crates/dots-providers`: `git.rs`, `cargo.rs` and `script.rs` answer "does the installed commit contain `min_rev`" (an ancestry check, fetching the commit when it is unknown locally) and feed `stale_reason`, so the plan upgrades an install that is behind.
- `crates/dots-cli/src/pin.rs`: `--from-build`, `--staged`, `--allow-downgrade`; editing `package.toml` through `toml_edit` and, with `--staged`, the index copy too.
- Docs: `docs/providers.md` (git and cargo working copies), `docs/commands.md` (`dots pin`, the pre-commit line), `docs/errors.md` (new codes).
- Depends on `build-from-source-forks` (working copies, built-commit receipts, cargo `branch`), which is implemented and waiting for its acceptance task.
- Dotfiles: `herdr-app`, `kv` and `kv-env` move to `min_rev` + `pin_on_commit`; the repo's pre-commit hook calls `dots pin --from-build --staged`.
