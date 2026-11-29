---
name: dots-migrate
description: Migrate an existing dotfiles directory (dotbot, stow, chezmoi-lite, plain symlink scripts, install.sh, Brewfile, ...) to a `dots` repo. Works on a `migrate-to-dots` branch in a git worktree, backs up before every delete or overwrite, converts links, shell steps and installs into dots packages, bundles and a profile, keeps a decision log in MIGRATION.md, verifies with `dots plan` and `dots status` only, and ends with a per-machine cutover checklist. Use when the user points you at their old dotfiles and wants them on dots.
---

# dots-migrate: move an existing dotfiles repo onto dots

You are converting the user's current dotfiles setup into a `dots` repo, **without changing the machine**. Everything happens in a git worktree on a branch. The machine only changes later, at the cutover, when the user says so, one machine at a time.

Read the `dots` skill first if you have it: it explains packages, bundles, providers, facts and tags. This skill is the workflow. The reference files hold the details:

| File | Read it when |
|------|--------------|
| `references/mapping.md` | You are converting a link, a shell step, an install line, a Brewfile line or a setting. |
| `references/templates.md` | You are writing a `package.toml`, a bundle, `dots.toml`, a profile or a manual action. Copy, then adapt. |
| `references/pitfalls.md` | Before phase 3, and whenever something looks sensitive or platform-specific. Also for the "lint is green but wrong" checks of phase 6. |
| `references/migration-md.md` | Creating `MIGRATION.md` (phase 1) and the cutover checklists (phase 7). |

## Hard rules (never break these)

1. **Do not touch the user's main checkout.** No edits, commits, checkouts or stashes there. The only allowed exception is git refs, created in phase 0 and announced to the user first: one tag (`before-dots`), then one worktree registration plus its branch (`migrate-to-dots`). All edits and commits happen in the worktree.
2. **Never run `dots apply`** (or `upgrade`, `remove`, `restore`, `use`, `try`, `init`) against the real home, and never write to the real machine in any other way (`rm`, `mv`, `ln` in `$HOME`), until the user explicitly agrees, in this conversation, for a named machine. **Reading is fine**, including reading the real `$HOME` for the inventory. Rehearsal applies happen only in a scratch home and only with `--files-only` (phase 6).
3. **Back up before every delete or overwrite** (phase 2). A deletion in the worktree is a `git rm` or `git mv`, so git is the backup. Anything outside git is copied into the backup directory first.
4. **Never read or commit secrets.** Do not open `~/secrets*`, `.env` files, private git includes such as `~/.git_work`, private ssh keys, `~/.aws`, `~/.netrc`, token files or credential stores. Record that they exist (name, and who sources them), never their contents. See `references/pitfalls.md`.
5. **Do not invent.** Use only commands, flags and `package.toml` keys you have confirmed with `dots --help`, `dots <cmd> --help`, `dots lint` or the references. Parsing is strict: an unknown key is an error. When lint rejects a key, fix the file; do not guess again.
6. **Decide small things yourself, ask about big ones, and log everything.** Ask only in phase 1, step 7. If nobody can answer (a sandbox, an unattended run), take your recommended answer and log it in `MIGRATION.md` section 1 as `assumed: <question> -> <answer>`. Never stall, never present an assumption as a user decision.

## Phase 0: prepare

1. Ask for the path of the dotfiles directory (`$OLD`). Confirm it is a git repo (`git -C "$OLD" status`). If not, tell the user and offer `git init` plus an initial commit of everything that is not a secret, or stop.
2. Check tools: `dots --version`, `git --version`, `dots facts` (OS, arch, distro, sudo, gui), `dots doctor`. Note problems; do not fix the machine.
3. The user must have no uncommitted work in `$OLD`. If they do, ask them to commit or stash it.
4. **Tell the user** you will create two refs in `$OLD` and nothing else. Then, in this order:
   ```
   git -C "$OLD" tag before-dots            # the pre-migration commit; never delete it
   git -C "$OLD" worktree add "$OLD-dots" -b migrate-to-dots
   ```
   If the worktree or branch name exists, ask: resume it, or pick another name. If the tag name `before-dots` is already in use (a pre-existing tag), do not move it: pick a free name (`before-dots-2`, or `before-dots-<date>`), use it everywhere below and in the checklists, and record it in `MIGRATION.md` section 1. From now on `$NEW` is `$OLD-dots`.
