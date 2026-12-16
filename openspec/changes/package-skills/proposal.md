# Proposal

## Why

A package with a real installer (`[providers.git]` building an app) cannot also ship agent skills: `agent-skill` is a provider, so it competes with the package's other providers and allows one skill per package. The first user is `herdr-app`, which ships a `/fork-msg` skill.

Making skills easier to ship also makes them easier to inject. A sandbox test of today's build showed that a followed source can place a skill the review never lists. Following sources is still unreleased (v1.2.0), so the consent rule can ship with it.

## What Changes

- **`[[skills]]`**: an additive package section, several per package, placed by the files phase next to whatever installer the package has. `agent-skill` stays for skill-only packages and no longer competes with a real installer.
- **Skills from a followed source are held until accepted.** Acceptance covers the exact content (every file, and the source's declaration with its frontmatter and platform tables) and is recorded by hash in `dots.lock`, so one acceptance serves all your machines. `apply` checks it, not only `add` and `pull`. The rest of the package still installs.
- **`--yes` never accepts a skill.** `--accept-skills` does, and `dots skill accept` accepts held skills later. `skills = "deny"` on an `[[upstream]]` refuses them all.
- **Review gaps closed**: skills declared in platform tables, frontmatter set in `package.toml`, followed `[[files]]` that write into an agent's skills directory, other agent config (`CLAUDE.md`, agent settings, hooks) and Claude plugins are all listed.
- **Frontmatter edits that work or fail, never silently nothing**: `{ remove = true }` deletes a key, list edits understand space-separated strings (`allowed-tools: Bash Read`), edits from several override scopes all apply, and removing something that is not there is an error.
- **Per-skill overrides and patches**: `[skills.<name>]` in an override, and patches under `overrides/packages/<pkg>/skills/<name>/`.

Skills in your own repo need no acceptance.

## Capabilities

### New Capabilities
- `skill-consent`: how skills and other agent instructions from a followed or copied source are shown, accepted, held, denied and re-checked.

### Modified Capabilities
- `agent-skill-packages`: the `[[skills]]` section, its names, overrides and patches; complete frontmatter edits.
- `lockfile`: a `[[skill]]` entry kind holding acceptances.
- `cli-surface`: `dots skill accept` and the `--accept-skills` flag.
- `repo-schema`: `[[skills]]` in the package schema, `skills` on `[[upstream]]`.
- `package-resolution`: placed-only packages have nothing to install, and `agent-skill` is never chosen over an installer.

## Impact

- **Code**: `dots-model` (schema, merge keys), `dots-resolve` (provider selection), `dots-files` (frontmatter edits), `dots-lock` (new row), `dots-review` (new kinds), `dots-cli` (`agent_skill`, `files_phase`, `add`, `pull`, `eject`, `try`, `skill_cmd`, `status`, `verify`).
- **JSON**: additive fields in `add`, `pull`, `plan`, `apply`, `status` and `skill`, plus their schemas.
- **Dependencies between changes**: builds on `add-sharing` (implemented, not archived). The dotfiles change `herdr-app-fork-chats` waits for `[[skills]]`.
- **Out of scope**: sandboxing scripts (an accepted install script or hook can still write a skill itself), skills whose source is an app's git checkout, and gating skills bundled inside a Claude plugin one by one.
