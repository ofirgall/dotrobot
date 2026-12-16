# Spec Delta

## ADDED Requirements

### Requirement: The skills section
A package SHALL accept any number of `[[skills]]` entries next to any provider, files or other section. Each entry accepts `name` (required), `src` (default `skills/<name>`), `agents`, `when` and `frontmatter`, with the meanings they have for `agent-skill`. Each skill SHALL be placed at `<agent skills dir>/<name>/` with the ownership, backup, integrity and removal rules of `agent-skill` files.

#### Scenario: Installer and skill in one package
- **WHEN** a package has `[providers.git]` and one `[[skills]]` entry named `fork-msg`
- **THEN** apply builds the app through git and places `fork-msg` for every agent found

#### Scenario: Several skills
- **WHEN** a package has two `[[skills]]` entries, one with `agents = ["claude"]`
- **THEN** both are placed, that one only for Claude

#### Scenario: Skill dropped from the package
- **WHEN** a `[[skills]]` entry is deleted and `dots apply` runs
- **THEN** that skill's files are removed and the app stays installed

#### Scenario: Both forms
- **WHEN** a package has `[providers.agent-skill]` and `[[skills]]` entries with other names
- **THEN** all of them are placed

### Requirement: Skill names and sources are confined
A skill name, from `[[skills]]` or `agent-skill`, SHALL be one path component, not `.` or `..`. `src` SHALL stay inside the package directory and contain a `SKILL.md`. Two entries of one package with the same name SHALL be a lint error.

#### Scenario: Name with a path
- **WHEN** a skill has `name = "../../hooks/x"`
- **THEN** loading fails naming the key, and nothing is written

### Requirement: One owner per skill directory
Two active packages SHALL NOT place a skill of the same name for the same agent. Apply SHALL report an error naming both packages and SHALL place neither.

#### Scenario: Same name twice
- **WHEN** packages `a` and `b` both ship a skill `commit` for Claude
- **THEN** the plan fails for that skill with an error naming `a` and `b`

### Requirement: Skills are overridable by name
Overrides and platform tables SHALL address a skill as `[skills.<name>]`, change any of its keys, add a skill, or drop one with `remove = true`. An override of a skill that does not exist SHALL be reported as `stale-override`. `name` SHALL NOT be changeable.

#### Scenario: Change one skill
- **WHEN** an override has `[skills.fork-msg.frontmatter] disable-model-invocation = true`
- **THEN** only `fork-msg` changes

#### Scenario: Drop one skill
- **WHEN** an override has `[skills.fork-msg] remove = true`
- **THEN** the package installs without that skill

### Requirement: Patches per skill
A patch for a file of a `[[skills]]` entry SHALL be read from `packages/<pkg>/skills/<name>/<file>.patch` under each override scope. Patches of an `agent-skill` package SHALL keep their current location.

#### Scenario: Two skills with a SKILL.md
- **WHEN** a package has skills `a` and `b`, and only `overrides/packages/p/skills/a/SKILL.md.patch` exists
- **THEN** `a` is patched and `b` is unchanged

### Requirement: Frontmatter keys can be deleted
`<key> = { remove = true }` in a frontmatter table SHALL delete that key from the installed frontmatter, at any depth.

#### Scenario: Delete a key
- **WHEN** `SKILL.md` has `model: opus` and an override sets `model = { remove = true }`
- **THEN** the installed frontmatter has no `model` key, and the others are unchanged

### Requirement: List edits work on string lists
`add`, `remove` and `prepend` SHALL edit YAML lists, comma-separated strings and space-separated strings, and write the value back in the same form. Separators inside parentheses SHALL NOT split an item.

#### Scenario: Space-separated tools
- **WHEN** `SKILL.md` has `allowed-tools: Bash(git add:*) Bash Read` and an override removes `Bash`
- **THEN** the installed value is `Bash(git add:*) Read`

### Requirement: Frontmatter edits from several scopes combine
When several layers edit the same frontmatter list, each edit SHALL apply in scope order, on the result of the one before.

#### Scenario: Repo and machine overrides
- **WHEN** the repo override removes `Bash` and the machine override removes `Write`
- **THEN** neither is in the installed frontmatter

### Requirement: Frontmatter edits never silently do nothing
Removing a key or a list item that is not in the frontmatter SHALL be a `stale-override` error naming the layer, the key and the item. That skill SHALL NOT be changed on disk, and a pull that causes it SHALL stop.

#### Scenario: Tool renamed upstream
- **WHEN** an override removes `Bash`, and a pull changes the list to `Bash(git:*) Read`
- **THEN** the pull stops with `stale-override` naming `Bash`, and the lock is unchanged

## MODIFIED Requirements

### Requirement: Skills are reviewed and integrity-enforced
New or changed skills SHALL be listed in every `add` and `pull` review, next to scripts, and SHALL be accepted as the `skill-consent` capability states. Skill files SHALL default to `integrity = "enforce"`.

#### Scenario: Skill edited on disk
- **WHEN** an installed skill file is edited outside dots
- **THEN** status shows `tampered`, and the next apply restores it

#### Scenario: Skill declared in a platform table
- **WHEN** a followed package declares a skill only under `[platform.macos]`
- **THEN** it is listed in the review on every platform
