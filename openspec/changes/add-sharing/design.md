# Design

## Context

- The design of sharing was settled in `implement-dots-v1` (archived): decision D10 "Order of trust", and the v1.1 row of D11 (milestones). The command signatures already exist in `cli-surface` and `--help`; the handlers report `not-implemented`.
- v1.0.0 ships patch layers, structured patches, overrides, `adopt`, the lock, integrity for local content and worktrees. Sharing builds on these and does not replace them.
- The TUI already reads `sources --json` and shows a placeholder while it reports `not-implemented` (`add-tui` D9).

## Goals / Non-Goals

**Goals:**
- Follow or copy someone else's bundles and packages without giving up local control: overrides, pins, review before code runs.
- Pulls never silently change what runs: changed scripts are shown first, and stale overrides stop the pull.

**Non-Goals:**
- A central registry or index. Sources are git repos and paths.
- Sandboxing scripts (rejected in v1 D10: not portable, and it gives a false sense of safety).
- Publishing or pushing to a source from dots.

## Decisions

### D1. Carry v1's design unchanged
- D10 (order of trust) applies as written: no code from a source runs during a preview, `search` or `sources`; scripts, hooks, checks and skills are shown before they first run and on every pull that changes them; `scripts = "deny"` and `integrity = "enforce"` are per-source policies.
- **Why:** it was reviewed when the specs were written. Changes found during implementation update this design, not the archived one.

### D2. Requirements that live in other capabilities stay there
- The sharing halves of integrity, file-management, overrides, worktrees, agent-skill-packages, terminal-ui and provider-contract are already in those main specs. This change implements them and verifies their v1.1 scenarios (listed in the v1 scenario audit), rather than moving them.

## Risks / Trade-offs

- [Upstream repos change shape under a follower] → Pin to a commit in the lock; stale overrides stop `pull`; `eject` gives the follower a local copy.
- [Running someone else's scripts] → Review before the first run and on every change; `scripts = "deny"`; the docs state that scripts are not sandboxed.
