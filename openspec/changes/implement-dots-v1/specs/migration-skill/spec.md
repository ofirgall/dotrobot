# Spec Delta

## Purpose

Defines the migration path from another dotfiles setup (dotbot, stow, chezmoi-lite, plain symlink scripts, install scripts, a Brewfile). It is an agent skill shipped inside the binary, not a CLI command: the user points their agent at an existing dotfiles directory and the skill converts it into dots packages, bundles and a profile without touching the machine. This capability replaces the former `dotbot-import` capability (`dots import dotbot` and `dots import scan`), which is removed.

## REMOVED Requirements

### Requirement: Import dotbot configs
**Reason**: Parsing one tool's YAML format cannot cover stow, chezmoi-lite, scripts and Brewfiles, and the conversion needs judgement (conditions, directory splits, provider choice). An agent following a skill does it better.
**Migration**: use the `dots-migrate` skill.

### Requirement: Drift is reported, not hidden
**Reason**: Now the skill's requirement "Decisions and open items are logged".
**Migration**: use the `dots-migrate` skill.

### Requirement: Shell steps become unverified scripts
**Reason**: The skill converts shell steps to real providers where one exists and requires a real `check` for any script, so the placeholder-check shape is gone.
**Migration**: use the `dots-migrate` skill.

### Requirement: Scan install lines
**Reason**: Replaced by the skill's mapping tables ("Conversions prefer real providers").
**Migration**: use the `dots-migrate` skill.

### Requirement: Scan recognizes sources and repositories
**Reason**: Replaced by the skill's mapping tables.
**Migration**: use the `dots-migrate` skill.

### Requirement: Scan recognizes downloads, fonts and plugins
**Reason**: Replaced by the skill's mapping tables.
**Migration**: use the `dots-migrate` skill.

### Requirement: Scan recognizes settings, services and accounts
**Reason**: Replaced by the skill's mapping tables.
**Migration**: use the `dots-migrate` skill.

### Requirement: Directory links are split
**Reason**: Now the skill's requirement "Runtime state is not linked".
**Migration**: use the `dots-migrate` skill.

## ADDED Requirements

### Requirement: Migration skill is bundled
The binary SHALL bundle a skill named `dots-migrate` (a `SKILL.md` and reference files), next to the `dots` skill, and `dots skill install` SHALL install it like any bundled skill. There SHALL be no `dots import` command.

#### Scenario: Listed and installed
- **WHEN** `dots skill list` runs, and then `dots skill install dots-migrate --agent claude`
- **THEN** the list shows `dots-migrate`, and `~/.claude/skills/dots-migrate/` holds `SKILL.md` and its `references/` files, identical to the bundled ones

#### Scenario: No import command
- **WHEN** `dots import dotbot install.conf.yaml` runs
- **THEN** it fails as an unknown command

### Requirement: Work happens on a branch in a worktree
The skill SHALL have the agent do all edits on a `migrate-to-dots` branch in a git worktree beside the user's repo, and never in the user's main checkout. It SHALL have the agent verify through a scratch home (`--home`, `--machine-config`) and never run `dots apply`, `upgrade`, `remove`, `restore`, `use` or `try` against the real machine until the user agrees for a named machine.

#### Scenario: First step
- **WHEN** the agent starts a migration of `~/dotfiles`
- **THEN** it creates the worktree `~/dotfiles-dots` on branch `migrate-to-dots` and edits only there

#### Scenario: Verification is read-only
- **WHEN** the agent checks its work
- **THEN** it uses `dots lint`, `dots plan` and `dots status`, and runs no `dots apply` on the real machine

### Requirement: Backups come before every delete or overwrite
The skill SHALL have the agent back up before any delete or overwrite, both in the repo (a tag of the pre-migration state, a copy of untracked files outside the checkout) and in `$HOME` (the list of existing links with their targets, a copy of plain files that dots will take over). It SHALL record the locations and the restore recipe in `MIGRATION.md`.

