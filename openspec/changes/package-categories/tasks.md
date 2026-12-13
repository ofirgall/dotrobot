# Tasks

## 1. Discovery and identity (dots-model)

- [x] 1.1 Add `walk_packages` / `walk_bundles` (recursive; a `package.toml` makes a leaf; skip dot-dirs; sorted) and `index_tree(root)` in `dots-model`. Verify with unit tests: nested package, nested bundle, a package with a nested `package.toml` inside it, dot-dirs skipped.
- [x] 1.2 Switch `load_packages` / `load_bundles` in `repo.rs` to the walkers. Store `Package.rel` and the new `Bundle.path`. Keep `schema-name-mismatch` and the `@` check with the real display path. Verify that all existing `dots-model` tests pass unchanged (flat repos).
- [x] 1.3 Change `package-missing-manifest` to fire only for a directory whose subtree has no `package.toml`. Verify with a test: an empty `packages/old/` warns, and `packages/cli/` containing `fd/` does not.
- [x] 1.4 Add the `duplicate-name` error code (`dots-core/src/errors.rs`, `docs/errors.md` via `gen-errors-doc`) and report it for duplicate package and bundle names, dropping every copy. Verify with tests for both kinds, each naming both paths.
- [x] 1.5 Add `Repo::package_file` / `bundle_file`, and use real paths in `effective.rs` (`:1021`, `:1039`), `explain.rs` and `follow.rs` (collision `left`). Verify with a new fixture `crates/dots-model/tests/fixtures/categorized/`: `dots show --effective` provenance names `packages/term/ghostty/package.toml`.
- [x] 1.6 Confirm overrides stay name-keyed. Verify with a `categorized` fixture test: `overrides/packages/ghostty/override.toml` applies to `packages/term/ghostty/`, and no stale-override finding appears.

## 2. Real paths everywhere else

- [x] 2.1 Replace hand-built paths in `dots-resolve` (`lint.rs`, `pass.rs`) with the stored paths. Verify with a lint test on the `categorized` fixture: an unknown tag is reported at `packages/dev/fd/package.toml`.
- [x] 2.2 Replace hand-built paths in `dots-config/src/lib.rs` and `dots-review/src/record.rs`. Verify that the stale-setting warning and the review record name the nested file (unit tests).
- [x] 2.3 Replace hand-built paths in `dots-cli`: `pin.rs`, `pin_rev.rs`, `migrate.rs`, `verify.rs`, `integrity.rs`, `inspect.rs`, `agent_skill.rs`, `completions.rs`. Verify that `dots pin`, `migrate` and `verify` edit or report the nested `package.toml` (CLI tests on a categorized repo built in `dots-testkit`), and that completions list nested package and bundle names.
- [x] 2.4 Make `history.rs` pass the package's real directory to `git log`. Verify with a test: `dots log fd` shows a commit that touched `packages/cli/fd/`.
- [x] 2.5 Make `dots why` name the real bundle and package paths. Verify with a golden or CLI test matching the spec scenario "Why shows the real path".
- [x] 2.6 Run `rg 'packages/\{|bundles/\{|join\("packages"\)|join\("bundles"\)' crates/*/src` and confirm the remaining hits are only the walker, override locations and new-item creation.

## 3. Upstream sources

- [x] 3.1 Resolve source paths through `index_tree` in `add.rs::copy_item`, `eject.rs::upstream_definition` and `sources.rs` (`content_item`, `item_path`), and record the real source path in `[origin].path`. Verify with a test: `dots add pkg them:ghostty --copy` from a source that keeps it at `packages/term/ghostty/` copies it, and `[origin].path = "packages/term/ghostty"`.
- [x] 3.2 Make the "name already taken locally" checks in `add.rs` (`:901-912`) look up by name. Verify with a test: copying `fd` when the repo has `packages/cli/fd/` reports the clash.
- [x] 3.3 Verify following a categorized upstream: a followed source with `bundles/desktop/mac.toml` contributes bundle `mac` (integration test with a `dots-testkit` git repo).

## 4. Creating items: --category and the flat default

- [x] 4.1 Add `new_item_path(kind, name, category)` with the default `flat`, plus a validated `--category <path>` on `add` and `eject` (clap value parser). Verify with a CLI test: `--category ../x` exits 64 and names the flag. Update `--help`, the `cli_contract` test and the completion scripts (`dots.bash`, `.zsh`, `.fish`, `.ps1`).
- [x] 4.2 Have `add --copy` write new items to `packages/<category|flat>/<name>/` or `bundles/<category|flat>/<name>.toml`. A copy refreshed by `dots pull` keeps its path. Verify with CLI tests for the default and `--category term`, and with the pull test `copy_pull_keeps_a_copy_moved_into_a_category`.
- [x] 4.3 Have `eject` write to the same destinations. Verify with a CLI test: `dots eject bundle:cli` writes `bundles/flat/cli.toml`.
- [x] 4.4 `dots init` writes no starter package or bundle, so nothing moves. Verify that the init test helper (`init.rs:709-713`) uses `flat/`, and that a fresh `dots init --defaults` takes flat copies and `dots plan` works (`a_fresh_repo_takes_flat_copies_and_plans`).

## 5. Docs

- [x] 5.1 Update README (core concepts: categories, uniqueness, organizing with `git mv`), ARCHITECTURE §2 (layout tree with a category) and §18.3 (overrides stay name-keyed), and `docs/commands.md` (`--category`, the `flat` default). Verify that `make` doc/golden checks pass.
- [x] 5.2 Add a CHANGELOG entry under the next version. Verify that it lists categories, `duplicate-name`, `--category` and the `flat` default.

## 5b. Moves relink quietly

- [x] 5b.1 In `dots-files` link and render observation, treat a symlink whose target equals the ledger record's `link_target` for the same package as `Stale` (update, no backup), not `Conflict`. Verify with `dots-files` tests: a moved package relinks without a backup, and a foreign symlink is still a conflict with a backup.
- [x] 5b.2 Keep a relink-only step out of the services phase's config-changed set. Verify with a test: a package with a running service, moved to a category with unchanged content, gets no restart in `dots plan`.
- [x] 5b.3 Fix the docs that say the plan "should show no change" after a move (README, CHANGELOG) to say it relinks the moved packages' links with no backups. Verify by grepping the docs for "no change".

## 6. Integration

- [x] 6.1 On a copy of a real flat repo (e.g. `~/dotfiles` in a scratch worktree), `git mv` a handful of packages and bundles into categories. Verify that `dots lint` is clean and `dots plan` reports no changes.
- [x] 6.2 Run `cargo test --workspace` and `cargo clippy --workspace -- -D warnings`. Verify both pass.
