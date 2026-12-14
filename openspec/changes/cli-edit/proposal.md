# Proposal

## Why

Editing a dotfile source today means knowing where it lives in the repo and opening it by hand. Only `dots override edit` creates and opens a file for you, and the TUI opens raw paths in `$EDITOR`. The web UI (`web-editor`) needs to read and save repo files without breaking the "dots is the only writer" rule, which means it needs path resolution, conflict detection and lint feedback. Putting that in one CLI command serves the terminal, the TUI, the web and scripts in the same way.

## What Changes

- New command `dots edit <target> [--kind <kind>] [--machine] [--json] [--write --expect <sha|none>]`.
- **Targets**, all using the names dots already uses:
  - a package name: its `package.toml`
  - `<pkg>:<relpath>`: a file inside that package's directory
  - a bundle name: its `.toml`
  - an override address such as `pkg:ghostty/setting:font_size`: the override file that address belongs to, scaffolded the same way as `override edit`; `--machine` picks the machine scope
  - a todo id `<pkg>/<id>`: its manual-action markdown
  - `machine`: `machine.toml`
  - `--kind package|file|bundle|override|todo|machine` resolves a target that could mean more than one thing
- **No flags:** opens the resolved file in `$VISUAL`, else `$EDITOR`, else `vi`, and reports the result like `override edit` does.
- **`--json` without `--write`:** prints `{target, kind, path, exists, content, sha, language}` and opens no editor. A missing override file shows its scaffold as content, but nothing is written.
- **`--write --expect <sha|none>`:** reads the new content from stdin and refuses with `edit-conflict` if the file's current SHA-256 differs from `<sha>` (`none` means the file must not exist yet). It writes atomically, only to the path the target resolves to, then lints the repo and returns the diagnostics that point into that file, with line and column, plus the new sha.
- Refusals, each with a stable error code:
  - a target inside a followed upstream (`edit-followed-item`, hint: the override address to edit instead)
  - a path escaping the package (`edit-outside-target`)
  - non-UTF-8 content (`edit-not-text`)
  - files over 1 MiB (`edit-too-large`)
  - unknown targets (`edit-unknown-target`, with "did you mean")
  - ambiguous targets (`edit-ambiguous-target`, naming the `--kind` choices)
  - override and todo targets while the repo does not load (`edit-repo-broken`). Package, file, bundle and `machine` targets still resolve from the folders, so the file that breaks the repo can be fixed

Nothing is **BREAKING**: a new command, and `override edit` is unchanged.

## Capabilities

### New Capabilities

- `source-editing`: resolving a target to a repo or machine file, reading it with a content hash, opening it in an editor, and writing it safely with conflict detection and lint feedback.

### Modified Capabilities

- `cli-surface`: the command tree and signature table gain `edit`.

## Impact

- `dots-core`: `commands.rs` gains `edit`, a new `schemas/dots-edit.schema.json`, and new error codes in the error registry.
- `dots-cli`: `cli.rs` (`Cmd::Edit`), a new `edit_cmd.rs` (resolution, read, editor, write, lint filter), `override_cmd.rs` (its `file_for`/`scaffold` shared with `edit` rather than copied), `lint_cmd.rs` (lint returns its diagnostics for reuse), completions (dynamic package, bundle and todo names, override addresses).
- Tests: a new `crates/dots-cli/tests/edit.rs` and JSON contract updates.
- Used by `web-editor` (wave 2) through the web server, with the target strings from `web-foundation` D8.
