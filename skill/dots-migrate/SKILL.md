---
name: dots-migrate
description: Migrate an existing dotfiles directory (dotbot, stow, chezmoi-lite, plain symlink scripts, install.sh, Brewfile, ...) to a `dots` repo. Works on a `migrate-to-dots` branch in a git worktree, backs up before every delete or overwrite, converts links, shell steps and installs into dots packages, bundles and a profile, keeps a decision log in MIGRATION.md, verifies with `dots plan` and `dots status` only, and ends with a per-machine cutover checklist. Use when the user points you at their old dotfiles and wants them on dots.
---

# dots-migrate: move an existing dotfiles repo onto dots

You are converting the user's current dotfiles setup into a `dots` repo, **without touching the machine**. Everything happens in a git worktree on a branch. The machine only changes later, at the cutover, when the user says so, one machine at a time.

Read the `dots` skill first if you have it: it explains packages, bundles, providers, facts and tags. This skill is the migration workflow. The reference files next to this one hold the details:

| File | Read it when |
|------|--------------|
| `references/mapping.md` | You are converting a link, a shell step, an install line or a setting. Pattern to dots construct, one table per area. |
| `references/templates.md` | You are writing a `package.toml`, a bundle, `dots.toml`, a machine profile or a manual action. Copy, then adapt. |
| `references/pitfalls.md` | Before phase 3, and whenever something looks sensitive or platform-specific: secrets, machine-specific paths, OS conditions, Windows elevated shells, runtime state in linked directories. |
| `references/migration-md.md` | You are creating `MIGRATION.md` (phase 1) and the cutover checklist (phase 7). |

## Hard rules (never break these)

1. **Never work on the user's main checkout.** Create a worktree on a `migrate-to-dots` branch and edit only there.
2. **Never run `dots apply`** (and never `dots upgrade`, `dots remove`, `dots restore`, `dots use`, or `dots try` against the real home) until the user explicitly agrees, in this conversation, for a named machine. Verify with `dots plan`, `dots status`, `dots lint`, `dots show`, `dots why`: they only read.
3. **Back up before every delete or overwrite**, in the repo and in `$HOME` (phase 2). A deletion in the worktree is a `git rm` or `git mv` on the branch, so git is the backup. Anything outside git (untracked files, files in `$HOME`) is copied into a backup directory first.
4. **Never read or commit secrets.** Do not open `~/secrets*`, `.env` files, private git includes such as `~/.git_work`, private ssh keys, `~/.aws`, `~/.netrc`, token files or credential stores. Record that they exist (name, and who sources them), never their contents. See `references/pitfalls.md`.
5. **Do not invent.** Use only dots commands, flags and `package.toml` fields you have confirmed with `dots --help`, `dots <cmd> --help` or `dots lint`. Parsing is strict: an unknown key is an error with a suggestion. When lint rejects a field, fix the file; do not guess again.
6. **Decide small things yourself, ask about big ones.** Log every decision. Ask the user only for choices that change what ends up on their machines (phase 1, step 7).

## Phase 0: prepare

1. Ask for the path of the dotfiles directory (`$OLD`). Confirm it is a git repo (`git -C "$OLD" status`). If it is not, tell the user and offer `git init` plus an initial commit of everything that is not a secret, or stop.
2. Check the tools: `dots --version`, `git --version`, `dots facts` (OS, arch, distro, sudo, gui). Run `dots doctor` and note problems; do not fix the machine.
3. Check that the user has no uncommitted work in `$OLD`. If they do, ask them to commit or stash it. Do not do it for them.
4. Create the worktree **next to** the repo, never inside it:
   ```
   git -C "$OLD" worktree add "$OLD-dots" -b migrate-to-dots
   ```
   If `migrate-to-dots` already exists, ask: resume it, or pick another name. From now on `$NEW` is `$OLD-dots`. All edits and commits happen in `$NEW`.
5. Make a scratch area for verification that is not the real home: `SCRATCH=$(mktemp -d)`. Every dots command in this skill runs as
   ```
   dots --home "$SCRATCH/home" --machine-config "$SCRATCH/machine.toml" <cmd>
   ```
   unless the phase says otherwise. `--home` redirects `~` and every dots directory, and `--machine-config` keeps the real `machine.toml` untouched. Write `$SCRATCH/machine.toml` (template in `references/templates.md`) with `root = "<$NEW>"`.

   Note what `--home` does not hide: it redirects files, state and the ledger, but the package managers (brew, apt, cargo, npm...) still report what is really installed on this machine. So a plan on the scratch home shows files as missing (nothing is deployed there yet) but installs as they truly are.

## Phase 1: inventory (read-only)

