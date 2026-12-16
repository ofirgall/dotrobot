# Tasks

## 1. Frontmatter edits

- [x] 1.1 In `dots-files/src/frontmatter.rs`, make `{ remove = true }` delete a key at any depth and make list edits handle space-separated strings; verify with unit tests for `Bash(git add:*) Bash Read`, comma strings, YAML lists and nested keys
- [x] 1.2 In `dots-model/src/merge.rs`, accumulate frontmatter edits per layer with provenance instead of merging them; verify with a test where repo and machine overrides each remove a different tool
- [x] 1.3 Report removals that match nothing as `stale-override` with layer, key and item, leaving the file untouched; verify in `crates/dots-cli/tests/agent_skill.rs`, and in `tests/pull.rs` that a pull causing it stops with the lock unchanged
- [x] 1.4 Document the frontmatter edits in `ARCHITECTURE.md` 5.2.2 and the changelog; verify the documented override works as written in a sandbox repo

## 2. The `[[skills]]` section

- [x] 2.1 Add `SkillEntry`, the schema and the keyed merge by `name` (overrides, platform tables, `remove = true`, stale override), and refuse names that are not one path component for both forms; verify with `dots-model` tests, including `name = "../../hooks/x"` and a duplicate name
- [x] 2.2 Generalise `skill_files` to loop over `[[skills]]` plus `agent-skill`, with patches at `packages/<pkg>/skills/<name>/`; verify with tests for two skills, per-skill agents, `when`, a patch on one of them, and removal of one entry
- [x] 2.3 In `dots-resolve/src/pass.rs`, treat a skills-only package as nothing to install and drop `agent-skill` from candidates when another provider exists; verify with resolver tests for both scenarios
- [x] 2.4 Report two packages placing the same skill for the same agent as an error that places neither; verify with a test naming both packages
- [x] 2.5 Add the lint warning for `agent-skill` next to another provider; verify in `tests/why_lint.rs`
- [x] 2.6 Document `[[skills]]` in `ARCHITECTURE.md`, `README.md` and the `dots-migrate` skill references; verify `dots lint` passes on a repo made from the documented example

## 3. Skill units, acceptance and the gate

- [x] 3.1 Add `[[skill]]` rows to `dots-lock` (parse, sorted render, removal with the item or source, `--fix` keeping neither side of a conflict); verify with round-trip, `upgrade` and `fix` tests
- [x] 3.2 Add `skill_units.rs`: units, agent locations (D6) and the canonical hash (D2); verify that the hash changes with a file, an exec bit, package frontmatter and another platform's table, and not with an unrelated commit, the user's override or the platform it runs on
- [x] 3.3 Add `skills = "ask" | "deny"` to `[[upstream]]` and `Policy`; verify an unknown value is `upstream-policy-invalid`
- [x] 3.4 Gate followed units in `RepoFiles::resolved_files` and return the held ones with a reason; verify that an unaccepted skill is held while its package installs, that an accepted one is placed by a second machine with `apply --yes`, that a lost acceptance removes the copy, that `deny` wins over an acceptance, and that own-repo skills are unaffected
- [x] 3.5 Show held skills in `plan`, `apply`, `status` and `why`, text and `--json`, with updated `schemas/` and compat baseline; verify with `json_contract` and `status_inventory` tests, and that apply exits 0
- [x] 3.6 Document held skills, the lock row and the `skills` policy in `docs/commands.md`, `docs/compatibility.md` and `docs/errors.md` (`skill-not-accepted`); verify the generated-docs test passes

## 4. Asking for acceptance

- [x] 4.1 Build the skills question (source, agents, final frontmatter, files, other platforms, replaced skill, viewer, diff from the accepted text) on the candidate's units, and the `skills[]` JSON; verify with rendering tests and a `--dry-run --json` test
- [x] 4.2 Wire it into `add` (follow and `--copy`) and `try` with `--accept-skills`; verify that `--yes` and `trust = "trusted"` hold the skill, that `--copy --yes` fails writing nothing, and that the flag alone does not answer the code review
- [x] 4.3 Wire it into `pull`, followed and copied; verify that a changed skill under `--yes` stops with the lock unchanged, a new one is held, and an untouched one asks nothing
- [x] 4.4 Refuse `eject` with a held skill and record acceptances on `uneject`; verify in `tests/eject.rs`
- [x] 4.5 Add `dots skill accept` with completions and schema; verify accept, no terminal, `--yes` alone, a denied source and `--dry-run`
- [x] 4.6 Document the flow and flags in `docs/commands.md` and the changelog, including that an accepted script can still write a skill; verify the `cli_contract` and `readme` tests pass

## 5. Review gaps

- [x] 5.1 Replace raw-tree skill collection in `dots-review` with the units, and add the `agent-config` and `plugin` kinds; verify with `dots-review` tests for `~/.claude/CLAUDE.md`, a hook, and a `claude-plugin` package
- [x] 5.2 Update the review table in `docs/commands.md` with the new kinds; verify every `CodeKind` word appears in the table with a test

## 6. Integration

- [x] 6.1 Add an end-to-end hostile-source test: a platform-table skill, package frontmatter, a plain file into a skills directory, `CLAUDE.md` and a custom agent; verify that `add --yes` then `apply --yes` places no skill on either of two machines, and that everything under an agent directory belongs to an accepted unit or a reviewed item
- [x] 6.2 Run the full test suite and clippy for the workspace; verify both pass
- [x] 6.3 Place a `fork-msg`-shaped skill from a package with `[providers.git]` in a sandbox home with the built binary; verify the app builds, the skill lands for each agent, and an override changes its frontmatter

## Workflow follow-up

- Archive `add-sharing` before this change: the review requirements build on it.
- Switch `herdr-app` in the dotfiles repo from its temporary `[[files]]` link to `[[skills]]`.
