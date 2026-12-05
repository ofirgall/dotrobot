## 1. Model and validation

- [x] 1.1 Add `dst`, `branch`, `build`, `check`, `uninstall`, `shell`, `timeout` to `GitProvider`, and `branch` to `Cargo`, in `crates/dots-model/src/types.rs`. Verify with a model test that loads a package with all keys.
- [x] 1.2 Reject `branch` together with `rev` (git and cargo), a `dst` outside home, and `check`/`uninstall`/`shell` on git without `build`, with schema errors naming the keys. Verify with tests for the "Branch and rev together" (both providers) and "Destination outside home" scenarios.
- [x] 1.3 Add the new keys to the package JSON schema in `schemas/`, and verify `dots lint` accepts the example from design.md and rejects `branch` + `rev`.

## 2. Git clone destination and working copies

- [x] 2.1 Register git packages with `dst` (with `~` expanded) instead of the fixed `<data>/git/<name>` in `crates/dots-cli/src/providers.rs`, and pass `branch` and the build keys through `Spec::opts`. Verify with a provider registration test and the "Clone in a workspace folder" plan scenario.
- [x] 2.2 Install into an existing `dst`: adopt it when its `origin` matches `url`, fail naming `dst` and the found `origin` otherwise, and never change the folder on failure. Verify with the "Folder holds something else" scenario test.
- [x] 2.3 Working-copy upgrade action (unix `/bin/sh -c` and the Windows PowerShell variant): fast-forward only when the clone is clean and on `branch`, otherwise print the reason and skip the pull. Verify with tests against a real temp repo for "Clean clone follows its branch", "Local edits are kept" and "Diverged branch".
- [x] 2.4 A plan-time label from a read of the clone (`local changes, not pulled`, `on branch <other>`). Verify with a plan snapshot test.

## 3. Build step

- [x] 3.1 Factor the script execution path (shell, environment, timeout, log file, then `check`) out of `script.rs` into a helper that both `script` and `git` call. Verify that the existing script provider tests and the conformance suite still pass unchanged.
- [x] 3.2 Run `build` in `dst` after install and upgrade, logging to `<pkg>.build.log`, then run `check`. Verify with tests for "App built with make" and "Build fails" (the log is linked and the receipt is unchanged).
- [x] 3.3 `uninstall` for git packages with `build`: run the declared command and keep the clone, or keep today's "cannot uninstall" error when it is not declared. Verify with a provider test.

## 4. Built commit and outdated detection

- [x] 4.1 A receipt at `<state>/git-builds.json`, written only after the build and `check` succeed, and an `installed()` version of `<sha7>` or `<sha7>-dirty`. Verify with tests for "Built with uncommitted changes" and a failed `check` that leaves no receipt.
- [x] 4.2 `latest()` from `ls-remote <url> refs/heads/<branch>` when `branch` is set (and offline returns nothing). Verify with a fake-runner test.
- [x] 4.3 `stale_reason()` for HEAD differing from the built commit and for new uncommitted changes, and outdated against the remote only when the clone would be pulled. Verify with tests for "Remote moved" and "Local commit".
- [x] 4.4 Lock: the built commit is the row's `rev`, and a branch package on a fresh machine is built from the tip with the row moving forward. Verify with the "Fresh machine with an older lock" scenario as an end-to-end CLI test.

## 5. cargo `branch`

- [x] 5.1 `--branch <b>` in the install and upgrade argv. Verify with a plan test for the "Fork branch moves" argv.
- [x] 5.2 `latest()` via `ls-remote` for `git` + `branch`, and `stale_reason` comparing the `.crates2.json` `#<sha>` with the tip. Verify with tests where the remote moved (outdated) and where it did not (ok).

## 6. Review and policy

- [x] 6.1 Walk `providers.git.{build,check,uninstall}` in `crates/dots-review/src/items.rs`, so they are review items and `scripts = "deny"` refuses them. Verify with tests for "Build in the review" and a denied source.

## 7. Docs and acceptance

- [x] 7.1 Document the new keys and the working-copy rules in `docs/providers.md` and `ARCHITECTURE.md` (the git provider table and §5.2), add a changelog entry, and verify `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings` pass.
- [ ] 7.2 Acceptance on the author's Mac: move `dopamine` (deleting its `install.sh`), `herdr-app` and `herdr` in the dotfiles to the new keys. Then check that `dots apply` builds herdr-app from the existing clone, that `dots outdated` lists dopamine after a push to its fork, and that an edited dopamine clone is built as is and not pulled.
