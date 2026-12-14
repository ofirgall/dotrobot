# Design

## Context

See proposal.md (Why). What exists today:

- `override_cmd.rs` `edit()`: parses an address (`show::parse_in`), maps it to `overrides/…` or `~/.config/dots/overrides/…` (`file_for`), writes a scaffold (`scaffold`), runs `$EDITOR` (falling back to `vi`) through `sh -c`, removes an untouched scaffold, and reloads the repo to set `valid`.
- The TUI's `e` key opens `<root>/<rel>` with `$VISUAL`/`$EDITOR` (`dots-tui/src/panels/mod.rs` `edit_action`). It is not a dots command, so the web cannot reuse it.
- `lint_cmd.rs` lints the whole repo and builds the report inline. `Diagnostic.provenance[]` carries `file`, `line` and `col`, which is enough to keep only the diagnostics for one file.
- Followed upstream items load from `<data>/upstreams/<alias>/<rev>/` (`dots-source/src/tree.rs`), outside the repo. A package's `dir` tells which tree it came from.
- `web-foundation` D8 fixes the target strings the web passes: `ghostty`, `ghostty:config/macos`, a bundle name, an override address, a todo id, `machine`.

## Goals / Non-Goals

**Goals:**
- One resolver from target to path, shared by the editor mode, `--json` and `--write`.
- A safe write path for non-terminal callers: conflict detection, atomic replace, no writes outside the resolved file.

**Non-Goals:**
- Editing arbitrary repo files that no target names, such as `dots.toml`, `lib/` or `README`. These can be added later as targets (for example `repo:manifest`).
- Merging conflicting edits. The caller decides (the web shows reload, keep mine, or diff).
- Changing `dots override edit`'s behavior.

## Decisions

### D1. Resolution order

The target string is matched in this order. The first rule that matches more than one thing gives `edit-ambiguous-target`:

1. `--kind` given: only that kind is tried.
2. Literal `machine`: the machine file, unless a package or bundle is also named `machine`.
3. Contains a known address prefix (`pkg:`, `bundle:`, `provider:`, `priority:`, `repo:`, `upstream:`), or `<alias>:<name>` where `<alias>` is a followed upstream and not a package name: an override address, through `show::parse_in` and `file_for`.
4. `<x>:<rest>` where `<x>` is a package name: a package file.
5. `<pkg>/<id>` where the package has that manual action: a todo.
6. A bare name: a package or a bundle. If both exist, the result is ambiguous.

Rule 3 runs before rule 4, so `pkg:ghostty` is always an override. A package that shares its name with an upstream alias makes `<name>:<x>` ambiguous, and `--kind file` or `--kind override` settles it.

Details settled during implementation:

- `--kind override` sends any target through the address parser, so `--kind override ghostty` and `--kind override ghostty/setting:x` work as well as the prefixed forms.
- An `<alias>:<name>` address names a followed item, whose overrides live under its local key. It resolves to the override file for `pkg:<key>` (or `bundle:<key>`), the same file `override edit pkg:<key>` uses.
- In editor mode, a `<pkg>:<relpath>` file that does not exist yet is passed to the editor as is: dots does not create it or its parent folders. Creating files with parents is `--write --expect none`'s job (D4).

### D2. Shared override helpers

`file_for`, `scaffold` and the scope choice move out of `override_cmd.rs` into a small module that both commands use. `override edit` keeps its exact behavior, including the `$EDITOR`-only lookup. `dots edit` uses `$VISUAL` first, the way the TUI does. Making `override edit` honor `$VISUAL` too is a possible follow-up, but not in this change, so that its behavior stays the same.

### D3. Hash and the `none` sentinel

- `sha` = lowercase hex SHA-256 of the raw bytes. SHA-256 rather than mtime, because an editor's save, a `git checkout` and a `dots pull` can all change content while leaving the mtime ambiguous.
- `--expect none` means "I believe the file does not exist". It is how the web creates an override or a new package file without a second command.
- The check-then-write has a tiny race window. It is narrowed by writing to a temp file in the same directory, re-hashing the target, and only then renaming over it. It is acceptable because dots never holds edits open, and the web shows the on-disk-change banner.

### D4. Atomic write

