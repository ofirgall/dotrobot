## Context

See proposal.md for why this change is needed. The current state that shapes the approach:

- **The `git` provider** (`crates/dots-providers/src/git.rs`) is a managed clone. The CLI registers each package with `dest = <data>/git/<name>` (`crates/dots-cli/src/providers.rs`). The model's `GitProvider` table has only `url` and `rev`.
  - Install runs `git clone`, plus `checkout --detach <rev>` for a commit.
  - Upgrade runs `pull --ff-only`, or `fetch` plus `checkout --detach origin/<rev>`.
  - `installed()` reads `.git/HEAD` with no processes. `latest()` is `ls-remote <url> HEAD`.
  - It has no build step and no uninstall. `Plugin manager shapes` in `provider-contract` already says plugin directories use the git provider "with `dst`", but `dst` is not implemented.
- **The `script` provider** already has everything a build needs: shell selection, timeout, the script runtime environment (`ScriptProvider::script_env`), logs at `<state>/logs/<run>/<pkg>.<kind>.log`, and `check-failed-after-install`.
- **cargo `git` sources:** `.crates2.json` records the source of each install as `git+<url>?rev=<r>#<sha>` or `?branch=<b>#<sha>`. `stale_reason` already compares it with the declared `git`/`rev`. `latest()` skips git sources, so a git crate is never outdated.
- **The sharing review** (`crates/dots-review/src/items.rs`) lists the `providers.script.*` command fields of a followed package. `scripts = "deny"` is enforced from the same items in `review_glue.rs`.

## Goals / Non-Goals

**Goals:**
- One declaration replaces dopamine's 40-line `install.sh` and gives herdr-app an installer.
- A working copy is never damaged: no reset, stash, branch switch or delete, ever.
- Reuse the script machinery for running the build, instead of a second command runner.

**Non-Goals:**
- Running the build from a separate scratch clone or worktree. The build runs in the user's clone.
- Choosing a Node or Rust toolchain for the build. That stays in the `build` command (for example `fnm use`).
- Uninstalling the clone. `uninstall` runs only when it is declared, and the clone stays.
- Following a branch with `uv` git sources (possible later, with the same pattern as cargo).

## Decisions

### 1. Extend `[providers.git]`; no new provider

A package declares this:
```toml
[providers.git]
url    = "git@github.com:ofirgall/herdr-app.git"
dst    = "~/workspace/personal/herdr-app"
branch = "master"
build  = "make install"
check  = "test -d /Applications/Herdr.app"
```

- **Why:** it is the same object (a clone), and `installed`, `latest` and the plan rendering already exist. A new `source` provider would duplicate all of that.
- **Why not just improve `script`:** `script` has no structured idea of a clone, so dots could not decide on its own when to pull or what counts as outdated.
- **Key name `dst`, not `dest`:** it matches `[[files]] dst` and the existing spec text. The provider keeps reading the `dest` opt internally.

### 2. The working-copy update is one shell action that decides at run time

Whether the clone is clean and on its branch can change between plan and apply, because the user is editing it. The upgrade action is therefore one `/bin/sh -c` script, shown verbatim in the plan like the existing `rev` checkout. It does three things:

1. If the clone is clean and `HEAD` is `refs/heads/<branch>`: `fetch origin <branch>`, then `merge --ff-only origin/<branch>`.
2. Otherwise: print `dots: <dst> has local changes (or is on <other>); building it as is` and skip the pull.
3. Run `build` in `dst`.

- **The plan's label still comes from a plan-time read** (`local changes, not pulled`), so the user sees it before confirming.
- **Windows:** the same flow is written in PowerShell, using the existing `two_step` pattern.
- **Alternative considered:** a separate pull action plus a separate build action. Rejected because a failed pull must not be followed by a build of stale code, and one action keeps one log.

### 3. The build reuses `ScriptProvider` execution

`GitProvider` gets an optional build config: `build`, `check`, `uninstall`, `shell`, `timeout`.

- The build runs through the same function that runs script installs: shell choice, environment, timeout, the log file named `<pkg>.build.log`, then `check`.
- The logic is factored out of `script.rs` into a shared helper, not duplicated.

### 4. The built commit is kept in a receipt file