5. Scratch area and a shell function (a function, not a string with flags: zsh does not word-split a `$D` variable):
   ```
   SCRATCH=$(mktemp -d)
   d() { dots --home "$SCRATCH/home" --machine-config "$SCRATCH/machine.toml" "$@"; }
   ```
   Every dots command below is `d <cmd>` unless a phase says otherwise. Write `$SCRATCH/machine.toml` from `references/templates.md` with `root = "<$NEW>"`.

   `--home` redirects files, state and the ledger. It does **not** hide the machine: `plan` and `status` still read the real brew, apt, cargo, npm, `defaults` and `PATH`. That is read-only and safe, but the results describe the real machine (installs look as they truly are; files look missing because the scratch home is empty).

## Phase 1: inventory (read-only)

Goal: a complete picture of what the old setup does **before** writing any dots file. Create `$NEW/MIGRATION.md` from `references/migration-md.md`, fill sections 1 to 3 as you go, commit early.

1. **Detect the tool(s).** In `$OLD` look for: `install.conf.yaml`/`*.conf.yaml` and an `install` script (dotbot); one directory per package mirroring `$HOME`, `.stow-local-ignore` (stow); `.chezmoiignore`, `dot_*` (chezmoi-lite); `Brewfile`, `install.sh`, `setup.sh`, `bootstrap`, `Makefile`, `link.sh`, `ln -s` scripts; `.gitmodules`; CI workflows; a `Dockerfile`. Several can be mixed. List what you found and where it is wired in.
2. **Links.** Every link: source, destination, which file creates it, the condition (OS, hostname, marker file, an `if`). Table in `MIGRATION.md` section 2.1. Dotbot: read every `*.conf.yaml` (`link:`, `create:`, `shell:`, `clean:`, `if:`). Stow: every top-level directory is a package. Scripts: grep `ln -s`, `ln -sf`, `cp`, `mkdir`.
3. **Shell steps and installs.** Every command that installs or configures something (`brew`, `apt`, `cargo`, `pip`/`uv`, `npm -g`, `go install`, `curl | sh`, release downloads, `git clone`, editor extensions, `gh extension install`, `defaults write`, `reg add`, `systemctl`, `chsh`, `tic`, Brewfile lines). One row each: command, file:line, OS, and the dots construct it becomes (filled in phase 4).
4. **Declared versus present.** `dots bins --unmanaged`, `brew leaves`, `brew list --cask`, `cargo install --list`, `uv tool list`, `npm ls -g --depth=0`, `code --list-extensions`. Installed but undeclared is a decision: adopt or leave out. Log which.
5. **Machines.** Which machines use this repo and how the old setup told them apart (marker files, hostnames, branches, separate YAMLs). They become tags, facts and profiles.
6. **Things that are not config.** Secrets files, untracked per-machine files, runtime state inside linked directories, hardcoded paths into the old repo (grep recipe in `references/pitfalls.md` section 2), generated config files, cron jobs, login items, manual steps in a README.
7. **Ask the user once, in one message**, with your recommendation for each (or log `assumed:` per rule 6):
   - Which machines and OSes are in scope? (All; leave Windows for later if you cannot test it.)
   - Submodules: keep or replace? (Keep, inside their package directory.)
   - Adopt installed-but-undeclared software? (CLI tools yes, one-off GUI apps no.)
   - Anything you must not touch? (Secrets, work-managed files.)

