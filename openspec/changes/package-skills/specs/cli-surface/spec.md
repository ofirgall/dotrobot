# Spec Delta

## ADDED Requirements

### Requirement: The skill accept command
`dots skill accept [<item>...] [--accept-skills] [--dry-run]` SHALL show held skills of followed sources and ask whether to accept them. `<item>` is a package or `<package>/<skill>`, optionally prefixed with `<alias>:`; without one, every held skill is shown. It SHALL write acceptances to `dots.lock` and place nothing. It extends the `skill` row of the signature table.

#### Scenario: Accept one skill
- **WHEN** `dots skill accept app/fork-msg` runs on a terminal and the user answers `y`
- **THEN** the acceptance is in `dots.lock`, and the output suggests `dots apply`

#### Scenario: No terminal
- **WHEN** it runs without a terminal and without `--accept-skills`, with or without `--yes`
- **THEN** it fails with `skill-not-accepted` and writes nothing

#### Scenario: Denied source
- **WHEN** the skill's source has `skills = "deny"`
- **THEN** it fails naming the policy

### Requirement: The accept-skills flag
`add`, `pull` and `try` SHALL accept `--accept-skills`, which accepts the skills the command shows without asking. It SHALL NOT answer any other question. Their `--json` output SHALL list each skill with its content hash, final frontmatter, files, change and acceptance, so it can be read before passing the flag.

#### Scenario: Read, then accept
- **WHEN** an agent runs `dots add pkg friend/dots:app --dry-run --json`
- **THEN** the output holds the skill's text, frontmatter and hash, and nothing is written

#### Scenario: Flag alone
- **WHEN** `dots add pkg friend/dots:app --accept-skills` runs without a terminal and the source has scripts
- **THEN** it fails with `review-required`