#### Scenario: Plain file to be taken over
- **WHEN** `~/.gitconfig` is a plain file that a package will own
- **THEN** a copy exists in the backup directory, and `MIGRATION.md` says how to restore it

### Requirement: Conversions prefer real providers
The skill SHALL tell the agent to convert links, installs, shell steps and settings to dots constructs in this order: a real provider (`brew`, `apt`, `winget`, `scoop`, `cargo`, `uv`, `npm`, `mas`, `archive`/`github-release`, `font`, `vscode-ext`, `browser-ext`, `agent-skill`, and the bundled `gh-ext`, `herdr-plugin`, `pi-package`, `hyprpm` and `psmodule` definitions), then file entries, system settings, services and hooks, then manual actions, and a `script` provider last, always with a real `check`. It SHALL include mapping tables from the common patterns (the ones the former scan recognized, plus Brewfile lines, stow trees and marker files) to these constructs. It SHALL use only commands, flags and keys the current dots accepts.

#### Scenario: Cargo install line
- **WHEN** an old script runs `cargo install bottom`
- **THEN** the skill's mapping gives a `bottom` package with `[providers.cargo]` (and `[providers.brew]` where it exists), not a script

#### Scenario: Curl pipe sh
- **WHEN** an old script runs `curl -fsSL https://sh.rustup.rs | sh`
- **THEN** the mapping gives a `script` package with `fetch` and a real `check`

### Requirement: Runtime state is not linked
The skill SHALL tell the agent that when the old setup links a whole app directory and the app also writes runtime files into it, only the config files are linked, the app keeps owning the directory, and the move of the runtime entries is a step of that machine's cutover checklist.

#### Scenario: Directory link split
- **WHEN** the old setup links all of `dotfiles/herdr/` into `~/.config/herdr` and herdr writes sockets and sessions there
- **THEN** the converted package links `config.toml` and the terminfo file individually, and the checklist moves the runtime entries

### Requirement: Secrets are never read or committed
The skill SHALL forbid the agent from opening, copying or committing secrets files (`~/secrets*`, `.env`, private keys, token files, private git includes). It SHALL have the agent record only their names and what references them, and guard the references so a machine without them starts cleanly.

#### Scenario: Secrets file sourced by the shell config
- **WHEN** the old shell config sources `~/secrets.zsh`
- **THEN** `MIGRATION.md` lists the path and the referencing line, the file stays local and untracked, and the source line is guarded with `[[ -f ... ]]`

### Requirement: Decisions and open items are logged
The skill SHALL have the agent keep `MIGRATION.md` at the root of the user's repo, with the decisions and their reasons, the inventory (links, steps, installs), conversions and dropped items, open items (every `TODO(dots-migration)` in the tree has a line), backups with restore recipes, a verification log that says exactly how far each machine was checked, and the cutover checklist. A link that exists only on some platforms SHALL be logged with whether that was intended, never given a condition silently.

#### Scenario: Linux-only link
- **WHEN** `~/.config/hunk` is linked only in the Linux config
- **THEN** `MIGRATION.md` records it as linux-only, and the converted entry carries a `when` that matches, or the open item asks whether it was intended

### Requirement: Per-machine cutover checklist
The skill SHALL end with a per-machine checklist in `MIGRATION.md`: back up the old links, move or remove the old links, point the machine at the new repo, `dots plan`, `dots apply`, verify with `dots status`, `dots todo` and `dots doctor`, and roll back with `dots restore <run-id>` plus the recorded old links. It SHALL NOT run the checklist; the user does, one machine at a time. It SHALL name which shell to use where the platform needs a particular one (a Windows elevated shell cannot follow links a normal session created).

#### Scenario: Checklist content
- **WHEN** the migration is handed over
- **THEN** `MIGRATION.md` section "Cutover checklist" has, for each machine, the steps back up, prepare old links, point at the repo, plan, apply, verify and roll back, with real commands and paths
