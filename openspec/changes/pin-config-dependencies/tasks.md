## 1. Model and lint

- [x] 1.1 Add `min_rev` and `pin_on_commit` to `GitProvider` and `Cargo`, and `min_rev`, `pin_on_commit` and `repo` to `Script`, in `crates/dots-model/src/types.rs` (`repo` expands `~`). Verify with a model test that loads a package with each combination.
- [x] 1.2 Lint rules in `schema.rs`: `min_rev` with `rev`, `min_rev` on git/cargo without `branch`, script `min_rev` without `repo`, `pin_on_commit` without `min_rev`, `min_rev` not 7-40 hex. Verify with one test per rule and the "Minimum without a branch" scenario.
- [x] 1.3 Add the keys to the package JSON schema in `schemas/` and verify `dots lint` accepts the dotfiles examples from design.md (Migration Plan) and rejects `min_rev` + `rev`.

## 2. Ancestry

- [x] 2.1 A shared helper (`contains(repo_dir, min_rev, commit)` returning yes/no/diverged/unknown) that fetches `origin` once when `min_rev` is unknown locally, honours the query timeout and `--offline`, and caches per directory and run. Verify with tests against temp repos: ancestor, descendant, diverged, unknown after a failed fetch.
- [x] 2.2 The cargo bare mirror under `<cache>/dots/git-revs/<hash>.git` (create, fetch with `GIT_TERMINAL_PROMPT=0` and `git_fetch_with_cli`). Verify with a test that a second query reuses the mirror without cloning again.

## 3. Satisfaction in plan and apply

- [x] 3.1 git: a `min_rev` miss in `stale_reason` (`built <c> is older than min_rev <m>`), combined with the pull-state label. Verify with plan tests for "Build is behind", "Build is ahead" and "Behind with local changes".
- [x] 3.2 cargo: the commit from the install record checked against `min_rev` in `stale_reason`; the upgrade reinstalls from `branch`. Verify with a provider test using a fixture `.crates2.json` and the mirror.
- [x] 3.3 script: `version` checked against `min_rev` in `repo`; the upgrade runs `upgrade`. Verify with a script provider test whose `version` echoes a temp repo commit.
- [x] 3.4 After any upgrade of a `min_rev` package, re-read the installed commit and fail with `min-rev-not-reached` (naming the reached commit) when it still misses; add the code to `docs/errors.md`. Verify with "Branch tip does not contain the minimum" and the dirty-clone failure.
- [x] 3.5 Unknown state: plan warning naming the package, no step, exit code unchanged. Verify with the "Unknown commit" scenario test.

## 4. dots pin

- [x] 4.1 `dots pin <pkg> <commit>` on a `min_rev` package writes `min_rev` (not `version`), refuses a lower one without `--allow-downgrade`, and `dots pin <pkg>` uses the installed commit; `dots unpin` removes `min_rev`. Verify with the lockfile scenarios "Lowering a minimum needs the flag" and "Raising a minimum by hand".
- [x] 4.2 `--from-build [<pkg>...]`: read the built commit (git receipt, cargo record, script `version`), apply the keep rules (dirty, not on the remote, older, diverged, same) with one line each and exit 0, honour `DOTS_NO_PIN=1`. Verify with the four "Raise the minimum on commit" scenarios.
- [x] 4.3 `--staged`: build the index copy from the index blob with only `min_rev` replaced, write it with `hash-object`/`update-index`, make the same one-line edit in the working tree, skip packages whose staged `min_rev` differs from `HEAD`, and refuse during merge/rebase/cherry-pick. Verify with "Unrelated unstaged edits" and "Hand edit wins" against a temp repo.
- [x] 4.4 CLI signature and `--staged` without `--from-build` as a usage error (exit 64); `--json` output lists `{ name, from, to, kept_reason }` per package and its schema in `schemas/dots-pin.schema.json`. Verify with the cli-surface "Pin from the build" scenario and the schema test.

## 5. Docs and acceptance

- [x] 5.1 `docs/providers.md`: `min_rev` for git, cargo and script (with the rollback note and the "tool needed by `check`" note); `docs/commands.md`: `dots pin --from-build`, the pre-commit line and `DOTS_NO_PIN`. Verify the examples with `dots lint` on a temp repo.
- [ ] 5.2 Acceptance on the author's machines: move `herdr-app`, `kv` and `kv-env` in the dotfiles as in design.md, add the hook line, commit a herdr-app mods change on the Mac and check that `min_rev` moved in the same commit; then on a second machine `git pull && dots apply` and check that herdr-app and kv are rebuilt and that an edited herdr-app clone fails with `min-rev-not-reached` and stays unchanged.
