# Proposal

## Why

v1.0.0 shipped `dots` as a single-user manager: one person, their own repo, their machines. The next step is reuse: following a friend's or a team's bundles and packages at a pinned commit with local overrides, or copying them with provenance, and pulling updates safely. Sharing was designed and specified in `implement-dots-v1` (group 9 there, and design D10 "Order of trust") but deferred on 2026-11-29 so v1 could ship. This change carries that work.

## What Changes

- **Sources**: parse `owner/repo`, `github:…@ref`, `git+ssh` and local paths; keep a local mirror cache of remotes; `dots search`.
- **`dots add bundle|pkg`**: follow mode (upstream entries, a lock pin, namespacing, `--as`, isolated upstream resolution with chains and cycles), and `--copy` with `[origin]` provenance.
- **Real-machine preview** before adding: package and file verdicts and headline counts. It is read-only, with `--dry-run` and `--exclude`.
- **Code review** of scripts, hooks, checks and skills from a source, with line counts and a viewer. Also `trust = "review"` and `scripts = "deny"` per source.
- **`dots sources` and `dots pull`**: bump the followed rev, 3-way merge copies, stop on stale overrides, and `--to` a rev.
- **`eject` and `uneject`**, and **patch layers** on upstream content with `adopt --as-patch`.
- **Sharing parts of integrity and worktrees**: author pins, upstream content hashes, and trialling a package from a source.
- The TUI's Sources panel and the Home "bundle updates" line, already coded against `sources --json` (`add-tui` D9), light up when the command exists.

## Capabilities

### New Capabilities
- `sharing-sources`: reusing someone else's bundles and packages (follow or copy), previewing and reviewing them, and pulling updates. Moved here unchanged from `implement-dots-v1`.

### Modified Capabilities
<!-- None as deltas. Several shipped capabilities already contain requirements whose sharing half waits for this change: integrity (source content hashes, author pins), file-management (patch layers on upstream content), overrides (eject), worktrees (trialling from a source), agent-skill-packages (patches going stale on pull), terminal-ui (viewing a script before confirming) and provider-contract (build commands from a source). The scenarios involved are listed as "v1.1" in `openspec/changes/archive/2026-12-01-implement-dots-v1/scenario-audit.md`. -->

## Impact

- **Code**: a source and mirror module, `add`/`search`/`sources`/`pull`/`eject`/`uneject` handlers (today stubs that report `not-implemented`), and engine support for upstream entries in the lock.
- **Security**: code from a source never runs during a preview, `search` or `sources` (v1 design D10). Scripts are not sandboxed, and the docs say so.
- **Release**: v1.1.
