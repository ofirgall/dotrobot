## Context

`build-from-source-forks` gave `[providers.git]` working copies (`dst`, `branch`, `build`), a receipt per build in `<state>/git-builds.json` (`commit`, `dirty`, `state`), and `[providers.cargo] branch`. Cargo's own install record (`.crates2.json`) carries the commit of a git install. A package's `stale_reason` already makes the plan upgrade an install that does not match its spec (cargo: source or `rev` mismatch; git: HEAD differs from the build). Schema validation rejects `branch` with `rev` (`dots-model/src/schema.rs`). `dots pin` edits `package.toml` with `toml_edit` (`dots-cli/src/pin.rs`). The motivating repo (dotfiles) already runs a pre-commit hook through `core.hooksPath`.

## Goals / Non-Goals

**Goals:**
- One reading of `min_rev` across git, cargo and script: "the install contains this commit".
- `apply` fixes an install that is behind; nothing ever moves one that is ahead.
- The hook can only raise `min_rev`, never fails a commit, and never stages anything but the `min_rev` line.

**Non-Goals:**
- Rolling every machine back. `min_rev` is a floor; see Risks.
- Sharing or committing `dots.lock`; per-machine locks are a separate question.
- Installing the git hook. dots documents the one line; the repo owns its hooks.
- `min_rev` for providers whose versions are not commits (brew, apt, npm, ...).

## Decisions

**A new key, not `rev` + `branch`.** `rev` means "exactly this commit" for both git (checked out) and cargo (`--rev`), and `branch` with `rev` is an error that `build-from-source-forks` specifies. Giving the pair a new meaning would silently change existing packages. `min_rev` says what it is and lints cleanly against `rev`.

**Ancestry is the order.** Commits have no version order, but "A contains B" (`git merge-base --is-ancestor B A`) is exactly "built from B or later on the same line". Diverged commits are neither older nor newer: `apply` fails with the reason (it cannot fast-forward anyway), and `--from-build` keeps `min_rev`.

**Where ancestry is read.**
- git: the working copy itself. When `min_rev` is missing locally, `git fetch origin` once (the clone already belongs to the user's remote).
- script: the declared `repo` directory, same rule. The script's `version` still reports the installed commit; `repo` only answers ancestry and "is it on the remote".
- cargo: there is no user clone. dots keeps a bare repository per url under `<cache>/dots/git-revs/<hash>.git`, fetched with `GIT_TERMINAL_PROMPT=0` and the package's `git_fetch_with_cli` setting. Using cargo's private `~/.cargo/git/db` was rejected: its layout is cargo-internal and it may lack the commit.

Plan-time fetches obey the existing query timeout and are cached per url and run; a failed fetch makes the answer unknown (a warning), never "satisfied".

**`stale_reason` carries it.** A `min_rev` miss is one more stale reason (`built 2bffc21 is older than min_rev 4b58117`), so the plan, apply, JSON and journal need no new step kind. For git it combines with the existing pull-state label, so a dirty clone shows why it will fail. After the action, the provider re-reads the commit and returns `min-rev-not-reached` when it still misses, which keeps a branch tip that does not contain `min_rev` from passing silently.

**`--from-build` reads what the provider recorded, not HEAD.** git: the receipt (`commit`, `dirty`); cargo: the install record; script: `version` (a `-dirty` suffix counts as dirty). Reading the clone's HEAD would pin commits that were never built. "On the remote" is `git merge-base --is-ancestor <built> origin/<branch>` after a fetch (cargo: in the bare repo; script: the `repo`'s upstream branch).

**`--staged` edits two copies, one line each.** The new `package.toml` text for the index is made from the index blob (`git show :<path>`), with only `min_rev` replaced through `toml_edit`, then written with `git hash-object -w` and `git update-index --cacheinfo`. The working tree file gets the same one-line edit. Partial commits therefore get the pin and nothing else, and the next commit does not revert it. A hand edit is detected by comparing the index blob's `min_rev` with `HEAD`'s.

**Opt-out by environment.** Git hooks take no flags, so per-commit control is `DOTS_NO_PIN=1 git commit …`. `--no-verify` also works but skips every other hook of the repo.

## Risks / Trade-offs

- [Lowering `min_rev` does not roll machines back] → Documented: a machine already past the floor keeps its build. To roll back, revert in the fork and pin the revert commit; it is a descendant, so every machine moves forward onto it.
- [The machine that commits a config change may not be the one that built the app] → `--from-build` on that machine keeps the old `min_rev` and says so; the user pins from the building machine or by hand. No silent wrong pin.
- [A pin pointing at a pushed-then-force-pushed commit] → The fetch cannot find it: unknown state, a warning, no change. `dots pin <pkg> <commit> --allow-downgrade` repairs it.
- [Plan-time network access] → Only when `min_rev` is not already known locally, cached per run, bounded by the query timeout, and skipped by `--offline` (state unknown).
- [kv-like bootstrap order] → A script package that needs a newer tool to answer `check` (kv-env needs `kv check`) still needs that tool pinned first; `requires` orders the install, and the check itself must tolerate the old tool. Documented in providers.md.

## Migration Plan

Additive: no existing package changes meaning. Dotfiles move after release:
1. `herdr-app`: add `min_rev` (current build) and `pin_on_commit = true` next to `branch`.
2. `kv`: replace `rev = "c615c7a"` with `branch = "master"`, `min_rev = "c615c7a"`, `pin_on_commit = true`.
3. `kv-env`: `repo = "~/.local/share/kvim-envs/main/lazy/KoalaVim"` (Windows path in its platform table), `min_rev`, `pin_on_commit = true`.
4. The dotfiles pre-commit hook gains `dots pin --from-build --staged`.

Rollback: remove the keys; packages fall back to plain branch following.
