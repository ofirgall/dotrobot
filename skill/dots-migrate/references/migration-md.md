# `MIGRATION.md`: the decision log, open items and cutover checklist

Create it at the root of the user's repo, **on the `migrate-to-dots` branch** (in the worktree), in phase 1. Commit it early and after every chunk. It is the hand-off document: someone who has not seen this conversation must be able to read it and finish the migration. Keep it factual: tables, short sentences, no secrets.

Copy the skeleton below and fill it in.

````markdown
# Migrating <repo> to dots

Branch `migrate-to-dots`, worktree `<path>`, cut from `<branch>@<short sha>` on <date>.
Old setup: <dotbot | stow | scripts | ...>, wired in by <files>.
Pre-migration tag: `before-dots`. Backups: `<path>-backup/` (see section 5).

Status legend: `DONE` converted and planned; `OPEN` needs a decision or work; `DROP` deleted on purpose;
`UNVERIFIED` converted but not planned on its own platform.

## 1. Decisions

Numbered, one line each, with the reason. Include the answers the user gave in phase 1.

1. Scope: <machines and OSes in scope>. Out of scope: <...>.
2. Submodules: <kept inside their package dirs / replaced>.
3. Undeclared software found on this machine: <adopted into bundle X / left out>.
4. Machine identity: marker file `<...>` became tag `<...>`; `<...>` became fact `<...>`.
5. Provider priority: <per platform>, because <...>.
6. Directory links split: `<dir>` (the app writes <what> there).
7. Not touched on purpose: <secrets files by name, work-managed files>.

## 2. Inventory

### 2.1 Links

| Old source | Destination | Condition in the old setup | Becomes | Status |
|------------|-------------|----------------------------|---------|--------|
| `zsh/zshrc` | `~/.zshrc` | all | `zsh` package, `inject` | DONE |

### 2.2 Shell steps and installs

| Source (file:line) | What it did | OS | Becomes | Status |
|--------------------|-------------|----|---------|--------|
| `install_scripts/rust.sh:3` | `cargo install fd-find` | all | `fd`, brew + cargo | DONE |

### 2.3 Installed but not declared

| Item | Where seen | Decision |
|------|------------|----------|

### 2.4 Machines

| Machine | OS | How the old setup identified it | Profile | Tags | Planned on it? |
|---------|----|---------------------------------|---------|------|----------------|

## 3. Conversions and rewrites

Anything beyond a one-to-one move: path rewrites (old path, new path, file), dropped steps with the
reason, files split or merged, a link whose condition was made explicit.

| Change | Old | New | Why |
|--------|-----|-----|-----|

## 4. Open items

One line each. Every `TODO(dots-migration)` in the tree has a line here.
Find them with `grep -rn 'TODO(dots-migration)' .`.

| # | Item | Where | Why it is open | Needs |
|---|------|-------|----------------|-------|
| 1 | A check for `<pkg>` could not be written | `packages/<pkg>` | no cheap end-state test | decision |

Secrets and sensitive files found (names only, never contents):

| Path | Referenced by | Handling |
|------|---------------|----------|
| `~/secrets.zsh` | `zsh/env.zsh:95` | stays local; reference guarded with `[[ -f ]]` |

## 5. Backups and restore

| What | Where | How to restore |
|------|-------|----------------|
| Old repo state | tag `before-dots`, branch `<old branch>` | `git switch <old branch>` |
| Untracked files used by the old setup | `<path>-backup/` | copy back |
| Old links in `$HOME` | `<path>-backup/home-links-before.txt` | `ln -sfn <target> <path>` for each line, or run the old `install` from the old checkout |
| Plain files dots will take over | `<path>-backup/home/` | copy back |
| Files dots replaces at apply time | `backup/<run-id>/` in dots' state directory | `dots restore <run-id>` |

## 6. Verification log

What was checked, how, and the result. Be exact about the level: linted / planned on a scratch home /
planned on the real machine (read-only) / applied in a throwaway container.

| Date | Check | Machine or profile | Result |
|------|-------|--------------------|--------|
| | `dots lint` | | |
| | `dots plan` (scratch home) | | |
| | `dots plan` (real machine, read-only) | | files to back up: <n>; installs: <n> |

Read-only plan on the real machine, summarized: <installs, file changes, conflicts to be backed up, manual actions>.

## 7. Cutover checklist (per machine, run by the user, one machine at a time)

Do **not** start until the user says so. Repeat this block for each machine. A step that needs a
different shell (Windows) says so.

### Machine: <name> (<OS>, profile `<profile>`)

- [ ] **0. Prerequisites.** `dots` installed (`dots --version`). Old repo is clean (`git -C <old> status`). The branch is merged or the worktree path is known: `<path>`.
- [ ] **1. Back up.** `<path>-backup/home-links-before.txt` exists and is current. Note the old commit: `git -C <old> rev-parse HEAD`.
- [ ] **2. Prepare the old links.** Remove or leave them (dots backs up what is in its way). For a quiet apply: `<exact rm commands for this machine's old links>`.
- [ ] **3. Runtime-state moves** (only if section 1 lists a split directory): stop `<app>`, then `<exact mv/rm commands>`, then start it.
- [ ] **4. Point the machine at the new repo.** `~/.config/dots/machine.toml` with `root = "<path>"` and `profile = "<profile>"`.
- [ ] **5. `dots plan`.** Read it. Expected: <n installs, n file changes>. Anything else: stop and ask.
- [ ] **6. `dots apply`** (add `--with-sudo` if the plan lists sudo steps). Note the run id: `<run-id>`.
- [ ] **7. Verify.** `dots status` is green; `dots todo` lists only the expected manual actions; `dots doctor` is clean; <apps to open>. Commit the first `dots.lock`.
- [ ] **8. Roll back, if needed.** `dots restore <run-id>`; remove the links dots created; re-link the old setup from `home-links-before.txt` (or run the old `install` from the old checkout). Installed tools stay installed; that is harmless.

After every machine has been clean for <a week>: delete the old install scripts and configs on the branch, keep the `before-dots` tag, delete this section.

## 8. Follow-ups outside the repo

Things in other repos or tools that still point at the old layout (a submodule's config, a note in a work repo, a cron job).
````

## Rules for keeping it honest

- Update it in the same commit as the change it describes.
- An item is `DONE` only when `dots plan` showed it correctly. "Converted but only linted" is `UNVERIFIED`.
- Section 7 is written for the user: concrete commands with real paths, not "remove the old links".
- No secrets, no tokens, no contents of private files. Names and paths only.