- **Where:** `<state>/git-builds.json`, mapping package to `{ commit, dirty, dst, built_at, state }`. It is written only after the build and `check` succeed. `state` is a hash of the tracked uncommitted changes at build time. Without it, new edits since a dirty build could not be told apart from the edits that were built.
- **What counts as uncommitted:** tracked files only (`status --porcelain -uno`), so build output and other untracked files never make a clone look dirty or stop a pull. A build that modifies tracked files (a regenerated lockfile) does make the clone dirty, and it is not pulled until that change is committed.
- **Why a receipt instead of `.git/HEAD`:** HEAD tells you what is checked out, not what was built. The two differ after a failed build, a local commit, or an edit.
- **Why state and not data:** it describes this machine's install, like the journal. This follows the cargo path-rev receipt (`.dots-path-revs.json`), but under the dots state dir, because `dst` is the user's folder.
- **How `installed()` uses it:** the version is `receipt.commit[..7]`, plus `-dirty` when it was built dirty. The package counts as missing when there is no receipt or `check` fails.
- **`stale_reason()`** reads HEAD and the uncommitted state with git plumbing (`git -C dst status --porcelain`; one process per package, only for packages with `build`). It returns `HEAD <x> differs from built <y>` or `uncommitted changes since the build`.

### 5. Following a branch: `latest()` and the lock

- **`latest()`:** with `branch`, it runs `ls-remote <url> refs/heads/<branch>`. Without it, it keeps `HEAD` as today.
- **What counts as outdated:**
  - The plan compares `latest` with the receipt's commit only when the clone would actually be pulled, that is, when it is clean and on the branch. Otherwise the package is not outdated because of the remote; it shows `local changes, not pulled`.
  - A clone that has *new* local work (decision 4) is still rebuilt without a pull, through `stale_reason`.
- **Lock:** the row's `rev` is the built commit. A branch package is treated like `latest` under the lock rules: a fresh machine builds the branch tip, and the plan shows the row moving. A locked rev is never checked out into a working copy, because that would detach the user's branch. If you need a fixed version, use `rev` instead of `branch`.

### 6. cargo `branch`

- **Install:** `--branch <b>` instead of `--rev`.
- **`latest()`:** for a `git` + `branch` spec, `ls-remote <url> refs/heads/<b>` gives the sha.
- **Installed version:** the sha from `.crates2.json` (`#<sha>`).
- **Outdated:** the existing `stale_reason` already parses that sha. It gains a branch comparison: the sha differs from the remote tip, and only when the tip is known (online).
- **`--force`:** the upgrade already adds it for git sources.

### 7. Validation in the model

The package loader rejects:
- `branch` together with `rev`, for git and for cargo;
- a `dst` outside the home directory;
- `check`, `uninstall` or `shell` on a git provider without `build`.

The package JSON schema in `schemas/` gets the new keys.

### 8. Review

`items.rs` also walks `providers.git.{build,check,uninstall}`, so a followed package's build commands are review items and fall under `scripts = "deny"`, like `providers.script.*`.

## Risks / Trade-offs

- [The build runs in the user's clone, so a half-finished edit can break the install] → The build only runs on apply or upgrade, the plan says `building it as is` when the clone has changes, and a failed build leaves the previous receipt (and app) in place.
- [`status --porcelain` on every status call costs one process per built package] → Only packages with `build` pay it, and it runs in `stale_reason`, which is only called for installed packages that the version rules leave alone.
- [A long build (Electron, ~2 min) blocks the run] → It uses the script `timeout`: the 20-minute script default, overridable per package with `timeout`. It shows as `still running` like other long actions.
- [A branch package is not reproducible from the lock alone] → This is by design and documented. `rev` remains the reproducible choice.
- [A `dst` already present from a manual clone (herdr-app today)] → The install adopts it when its `origin` matches `url`, syncs it as an update would (fast-forward when clean and on the branch), and builds it. It refuses otherwise (spec: "Folder holds something else"). The adoption applies to every git package, including plain clones without `build`, which used to fail on an existing folder.
- [`dots outdated` decides "would the clone be pulled" when it fetches `latest`, and caches that for 6 hours] → Starting or finishing edits in the clone can take up to that long to show in `outdated`. `apply` and `--refresh` re-read the clone.
- [On a fresh machine with an older lock, the plan cannot know the commit it will build] → The lock row shows `<old sha> -> (installed)`, and the row is written with the built commit after the build.
- [cargo branch packages show the crate version, not the commit, in the "installed" column of `dots outdated`] → The remote sha is shown as latest. This is cosmetic, and the version shown is still correct.

## Migration Plan

- Existing `[providers.git]` packages have no new keys and keep today's behaviour and paths.
- In the user's dotfiles, after this ships:
  - `dopamine` moves to `[providers.git]` with `dst`, `branch = "master"`, `build` (the `fnm use` plus npm and electron-builder lines) and `check`, and its `install.sh` is deleted.
  - `herdr-app` gets `[providers.git]` with `branch = "master"` and `build = "make install"`.
  - `herdr` moves from `rev` to `branch = "fork-v0.9.x"`.
- **Rollback:** remove the keys. The receipt file is ignored by older versions.
