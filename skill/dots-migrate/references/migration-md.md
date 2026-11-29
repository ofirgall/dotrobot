# `MIGRATION.md`: the decision log, open items and cutover checklist

Create it at the root of the user's repo, **on the `migrate-to-dots` branch** (in the worktree), in phase 1. Commit it early and after every chunk. It is the hand-off document: someone who has not seen this conversation must be able to read it and finish the migration. Keep it factual: tables, short sentences, no secrets.

Copy the skeleton below and fill it in.

````markdown
# Migrating <repo> to dots

Branch `migrate-to-dots`, worktree `<path>`, cut from `<branch>@<short sha>` on <date>.
Old setup: <dotbot | stow | scripts | ...>, wired in by <files>.
Pre-migration tag: `before-dots` (or the free name chosen, see section 1). Backups: `<path>-backup/` (see section 5).

Status legend: `DONE` converted and planned; `OPEN` needs a decision or work; `DROP` deleted on purpose;
`UNVERIFIED` converted but not planned on its own platform.

## 1. Decisions

Numbered, one line each, with the reason. Include the answers the user gave in phase 1. When nobody could be asked (a sandbox, an unattended run), take the recommended answer and write it as `assumed: <question> -> <answer>, because <reason>`. This is a rule, not a courtesy: an assumption must be visible so the user can overrule it.

1. Scope: <machines and OSes in scope>. Out of scope: <...>. (or `assumed: scope -> all machines, Windows later`)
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
| Old links in `$HOME`, each with its target (`<link> -> <target>` per line) | `<path>-backup/home-links-before.txt` | `while IFS= read -r l; do ln -sfn "${l#* -> }" "${l%% -> *}"; done < <path>-backup/home-links-before.txt`, or run the old `install` from the old checkout |
| Real files dots will replace (copies, `cp -p`) | `<path>-backup/home/<path under $HOME>` | copy back |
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

Do **not** start until the user says so. Repeat one block per machine, using the variant for its OS. Steps 0 to 8 are the same everywhere; the commands differ.

Common to every OS:

- **Step 2 is mandatory.** Before the first real apply, every target dots will manage that is currently a symlink into the old repo (or sits under a symlinked directory, as stow's folding makes) is listed, recorded, and removed. Otherwise dots writes through the link and modifies the old repo's file; this is worst for `inject` targets such as `~/.zshrc`. The list is built from the new plan's `Files` section (the destinations) plus the old link record.
- Hard-coded paths into the old repo (section 3 hits) require the repo at the same path, or fixes first.
- A machine already managed by dots from another repo: do not `rm` its links; `dots use <root>`, compare with `dots diff`, keep the old root for rollback.
- Deployed links will point into `~/.local/state/dots/active/...` (a symlink to the repo in use), not at the repo path. That is expected.

### Machine: <name> (macOS, profile `<profile>`)

- [ ] **0. Prerequisites.** `dots --version`; `git -C <old> status` clean; branch merged or worktree path known: `<path>`.
- [ ] **1. Back up.** Record the old commit (`git -C <old> rev-parse HEAD`). Re-run the link record so it is current:
  re-run the destination loop from phase 2 step 3 of the skill (`[ -L "$p" ]` plus `readlink` over every plan destination; no deep `find "$HOME"`), writing `<path>-backup/home-links-before.txt`,
  and `cp -p` each real file that will be replaced into `<path>-backup/home/`.
- [ ] **2. List, record and remove old links** (before any apply). For every destination in the plan's Files section, and each of its parent directories up to `$HOME`:
  `for p in <dst>...; do while [ "$p" != "$HOME" ] && [ "$p" != / ]; do [ -L "$p" ] && printf '%s -> %s\n' "$p" "$(readlink "$p")"; p=$(dirname "$p"); done; done | sort -u | tee <path>-backup/links-to-remove.txt`
  Read the list with the user. Remove each: `rm "<link>"` (a link, never `rm -r` a directory behind it). `<exact rm commands for this machine>`.
- [ ] **3. Runtime-state moves** (only if section 1 lists a split directory): quit `<app>`, `<exact mv/rm commands>`, start it.
- [ ] **4. Point at the new repo.** `~/.config/dots/machine.toml`: `root = "<path>"`, `profile = "<profile>"`.
- [ ] **5. `dots plan`.** Expected: <n installs, n file changes>. No file should say it replaces a symlink into the old repo. Anything else: stop and ask.
- [ ] **6. `dots apply`** (`--with-sudo` if the plan lists sudo steps, including every `root = true` setting such as `universalaccess`: list them here: `<settings>`; casks with `.pkg` installers ask for the password). Run id: `<run-id>`.
- [ ] **7. Verify.** `dots status` green; `dots todo` only the expected manual actions (grant Accessibility, Input Monitoring and similar in System Settings); `dots doctor`; open <apps>. Commit the first `dots.lock`.
- [ ] **8. Roll back, if needed.** `dots restore <run-id>`; remove the links dots created; re-link from `home-links-before.txt` (recipe in section 5). Installed tools stay.

### Machine: <name> (Linux, profile `<profile>`)

- [ ] **0. Prerequisites.** `dots --version`; old repo clean; `sudo -n true` (or know the password) if the plan has apt steps; `dots facts` shows the right `gui` and `sudo`.
- [ ] **1. Back up.** Same record command as macOS (GNU `find`/`readlink` work as written).
- [ ] **2. List, record and remove old links.** Same loop as macOS. Stow folds directories: also check `~/.config/<app>` itself, not only the files in it. `rm` each link.
- [ ] **3. Runtime-state moves** (split directories): stop the app or user service (`systemctl --user stop <unit>`), move, start.
- [ ] **4. Point at the new repo.** `~/.config/dots/machine.toml`.
- [ ] **5. `dots plan`.** apt steps are sudo steps: a plain apply skips and lists them.
- [ ] **6. `dots apply`, then `dots apply --with-sudo`** for the listed apt and root steps. Never `sudo dots apply`: dots refuses. Run id: `<run-id>`.
- [ ] **7. Verify.** `dots status`, `dots todo` (group and login changes are manual actions needing `logout`), `dots doctor`; open a new login shell so the `env.sh` block is sourced. Commit `dots.lock`.
- [ ] **8. Roll back, if needed.** `dots restore <run-id>`; remove dots' links; re-link from the record.

### Machine: <name> (Windows, profile `<profile>`)

Use one kind of shell for the whole cutover: a **normal, non-elevated** PowerShell, the one that created the old links. An elevated shell cannot follow links a normal session made (`elevated-untrusted-links`). Untested on this machine until the user runs `dots plan` there: say so first.

- [ ] **0. Prerequisites.** `dots --version`; Developer Mode on (or an elevated first run for links); `winget --version`; old repo clean. Run `dots plan` before anything else and read it.
- [ ] **1. Back up.** Record old links with targets:
  `Get-ChildItem $HOME -Recurse -Depth 4 -Force -ErrorAction SilentlyContinue | Where-Object LinkType | ForEach-Object { "{0} -> {1}" -f $_.FullName, ($_.Target -join ";") } | Set-Content <path>-backup\home-links-before.txt`
  and `Copy-Item` each real file that will be replaced into `<path>-backup\home\`.
- [ ] **2. List, record and remove old links** (and junctions) into the old repo that are plan destinations or their parents: `Get-Item <dst> | Select LinkType, Target`. Remove each link itself (`(Get-Item <link>).Delete()`), never the directory it points at.
- [ ] **3. Runtime-state moves**: close the app, `Move-Item`, reopen.
- [ ] **4. Point at the new repo.** `%USERPROFILE%\.config\dots\machine.toml` or the path `dots doctor` prints.
- [ ] **5. `dots plan`** in the same normal shell. Registry entries (`[[registry]]`) and winget ids are listed here.
- [ ] **6. `dots apply`.** Run id: `<run-id>`.
- [ ] **7. Verify.** `dots status`, `dots todo`, `dots doctor` (reports link capability and elevation). Commit `dots.lock`.
- [ ] **8. Roll back, if needed.** `dots restore <run-id>`; remove dots' links; re-create the old ones from the record (`New-Item -ItemType SymbolicLink -Path <link> -Target <target>`).

After every machine has been clean for <a week>: delete the old install scripts and configs, the Brewfile and `install.sh`, on the branch; keep the `before-dots` tag; delete this section.

## 8. Follow-ups outside the repo

Things in other repos or tools that still point at the old layout (a submodule's config, a note in a work repo, a cron job).
````

## Rules for keeping it honest

- Update it in the same commit as the change it describes.
- An item is `DONE` only when `dots plan` showed it correctly. "Converted but only linted" is `UNVERIFIED`.
- Section 7 is written for the user: concrete commands with real paths, not "remove the old links".
- No secrets, no tokens, no contents of private files. Names and paths only.
