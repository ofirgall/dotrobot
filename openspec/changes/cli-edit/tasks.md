# Tasks

## 1. Command surface

- [x] 1.1 Add `edit` to `COMMANDS` in `dots-core/src/commands.rs` (next to `override`), add the `dots/edit@1` schema (D8) and regenerate `schemas/dots-edit.schema.json`. Verify the schema-sync test passes
- [x] 1.2 Register the error codes `edit-unknown-target`, `edit-ambiguous-target`, `edit-outside-target`, `edit-followed-item`, `edit-not-text`, `edit-too-large` and `edit-conflict`, with messages and hints, in the error registry. Verify the registry test covers each
- [x] 1.3 Add `Cmd::Edit { target, kind: Option<EditKind>, machine, write, expect: Option<String> }` with `override_usage`. `--write` requires `--expect`, and an unknown `--kind` is exit 64. Verify with tests in `crates/dots-cli/tests/edit.rs`
- [x] 1.4 Add `edit` to the completions (package, bundle and todo names, `machine`, override addresses, `--kind` values) and to the CLI compat baseline. Verify the completions, `cli_contract` and `json_contract` tests pass

## 2. Shared override helpers

- [x] 2.1 Move `file_for`, `scaffold` and the scope directory choice from `override_cmd.rs` into a shared module, used by `override edit`. Verify the existing `override` tests pass unchanged

## 3. Resolution

- [x] 3.1 Implement the resolver (D1) for package, file, bundle, override, todo and machine, with `--kind` and `--machine`. Verify with a fixture repo (categories, an upstream alias, a package and a bundle with the same name) and a test per rule, including `edit-ambiguous-target` and `edit-unknown-target` with "did you mean"
- [x] 3.2 Containment for `<pkg>:<relpath>` (`..`, absolute paths, symlinks out of the package), and a directory target refused. Verify `ghostty:../../dots.toml` and a symlink-escape fixture give `edit-outside-target`
- [x] 3.3 Followed items: detect paths under `<data>/upstreams/`, refuse editor and write with `edit-followed-item` and an override-address hint, and allow `--json` with `read_only: true`. Verify with a followed-upstream fixture

## 4. Read and editor modes

- [x] 4.1 `--json` read: content, `sha` (SHA-256 hex, null when the file is missing), `exists`, `read_only`, `language` from the file name, the scaffold as content for a missing override (nothing written), and the UTF-8 and 1 MiB checks. Verify with tests per field and for `edit-not-text`/`edit-too-large`
- [x] 4.2 Editor mode: `$VISUAL`, else `$EDITOR`, else `vi`; create and clean up an untouched override scaffold; `editor-failed`; report path, created and valid. Verify with a fake editor script (VISUAL preferred; untouched scaffold removed; a failing editor gives `editor-failed`)

## 5. Write mode

- [x] 5.1 `--write --expect <sha|none>`: read stdin with the text and size checks, compare hashes (`edit-conflict` with `data.current_sha`), create missing parents only inside the package or override root, atomic temp-file-and-rename keeping the mode, re-hash before the rename. Verify with tests for a matching sha, a stale sha (file untouched), `none` on a missing file, `none` on an existing file (conflict), and that the mode is kept
- [x] 5.2 Split `lint_cmd.rs` into collect and report, without changing `dots lint` output (verify that its golden tests pass)
- [x] 5.3 After a write, filter lint and load diagnostics to the written path, and report `diagnostics` (severity, code, message, line, col), `valid`, the new `sha` and `created`, exit 0. Verify with a test that writes an unknown key on line 7 and expects `schema-unknown-key` at line 7, and one that writes a TOML syntax error and expects `valid: false` with a line and column
- [x] 5.4 Edit a repo that does not load (D10): resolve package, file, bundle and `machine` targets from the folders when the repo fails to load, refuse override and todo targets with the new `edit-repo-broken`, and make `write` need only the root. Verify with tests in `crates/dots-cli/tests/edit.rs` (broken `package.toml` read, fixed and still-broken writes, bundle, file and machine targets, `..` escape, override and todo refusal, duplicate package names)

## 6. Docs

- [x] 6.1 Document `dots edit` (targets, `--kind`, `--json`, `--write --expect`, error codes, waiting editors) in the README command reference and UX.md. Verify that the examples run as written against the fixture repo
