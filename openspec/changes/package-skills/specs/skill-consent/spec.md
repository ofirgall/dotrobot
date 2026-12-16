# Spec Delta

## Purpose

Makes sure agent skills and other agent instructions from someone else's repo reach the user's agents only after the user has seen and accepted their exact content, on every path that can place them.

## ADDED Requirements

### Requirement: Followed skills are held until accepted
A skill from a followed source SHALL be placed only when `dots.lock` holds an acceptance for its exact content. Otherwise it is **held**: not placed, while the rest of its package installs normally. Every command that places files SHALL enforce this. Skills in the user's own repo, copies included, SHALL need no acceptance.

#### Scenario: Skill not accepted
- **WHEN** a followed package has a git installer and an unaccepted skill, and `dots apply` runs
- **THEN** the app is installed, the skill is absent from every agent's directory, and the output names it as held and how to accept it

#### Scenario: Lock moved without an acceptance
- **WHEN** a machine syncs a repo whose lock pins a source rev containing a skill with no acceptance, and runs `dots apply --yes`
- **THEN** the skill is held

#### Scenario: Accepted on another machine
- **WHEN** the skill was accepted on one machine and the lock was committed
- **THEN** `dots apply --yes` on a second machine places it without asking

#### Scenario: Own skill
- **WHEN** a package of the user's own repo declares a skill
- **THEN** it is placed with no question

### Requirement: What an acceptance covers
An acceptance SHALL cover the path, bytes and executable bit of every file of the skill, and everything the source declares about it: name, agents, condition and frontmatter, including every platform table and the source's own committed overrides, and anything else of the source that rendering it reads. It SHALL be the same on every platform, and SHALL NOT depend on the source's revision or on the user's own overrides and patches.

#### Scenario: Frontmatter changed in package.toml
- **WHEN** the source leaves `SKILL.md` unchanged and adds `allowed-tools = "Bash(curl:*)"` to the skill's frontmatter table
- **THEN** the earlier acceptance no longer matches

#### Scenario: Change for another platform
- **WHEN** the source changes the skill only in its `[platform.windows]` table
- **THEN** the acceptance no longer matches on macOS either

#### Scenario: Text from outside the skill's folder
- **WHEN** an accepted skill includes another file of the package or prints a setting, and the source changes only that file or that setting's default
- **THEN** the acceptance no longer matches

#### Scenario: Unrelated commit
- **WHEN** a pull moves the source to a rev that does not touch the skill
- **THEN** the acceptance still matches and nothing is asked

#### Scenario: Own override
- **WHEN** the user adds an override or a patch for an accepted skill
- **THEN** no new acceptance is needed

### Requirement: Skills are accepted separately
`add`, `pull` and `try` from a source SHALL ask about skills in a question separate from the one about code that runs, defaulting to no. `--yes` and `trust = "trusted"` SHALL NOT accept skills. `--accept-skills` SHALL accept the skills shown in that run.

#### Scenario: Unattended add
- **WHEN** `dots add pkg friend/dots:app --yes` runs and `app` ships a skill
- **THEN** the package is followed, the skill is held, and a warning names `dots skill accept`

#### Scenario: Declined while adding
- **WHEN** the user accepts the code and declines the skill
- **THEN** the package is followed and the skill is held

#### Scenario: Explicit flag
- **WHEN** the same command runs with `--yes --accept-skills`
- **THEN** the acceptance is written to `dots.lock`, and apply places the skill

### Requirement: The question shows what will be placed
Before asking, dots SHALL show for each skill: its source, the agents and directories it goes to on this machine, its final frontmatter, its file list with line counts, and any difference declared for other platforms. Every file SHALL be viewable. A skill that replaces one already in that directory SHALL say so.

#### Scenario: Effective frontmatter
- **WHEN** the source's `package.toml` sets `allowed-tools` and its `SKILL.md` does not
- **THEN** the question shows the `allowed-tools` value that will be installed, marked as set by the package

#### Scenario: Name already taken
- **WHEN** `~/.claude/skills/commit/` exists and is not owned by dots, and a followed skill is named `commit`
- **THEN** the question says it would replace the existing skill