- Write to `<dir>/.<name>.dots-edit-<rand>`, fsync, copy the old file's mode (new files get 0644 minus umask), then rename. On Windows, use `ReplaceFileW` semantics through `std::fs::rename` (replace allowed).
- Missing parent directories are created only below the package directory, or the override root for override targets.
- No backup copy: the repo is in git, and the old content is the caller's `--expect` version.
- A target that is a symlink (allowed only when it resolves inside the package, or for package, bundle and machine files such as a symlinked `machine.toml`) is written through: the temp file goes next to the link's real target and replaces it, so the link survives.

### D5. Text and size limits

- Content must be valid UTF-8, and at most 1 MiB on read and on write. Otherwise `edit-not-text` or `edit-too-large`. The limit keeps the web from loading large generated files and covers every real config file.
- Line endings are written exactly as received. The web keeps what it read.

### D6. Followed items

- If the resolved path is under `<data>/upstreams/`, opening an editor and `--write` are refused with `edit-followed-item`. The hint is the override address for the same object (`pkg:<name>`, or `pkg:<name>/file:<dst>` when it can map a package file to its file entry, otherwise `pkg:<name>`). `--json` reads are allowed with `read_only: true`, so the web can show the original next to an override.
- Copied items (with `[origin]`) live in the repo and are editable.

### D7. Lint after write

- `lint_cmd.rs` is split so that the diagnostics can be collected without building the report (`collect(ctx) -> (errors, warnings, loaded: bool)`).
- After a write, run it and keep the diagnostics where any `provenance.file` resolves to the written path. Load errors count too: a TOML syntax error in the written file is reported with its line and column.
- `valid` = whether the repo loads. The write result is `ok: true`, exit 0, whether or not there are diagnostics. The caller saved what it meant to save and needs the feedback, not a failure.
- Cost: a full lint is about 0.2–0.4s on a large repo. That's acceptable on save, and it can be narrowed to one package later.

### D8. Report shape (`dots/edit@1`)

```json
{ "target": "ghostty:config/macos", "kind": "file",
  "path": "/home/u/dotfiles/packages/term/ghostty/config/macos",
  "exists": true, "read_only": false, "language": "text",
  "content": "...", "sha": "9f…" }
```

After `--write`, `content` is left out, and `written: true`, `created`, `sha` (new), `valid` and `diagnostics: [{severity, code, message, line, col}]` are added. After a refused write, the error carries `current_sha` in its provenance-free data (`data.current_sha`).

### D9. Web usage

`web-editor` calls `dots edit <t> --json` to load and `dots edit <t> --write --expect <sha>` with stdin to save. For "Open in editor" it runs `dots edit <t>` with `VISUAL` set to the `ui.toml` editor command. That command must wait for the window to close (`code --wait`); otherwise the untouched-scaffold cleanup would delete a new override at once. That's documented in `web-editor`.

### D10. A repo that does not load

- `run` tries `load_repo` first. If it fails and the root (found by the same step `load_machine` uses, `context::find_root`) holds a `dots.toml`, the resolver works from a `Lookup` built from the folders instead of the loaded repo. If there is no root, it fails with the load errors as before.
- `Lookup` holds `packages: name -> [dir]` and `bundles: name -> [path]`, built either from the loaded repo or from `dots_model::walk_packages` and `walk_bundles` (the same discovery as loading, no parsing). The D1 order, `--kind`, containment and "did you mean" code is shared. A name that maps to several directories is `edit-ambiguous-target`.
- Followed items are unknown in this mode; everything found is under the root, so `read_only` is false.
- Override and todo targets need parsed packages and the override scope, so they fail with `edit-repo-broken` (message names the target, the hint the first load error); the load errors follow it in `errors`.
- A `--json` read carries the load errors as `warnings`. `--write` needs only the root; its diagnostics come from the lint collect after the write, so a fixed file reports `valid: true`.

## Risks / Trade-offs

- [Target strings can collide (package vs bundle, package vs alias)] → Deterministic order, `edit-ambiguous-target` naming the matches, and `--kind`.
- [Race between hash check and rename] → Re-hash just before the rename. The remaining window is milliseconds and only matters between two writers saving at once.
- [Full lint per save is slower than a per-file check] → Acceptable for now (D7). The report shape doesn't change if it gets narrowed later.
- [A non-waiting GUI editor plus a new override scaffold loses the scaffold] → Same as `override edit` today. Documented, and the web passes a waiting command.

## Migration Plan

Additive: a new command, and shared helpers extracted from `override_cmd.rs` with no change in behavior (its existing tests guard that).
