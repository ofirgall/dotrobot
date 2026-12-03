# Tasks

Moved from `implement-dots-v1` group 9 on 2026-12-01 (old numbers noted).

## 1. Sources and adding

- [x] 1.1 (was 9.1) Implement source parsing (`owner/repo`, `github:…@ref`, `git+ssh`, local path), the remote mirror cache, and `dots search`. Verify against a local fixture remote.
- [x] 1.2 (was 9.2) Implement `add bundle|pkg` in follow mode: upstream entries, lock pin, namespacing, `--as`, the wrong-kind error and upstream resolution isolation (chains, cycles). Verify the follow-a-bundle, wrong-kind, local-name-taken and chained-upstreams scenarios.
- [x] 1.3 (was 9.3) Implement `add --copy` with `[origin]`. Verify the source-disappears scenario (status and apply unaffected; `pull` reporting the source unreachable is verified with `pull` in 2.1).
- [x] 1.4 (was 9.4) Implement the real-machine preview (package and file verdicts, the headline counts, read-only, `--dry-run`, `--exclude`). Verify the existing-unmanaged-install, replace-with-diff and unknown-copy-on-PATH scenarios.
- [x] 1.5 (was 9.5) Implement the code review (scripts, hooks, checks and skills, with line counts and the `v` viewer), `trust = "review"` and `scripts = "deny"`. Verify the pull-with-changed-script and declarative-only-upstream scenarios.

## 2. Updates and local control

- [x] 2.1 (was 9.6) Implement `dots sources` and `dots pull` (followed rev bump, 3-way merge for copies, stale-override stop, `--to`). Verify the behind-upstream, stale-override-stops-pull and pin-to-rev scenarios.
- [x] 2.2 (was 9.7) Implement `eject` and `uneject`. Verify the eject-followed-package and free-text-edit-blocks-uneject scenarios.
- [x] 2.3 (was 9.8) Implement patch layers on upstream content (no fuzz, atomic, the `patch-does-not-apply` error) and `adopt --as-patch`. Verify the stale-patch scenario.
- [x] 2.4 (was 9.9) The parts of integrity and worktrees that need sources: author pins, upstream content hashes, trialling a package from a source.

## 3. Wrap-up

- [x] 3.1 Verify every scenario marked v1.1 in the v1 scenario audit, and the TUI's Sources panel and Home "bundle updates" line against real `sources --json`. Document the new commands in `docs/commands.md` and the README.