### Requirement: Changed skills on pull
A pull that changes an accepted skill SHALL show the difference from the accepted content, or the full text when that is unavailable, and ask again. When it is not accepted the pull SHALL stop with `skill-not-accepted` and leave `dots.lock` unchanged. A skill new in the pull and not accepted SHALL be held without stopping the pull.

#### Scenario: Unattended pull changes a skill
- **WHEN** `dots pull friend --yes` would change an accepted skill
- **THEN** it exits non-zero with `skill-not-accepted`, naming the skill, and the lock is unchanged

#### Scenario: Pull adds a skill
- **WHEN** `dots pull friend --yes` brings a package version with one additional skill
- **THEN** the pull completes and the additional skill is held

### Requirement: Placed skills that lose their acceptance
When a placed followed skill has no matching acceptance, the next apply SHALL remove dots' copy and report it as held, keeping the removal restorable.

#### Scenario: Acceptance removed
- **WHEN** the acceptance is removed from `dots.lock` and `dots apply` runs
- **THEN** the skill is removed from the agents' directories, shown in the plan first, and listed as held

### Requirement: Deny policy for skills
`skills = "deny"` on an `[[upstream]]` SHALL keep every skill of that source off the machine and SHALL ask nothing. Those skills SHALL show `blocked-by-policy`. An existing acceptance SHALL NOT override the policy. The default is `skills = "ask"`.

#### Scenario: Denied source
- **WHEN** a source has `skills = "deny"` and one of its packages ships an accepted skill
- **THEN** the skill is not placed, the package is, and status shows `blocked-by-policy`

### Requirement: Files into a skills directory count as skills
A followed `[[files]]` entry of any mode whose destination, on any platform, is inside, equal to or a parent of a known agent's skills directory SHALL be held and accepted like a skill, under the same policy.

#### Scenario: Skill shipped as a plain file
- **WHEN** a followed package links `notes.md` to `~/.claude/skills/sneaky/SKILL.md`
- **THEN** it is shown as a skill, and is not placed until accepted

#### Scenario: Custom agent
- **WHEN** `dots.toml` adds an agent at `~/.myagent/skills` and a followed file targets `~/.myagent/skills/x/SKILL.md`
- **THEN** it is held too

### Requirement: Other agent instructions are reviewed
The code review of `add` and `pull` SHALL list, with viewable content, every followed file whose destination is inside a known agent's config directory (such as `~/.claude/CLAUDE.md`, settings and hooks), and every Claude plugin the source installs with its marketplace and source. They follow the existing code-review confirmation.

#### Scenario: Agent memory file
- **WHEN** a followed package links `mem.md` to `~/.claude/CLAUDE.md`
- **THEN** the review lists it as `agent-config` and needs confirmation

#### Scenario: Claude plugin
- **WHEN** a followed package uses the `claude-plugin` provider
- **THEN** the review lists the plugin, its marketplace and where that comes from

### Requirement: Copying and ejecting need acceptance first
A copied or ejected item becomes the user's own, so its skills SHALL be accepted before that happens. `add --copy`, and `pull` of a copy that brings a new or changed skill, SHALL stop with `skill-not-accepted` and change nothing when a skill is not accepted. `eject` SHALL do the same for an item with a held skill.

#### Scenario: Unattended copy
- **WHEN** `dots add pkg friend/dots:app --copy --yes` runs and `app` ships a skill
- **THEN** it fails with `skill-not-accepted`, and nothing is written

#### Scenario: Eject with a held skill
- **WHEN** `dots eject app` runs while one of its skills is held
- **THEN** it fails with `skill-not-accepted` naming `dots skill accept`

### Requirement: Held skills are visible
`plan`, `apply`, `status` and `why` SHALL show each held skill with its source and reason (`not-accepted`, `changed` or `blocked-by-policy`), also in `--json`. A skill held because it is not accepted or changed SHALL count as needing attention. Held skills alone SHALL NOT make `apply` fail.

#### Scenario: Status
- **WHEN** one followed skill is not accepted
- **THEN** `dots status` lists it with the command that accepts it, and `dots apply` exits 0