Commit: `inventory: links, steps, machines`.

## Phase 2: backups

Before changing or deleting anything. Record every location in `MIGRATION.md` section 5. Backups go in `"$OLD-backup/"`, outside both checkouts.

1. The `before-dots` tag exists (phase 0). Old layout also stays on the main branch, untouched.
2. **Untracked and ignored files the old setup used** (`git -C "$OLD" status --ignored`): copy to `"$OLD-backup/"`, keeping paths. Skip secrets: names only.
3. **Links in `$HOME`: record each link and its target**, not just that it exists. Do not `find "$HOME"` deeply: on a real home it is far too slow. Take every destination from the inventory (section 2.1) and test it, then add a shallow scan:
   ```
   mkdir -p "$OLD-backup"
   : > "$OLD-backup/home-links-before.txt"
   for p in <every inventory destination, one per word, absolute>; do
     [ -L "$p" ] && printf '%s -> %s\n' "$p" "$(readlink "$p")" >> "$OLD-backup/home-links-before.txt"
   done
   find "$HOME" "$HOME/.config" -maxdepth 2 -type l -exec sh -c 'printf "%s -> %s\n" "$1" "$(readlink "$1")"' _ {} \; | sort -u >> "$OLD-backup/home-links-before.txt"   # optional; then sort -u the file
   ```
   Also record links whose **parents** are links (stow folds directories): `[ -L "$(dirname "$p")" ]`. To tell which links belong to the old repo, derive the pattern from `readlink` of a few known destinations (e.g. `readlink ~/.zshrc`), **not** from `basename "$OLD"`: the live links may point at a different checkout path than the one being migrated (an older clone, `~/dotfiles`). Keep each distinct prefix you see and filter with it (`grep -F`); log them in section 5.
4. **Real files that will be replaced** (a plain `~/.zshrc`, `~/.gitconfig`, `~/.config/<app>/...` that a new `[[files]]` entry will take over): copy each to `"$OLD-backup/home/<path under $HOME>"` (`cp -p`). Not the secret patterns in `references/pitfalls.md`: list those in `MIGRATION.md`.
5. **Restore recipe** in `MIGRATION.md` section 5, using the lists. For links:
   ```
   while IFS= read -r line; do ln -sfn "${line#* -> }" "${line%% -> *}"; done < "$OLD-backup/home-links-before.txt"
   ```
   and `cp -p` back from `home/`. dots adds its own net at apply time: any file it does not own is moved to `backup/<run-id>/` in its state directory and `dots restore <run-id>` puts it back. You need both layers; the second exists only after the first apply, and it does **not** make the old links safe (see phase 7, step 2).

## Phase 3: skeleton

In `$NEW`:

1. `dots.toml`: `schema = 1`, `name`, `[priority]` per platform (brew first on macOS; apt then cargo, uv, npm on Debian; winget then scoop on Windows; `font` listed where fonts are used), declared tags, `[paths]`. Template in `references/templates.md`. `dots init` can scaffold a bare `dots.toml`, `bundles/` and `packages/` (`d init --root "$NEW" --defaults`, before `$SCRATCH/machine.toml` exists: it refuses to overwrite one, and it writes that scratch file). It adds nothing the template does not, so copying the template is equally fine.
2. Empty `bundles/` and `packages/`. Do not move files yet.
3. `d lint` must pass before you add content.

Commit: `skeleton: dots.toml, priorities, tags`.

## Phase 4: convert, one area at a time

Chunks, one commit each: `shell and git`, `editor`, `cli tools`, `agents`, `gui apps`, `fonts`, `macos settings`, `linux desktop`, `windows`. Start with something small and hazard-free to prove the flow.

For each inventory item:

1. **Choose the construct** with `references/mapping.md`, in this order: a real provider; a `[[files]]` entry; `[[defaults]]`/`[[registry]]`/`[[xdg]]`/`[service]`; a manual action; only last, a `script` with a real `check`. A script wrapping `brew install` or `cargo install` is a bug in the migration.
2. **Create `packages/<name>/`** with `git mv` for existing files (a `git mv` of an un-checked-out submodule works and rewrites `.gitmodules`). After moving stow directories, remove the now-empty dirs. A package is self-contained; name it after the tool.
3. **Gate by platform with `when`**, not file copies: `os = "macos"`, `gui`, `not(tag = "remote")`. In-file differences: layers or `dots:if`.
4. **Rewrite hardcoded old-repo paths** to the deployed path (`~/.config/x/y.sh`), never to `packages/...`. Log each in section 3.
5. **Directory links:** if an app writes runtime files into a directory the old setup linked whole, link the config files individually.
6. **File mode by who writes the file.** App rewrites it: `link`. Differs per OS/machine: `render`. You do not own it entirely (`~/.zshrc`, `~/.ssh/config`): `inject`. Assembled by a generator script: see `pitfalls.md` section 9.
7. **Every script keeps a real `check`.** If you cannot write one, make it a manual action and log an open item. A package that only exists to be a manual step or a config bundle must not look installable: see `pitfalls.md` section 10.
8. **Run the loop** after every package or small group: `d lint`, then `d plan <pkg>` (it only shows packages the profile reaches: put the package in a bundle the scratch machine uses first). Read the provider chosen, the files, the hooks. `d show pkg:<name> --effective` (takes an address) and `d why <name>` (takes a bare name) explain surprises.
9. **Record in `MIGRATION.md`:** decision, anything dropped (with reason), every open item (`TODO(dots-migration)` in the file **and** a line in section 4).

**Dependencies.** Every `requires = [...]` target must be a package in this repo, or lint fails with `unknown-package`. Add the dependency as a package (or a provider-only one) or drop the edge, and log which.

**Submodules that cannot be checked out** (private URL, no access): lint reports `file-source-missing` with a submodule hint. Try `git submodule update --init <path>`. If that is impossible, leave the package as an open item (`TODO(dots-migration)` plus a line in section 4). Never mark it DONE, and never invent its contents.

Fine to drop on purpose: `git submodule update --init` steps, `ln -s` loops, helper functions replaced by providers, `chsh`/`newgrp` lines (manual actions), `source ~/.cargo/env` (dots puts provider bins on `PATH`).

## Phase 5: machines, bundles, profile

1. **Bundles** group packages by purpose (`base`, `cli`, `dev`, `gui-apps`, `mac-desktop`, `linux-desktop`, `fonts`, `work`): `packages`, `include`, per-member `when`, `recommended = true` for defaults.
2. **Profiles**: one `machines/<name>.toml` per real machine with `bundles`, `tags`, and `[facts]` where detection is wrong. Only `sudo`, `gui` and `wsl` can be overridden; `os`, `distro` and `arch` are always detected (lint warns `facts-override-ignored`), so another OS's profile can be linted but not planned here. Marker files become tags and `sudo = false` where that works.
3. Set `profile = "<name>"` in `$SCRATCH/machine.toml` and `d plan`. **A profile for another OS can only be linted on this machine, not planned.** Say in `MIGRATION.md` which profiles were only linted.

## Phase 6: verify (read-only except the scratch home)

Lint-green is not proof. Do all of these:

1. `d lint`: zero errors, every warning fixed or logged.
2. **Checks lint does not do** (details in `pitfalls.md` section 10). Lint does catch a missing `src` (`file-source-missing`, with a hint when a submodule is not checked out) and unknown provider keys, built-in or declarative; it does not catch these:
   - **a package with no `[providers]` table is installed by the first provider in priority, under its own name.** A package meant to be only a manual action, files or env must be a meta package, or it becomes `brew install <name>` (a manual-only package called `homebrew` runs `brew install homebrew`). Read every `+ <pkg>  <provider>` line of the plan for that.