Goal: a complete picture of what the old setup does, **before** writing any dots file. Create `$NEW/MIGRATION.md` from `references/migration-md.md` and fill sections 1 to 3 as you go. Commit it early.

1. **Detect the tool(s) in use.** Look in `$OLD` for: `install.conf.yaml` or other `*.conf.yaml` and an `install` script (dotbot); one directory per package whose tree mirrors `$HOME`, `.stow-local-ignore` (stow); `.chezmoiignore` and `dot_*` files (chezmoi-lite); `Brewfile`, `install.sh`, `setup.sh`, `bootstrap`, `Makefile`, `link.sh` and scripts with `ln -s`; `.gitmodules`; CI workflows; a `Dockerfile`. Several can be mixed (the author's repo had dotbot YAMLs, an `install_scripts/` directory with one shell script per tool, submodules and a hand-written `MANUAL.md`). List what you found and where it is wired in.
2. **Links.** List every link the old setup creates: source in the repo, destination, which file creates it, and the condition (OS, hostname, marker file, an `if` in a shell step). Put them in a table in `MIGRATION.md` section 2. For dotbot, read every `*.conf.yaml` (`link:`, `create:`, `shell:`, `clean:`, and `if:` conditions). For stow, every top-level directory is a package. For scripts, grep for `ln -s`, `ln -sf`, `cp`, `mkdir`.
3. **Shell steps and installs.** List every command that installs or configures something: `brew install`, `brew install --cask`, Brewfile lines, `apt`/`apt-get`, `cargo install`, `pip`/`pipx`/`uv`, `npm -g`, `go install`, `curl | sh`, release downloads, `git clone`, `code --install-extension`, `gh extension install`, `defaults write`, `reg add`, `systemctl`, `brew services`, `chsh`, `usermod`, `tic`, submodule updates. One table row each: the command, the file and line, the OS it runs on, and (filled in during phase 4) the dots construct it became.
4. **Declared versus present.** `dots bins --unmanaged` shows binaries on this machine that nothing owns. `brew leaves`, `brew list --cask`, `cargo install --list`, `uv tool list`, `npm ls -g --depth=0` and `code --list-extensions` show what is installed. Compare with what the old repo declares. Software that is installed but not declared is a decision: adopt it (add a package) or leave it out. Log which.
5. **Machines.** Ask the user which machines use this repo (a Mac, a Linux desktop, a work laptop, a headless server, a Windows PC, Docker, WSL) and how the old setup told them apart (marker files like `~/.remote_indicator`, hostnames, branches, separate YAMLs). This becomes tags, facts and machine profiles.
6. **Things that are not config.** Secrets files, untracked per-machine files, runtime state that lives inside linked directories (an app writing sockets, logs or caches into the repo through a directory link), hardcoded absolute paths into the old repo (`~/dotfiles/...`, `/Users/<name>/...`), cron jobs, login items, manual steps documented in a README.
7. **Ask the user, once, in one message**, with your recommended answer for each:
   - Which machines and OSes are in scope? (Recommended: all of them; leave Windows for later if you cannot test it.)
   - Keep submodules as submodules, or replace them? (Recommended: keep them as submodules inside their package directory; see `references/pitfalls.md`.)
   - Adopt software that is installed but undeclared? (Recommended: adopt the CLI tools they use, leave one-off GUI apps out.)
   - Anything you must **not** touch? (Recommended: secrets, work-managed files.)

   Log the answers in `MIGRATION.md` section 1. Then continue without more questions, except real blockers.

Commit: `inventory: links, steps, machines`.

## Phase 2: backups

Before changing or deleting anything. Record every location in `MIGRATION.md` section 5.

1. **In the repo.** Tag the pre-migration state: `git -C "$OLD" tag before-dots <commit>` (the commit the branch is cut from; if the tag exists, pick another name). Never delete that tag. The old layout also stays reachable on the main branch, untouched.
2. **Untracked and ignored files the old setup used** (`git -C "$OLD" status --ignored` lists them): copy them into `"$OLD-backup/"` next to the repo, keeping paths. **Skip secrets**: note the names only.
3. **In `$HOME`.** Record every link the old setup created and where it points:
   ```
   find "$HOME" -maxdepth 4 -type l -lname "*$(basename "$OLD")*" -exec ls -l {} + > "$OLD-backup/home-links-before.txt"
   ```
   Adjust the pattern to the old repo's name. For every non-symlink file the new setup will take over (a plain `~/.zshrc`, `~/.gitconfig`, `~/.config/<app>/...`), copy it to `"$OLD-backup/home/<path under $HOME>"`. Do not copy anything matching the secret patterns in `references/pitfalls.md`; list those paths in `MIGRATION.md` instead.
4. Write the restore recipe in `MIGRATION.md` section 5: how to put the old links back (`home-links-before.txt` is the list; the old `install` script is still in `$OLD` on its main branch) and how to put the backed-up files back. `dots` adds its own safety net at apply time: it moves any file it does not own to `backup/<run-id>/` in its state directory before replacing it, and `dots restore <run-id>` puts those back. You need both layers: the second one only exists after the first apply.

## Phase 3: skeleton

In `$NEW`:

1. `dots.toml`: `schema = 1`, `name`, the provider `[priority]` per platform, the tags this repo uses (declare them so typos are caught) and the `[paths]` variables you need. Keep priorities realistic: brew first on macOS; apt, then cargo, uv, npm on Debian; winget, then scoop on Windows. Template in `references/templates.md`.
2. Empty `bundles/` and `packages/`. Do not move files yet.
3. Run `dots lint` (with the scratch flags). It must pass before you add content.

Commit: `skeleton: dots.toml, priorities, tags`.

## Phase 4: convert, one area at a time

Work in **chunks** and commit after each: `shell and git`, `editor`, `cli tools`, `agents`, `gui apps`, `fonts`, `macos settings`, `linux desktop`, `windows`. Start with a chunk that is small and has no machine-specific hazards (git config, one CLI tool) to prove the flow.

For each thing in the inventory:

1. **Choose the dots construct** with `references/mapping.md`. Prefer, in this order:
   1. a real provider: `brew`, `apt`, `winget`, `scoop`, `cargo`, `uv`, `npm`, `mas`, `archive` (alias `github-release`), `font`, `vscode-ext`, `browser-ext`, `agent-skill`, and the bundled definitions `gh-ext`, `herdr-plugin`, `pi-package`, `hyprpm`, `psmodule` (enabled with `[providers] use = [...]` in `dots.toml`);
   2. a `[[files]]` entry (`link`, `copy`, `render`, `inject`, `fragment`, `dir`, `terminfo`);
   3. `[[defaults]]`, `[[registry]]`, `[[xdg]]`, `[service]`;
   4. a manual action (`manual/*.md`) for anything a human must do;
   5. only last, a `script` provider with a real `check` and `version`.

   A script that wraps `brew install` or `cargo install` is a bug in the migration, not a conversion.
2. **Create the package** under `packages/<name>/`, using `git mv` for files that already exist so history is kept. A package is self-contained: every file it references lives in its directory, with no references to other packages' files. Name packages after the tool, not after the source directory.
3. **Gate by platform with `when`**, not with copies of a file. macOS-only packages get `when = 'os = "macos"'`; GUI packages `when = 'gui'`; machine classes become tags (`not(tag = "remote")`). Per-OS differences inside one config file become layers or `dots:if` blocks (see the `dots` skill's authoring cheatsheet).
4. **Rewrite hardcoded paths** that point into the old repo to the **deployed** path (`~/.config/aerospace/scripts/x.sh`), never to `packages/...` paths. Deployed paths survive switching worktrees. Log each rewrite in `MIGRATION.md` section 3.
5. **Directory links.** If an app writes runtime files (sockets, logs, caches, plugin state, sessions) into a directory the old setup linked whole, do not link the directory: link the config files individually and let the app own the rest. Evidence: the old repo's `git status --ignored` shows the junk.
6. **Choose the file mode by who writes the file.** A file the app rewrites (a JSON settings file it saves back) stays `link`, so the app's edits land in the repo as before. A file that differs per OS or machine is a `render` with layers. A file you do not own entirely (`~/.zshrc`, `~/.zshenv`, `~/.ssh/config`) is an `inject` block, not a link.
7. **Every script keeps a real check.** No `check = "false"`, no `check = "true"`. If you cannot write a check, the package is not ready: make it a manual action and log it as an open item.
8. **Run the loop** after every package or small group:
   ```
   dots --home "$SCRATCH/home" --machine-config "$SCRATCH/machine.toml" lint
   dots --home "$SCRATCH/home" --machine-config "$SCRATCH/machine.toml" plan <pkg>
   ```
   Fix what lint says. Read the plan: the provider chosen, the files, the hooks. `dots show <pkg> --effective` and `dots why <pkg>` explain surprises.
9. **Record in `MIGRATION.md`:** the decision (what became what, and why), anything dropped (with the reason) and every open item (a `TODO(dots-migration)` comment in the file **and** a line in section 4). Open items include: a check that could not be written, a tool with no provider yet, an app not declared because a cask would collide with an existing `.app`, a path in another repo that still points at the old location.

Fine to drop on purpose: `git submodule update --init --recursive` steps, `ln -s` loops (replaced by `[[files]]`), helper functions replaced by providers, `chsh` and `newgrp` lines (manual actions), `source ~/.cargo/env` lines (dots puts provider bins on `PATH`; `[env]` covers the rest).

## Phase 5: machines, bundles, profile

1. **Bundles** group packages by purpose (`base`, `cli`, `dev`, `gui-apps`, `mac-desktop`, `linux-desktop`, `fonts`, `work`...): `bundles/<name>.toml` with `packages = [...]`, `include = [...]` and optional per-member `when`. Mark the ones a new machine should get by default with `recommended = true`.
2. **Profiles.** One `machines/<name>.toml` per real machine, with `bundles`, `tags` and `[facts]` overrides where detection is wrong (for example a Linux desktop you mostly reach over ssh: `gui = true`, because detection from an ssh session says false). Replace marker files with tags (`remote`, `work`, `sandbox`) and facts (`sudo = false`).
3. Check each profile: set `profile = "<name>"` in `$SCRATCH/machine.toml`, then `dots plan`. A profile for another OS cannot be fully planned here. Use `[facts]` overrides in the scratch `machine.toml` to ask "what would that machine get", and say in `MIGRATION.md` which profiles were only linted or simulated, not planned on their own hardware.

## Phase 6: verify (read-only)

1. `dots lint` clean: zero errors, and every warning fixed or logged.
2. `dots plan` on the scratch home, read end to end: what is installed, by which provider, which files, hooks and manual actions. Compare the package list with the inventory (phase 1, steps 3 and 4): nothing the old repo declared is silently missing.
3. **Plan against the real machine, read-only.** The closest thing to a dry run of the cutover: `dots --machine-config "$SCRATCH/machine.toml" plan` (no `--home`) with `root` pointing at `$NEW`. It changes nothing on the machine (dots only writes its own cache). It will show existing files as conflicts to be backed up: that list is what the cutover will do. Save it in `MIGRATION.md` section 6.
4. `dots status` for the state vocabulary, and `dots plan --check` where you want an exit code (nothing is applied, so non-zero is expected).
5. **Trial worktrees (optional).** `dots try` switches the active root, so use it **only with `--home "$SCRATCH/home"`**, to experiment on a scratch machine. On the real machine, `dots try` and `dots use` are for after the cutover.
6. **Optional clean-room run.** In a throwaway Docker image or VM with a scratch checkout, `dots apply` is acceptable without asking, and only there. Never on the user's real machine.
7. Compare, per machine class, what the **old** setup produced with what the new plan produces: the old link list (`home-links-before.txt`) against the new `[[files]]`, the old install lines against the package list. Log every difference as "intended" or an open item.

Commit: `verify: plan results and open items`.

## Phase 7: cutover checklist and hand-off

Finish `MIGRATION.md` section 7 with a **per-machine** checklist (template in `references/migration-md.md`) and hand the branch to the user. Do not run it. For each machine, the checklist has these steps in this order:

1. **Back up.** The `home-links-before.txt` list and the backed-up files exist (phase 2). Note the current `$OLD` commit.
2. **Move the old links out of the way**, or let dots do it. Old symlinks into the old repo are not owned by dots; apply moves anything in its way to `backup/<run-id>/`, which is safe but noisy. For a quiet apply, remove the old links first using the recorded list. Do one-time runtime-state moves here (an app's runtime directory that used to be a directory link).
3. **Point the machine at the new repo.** Merge `migrate-to-dots` (only when the user says so) or use the worktree path, then write `~/.config/dots/machine.toml` with `root` and `profile`.
4. **`dots plan`**: read it with the user, resolve what is surprising.
5. **`dots apply`**, with `--with-sudo` only if the plan needs it. Note the run id it prints.
6. **Verify.** `dots status` until green, `dots todo` for manual actions, `dots doctor`, open the apps that matter. Commit the first `dots.lock`.
7. **Rollback.** `dots restore <run-id>` puts back every file dots replaced. Remove the links dots created, then re-link the old setup from `home-links-before.txt` (or run the old `install` from the old checkout). If the machine had been switched to another root, `dots use -` goes back. Nothing dots installed is uninstalled unless asked, so a rollback leaves the new tools installed and harmless.
8. After **all** machines have run clean for a while, delete the old install scripts and configs on the branch. Keep the `before-dots` tag.

Then give the user a short report: what was converted, what was dropped, the open items, the machines you could not plan for, and how to start the cutover on the first machine.

## Pitfalls in one paragraph

Secrets files must never be read or committed. Machine-specific paths and marker files become facts and tags. OS differences belong in `when`, not in file copies. A linked directory that an app also writes into must be split into file links. On Windows, an elevated shell cannot follow links a normal session created: run dots from the same kind of shell that created the links. The rest, with examples, is in `references/pitfalls.md`; read it before phase 3.