3. `d plan`, read end to end, and compare the package list with the inventory (phase 1, steps 3, 4): nothing the old repo declared is silently missing.
4. **Plan against the real machine, read-only, early (before any cutover talk)**: `dots --machine-config "$SCRATCH/machine.toml" plan` (no `--home`). It writes nothing but dots' own cache. Read every `!!` conflict and every `-` removal. **A removal means the new repo lacks something that is deployed now**: fold it back into the repo, or log it as a decision. Conflicts are what the cutover will back up; save the summary in section 6. List the old-link problem here too (phase 7, step 2). Expected noise: a package currently installed from a local path or build (`cargo install --path`, a dev build) shows as an upgrade to the declared source; call that out and log a decision.
   - **Machine already managed by dots** (links into `~/.local/state/dots/active/...` from another repo): do not `rm` those links. At cutover switch with `dots use <root>` (see `dots use --help`, `--packages remove|keep|adopt`), compare the two repos with `dots diff <a>..<b>` and their plans, and keep the old root (`dots roots`) for rollback.
5. **Rehearsal apply in the scratch home**, files only. Under `--home`, hooks run with `HOME` set to the scratch home, but package-manager providers keep the real `HOME`, and manual-action checks (`dots todo`) read the real machine, so a rehearsal can close todos: `d apply --files-only --yes [<pkg>...]`. `--files-only` skips installs, settings and services but **still runs `pre_files`/`post_files` hooks**, so name the packages you rehearse, or check their hooks first. Inspect with `ls -l "$SCRATCH/home/..."`.
6. `d status`, and `d plan --check` where you want an exit code (non-zero is expected).
7. `d try` and `d use` only with the scratch flags.
8. A clean-room full `dots apply` is acceptable only in a throwaway Docker image or VM.
9. Compare, per machine class, the **old** link list and install lines with the new plan. Log each difference as intended or an open item.

Commit: `verify: plan results and open items`.

## Phase 7: cutover checklist and hand-off

Finish `MIGRATION.md` section 7 with one checklist **per machine**, using the template for its OS in `references/migration-md.md` (macOS, Linux, Windows). Hand the branch over; do not run it. The steps, in this order:

1. **Back up**: the link list and backed-up files exist; note the old commit.
2. **Remove the old links. Mandatory, before the first real apply**, for every target dots will manage, and above all every `inject` target and every file inside a linked directory. A symlink into the old repo is not "in the way": dots writes through it and modifies the old repo's file (this happened on a stow cutover). First list every target that is a symlink, or has a symlinked ancestor, into the old repo; record it; then remove each one. `references/migration-md.md` has the commands. Do one-time runtime-state moves here.
3. **Point the machine at the new repo**: `~/.config/dots/machine.toml` with `root` and `profile`. Hard-coded paths into the old repo (the grep hits in `MIGRATION.md`) mean the new repo must live at the same path, or the hits are fixed first.
4. **`dots plan`**: read it with the user; stop on anything unexpected.
5. **`dots apply`** (`--with-sudo` only if the plan needs it; settings with `root = true`, such as macOS `universalaccess`, need sudo at apply: list them in the checklist). Note the run id.
6. **Verify**: `dots status` until green, `dots todo`, `dots doctor`, open the apps that matter. Commit the first `dots.lock`. Tell the user that deployed links point into `~/.local/state/dots/active/...`, a symlink to the active repo checkout, so `ls -l` looks indirect and a worktree switch needs no re-linking.
7. **Rollback**: `dots restore <run-id>`, remove the links dots created, re-link from the recorded list. Installed tools stay installed.
8. After **all** machines have run clean for a while, delete on the branch: the old install scripts and configs, the Brewfile and `install.sh` (once every line is mapped). Keep the `before-dots` tag.

Then give the user a short report: converted, dropped, open items, machines only linted, and how to start the cutover.
