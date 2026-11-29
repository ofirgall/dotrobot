# Pitfalls

Read before phase 3. Each one is a mistake a real migration of a large dotfiles repo (about 300 packages, four OS targets) ran into, or nearly did.

## 1. Secrets

- **Never open, print, copy, summarize or commit** these, even to "check they are fine": `~/secrets*`, `~/.secrets*`, any `.env`, `.env.*`, `*.pem`, `*.key`, `id_*` (ssh private keys), `~/.ssh/config` contents beyond host names the user shows you, `~/.aws/credentials`, `~/.netrc`, `~/.npmrc` with tokens, `~/.config/gh/hosts.yml`, `~/.docker/config.json`, password-manager exports, token files, `~/.git_work`-style private git includes, keychain dumps. If the old repo's own files `source` or `include` one of these, that is enough: record the path and who references it.
- If a secret is **already tracked** in the old repo, tell the user, do not copy it into the new branch (`git mv` carries history, but do not add new copies), and add it to `MIGRATION.md` section 4 as an open item: rotate it, and decide whether to rewrite history. Do not rewrite history yourself.
- In the new repo, the file stays local and untracked. Guard every reference so a machine without it starts cleanly: `[[ -f ~/secrets.zsh ]] && source ~/secrets.zsh`. A git `include.path` for a work identity needs the same treatment (`includeIf` only matters on the machines that have the file).
- If the user asks you to move secrets into the repo, say no, and suggest a manual action ("create `~/secrets.zsh` from your password manager") with a `check = "test -f ~/secrets.zsh"`.
- When you must reason about a file that might be secret, use `git ls-files`, `ls -l`, `wc -c`, or grep for **names** (`grep -l`, never printing matches).
- `.gitignore` the patterns in the new repo too, so nobody adds them by accident.

## 2. Machine-specific paths and marker files

- Absolute paths with a user name (`/Users/<name>/...`, `/home/<name>/...`, `C:\Users\<name>\...`) and `~/dotfiles/...` references inside config files break on other machines and on other checkouts. Replace them with `~/...` deployed paths (the path of the file **after** dots deploys it: `~/.config/aerospace/scripts/x.sh`), or with a `dots:if` block for per-OS values. Never with a path into `packages/...`: a worktree switch moves that.
- Search the whole new tree, **including checked-out submodules** (`grep -r` does not skip them; `git grep` does unless `--recurse-submodules`): `grep -rIn --exclude-dir=.git -e "$HOME" -e "$(whoami)" -e "~/dotfiles" -e "/dotfiles/" -e "$(basename "$OLD")" "$NEW"`. Add the real repo path if it differs (`~/.dotfiles`, `~/src/...`). List every hit in `MIGRATION.md` section 3, even the ones you leave (a config in another repo, a submodule you are not changing). At cutover the repo must stay at the same path, or the hits must be fixed first.
- Marker files (`~/.remote_indicator`, `~/.no_sudo_indicator`, `~/.is_work`) are machine facts in disguise. Replace them with tags (`remote`, `work`) and facts (`sudo = false`) in the machine profile. Scripts in the old repo may still test the marker files at runtime: leave those scripts alone and log an open item, do not silently break them.
- `[facts]` overrides in a profile: only `sudo`, `gui` and `wsl` can be overridden. `os`, `distro` and `arch` are always detected (lint warns `facts-override-ignored`), so another OS's profile can be linted but not planned on this machine. Say so in `MIGRATION.md` rather than trusting a simulated plan.
- Hostname-keyed logic becomes a machine profile (`machines/<hostname>.toml`; dots matches by hostname on `init --from`).
- Hardcoded architectures (`x86_64`, `amd64`) in installers: the migration is the moment to fix them. Use an `archive` asset table keyed `<os>-<arch>`, or `$DOTS_ARCH` in a script.

## 3. OS conditions

- Every package that only makes sense on one OS gets `when` at package level (`os = "macos"`, `os = "linux"`, `os = "windows"`). Every GUI package gets `when = 'gui'`. Without that, a headless Linux box or Docker tries to install a desktop app and fails. Linux desktop: `all(os = "linux", gui)`.
- Do not use separate copies of a file per OS when a layer or a `dots:if` block will do.
- Distro conditions: the platform chain is `any > unix > linux > debian > ubuntu > ubuntu-24.04`. Put a setting at the least specific level that is true (`debian`, not `ubuntu-24.04`) in `[priority]` and in platform tables.
- `dots facts` shows what dots thinks the machine is. Wrong `gui` or `sudo` detection is fixed with a fact override in the machine profile, not by editing packages.
- Anything that needs ssh keys, a login or a private repo (private `uv`/`cargo` git sources, `gh` extensions that need auth) gets `when = 'not(tag = "sandbox")'`, so Docker and CI skip it.
- **brew on Linux** exists, but `[priority]` for `debian` normally lists `apt` first: list `brew` only when the user really uses it there.
- **Package name differs per provider** (`fd` is `fd-find` on apt and cargo; `bat` ships `batcat` on Debian). Set `name`, `bin` and `shim` in the provider table. Check with `dots plan` on a Linux profile.
- **Python on externally managed systems (PEP 668).** Ubuntu 24.04, Debian 12 and Homebrew pythons refuse `pip install` into the system python. Lint does not warn about this; it fails at apply time. `uv pip install --system` fails the same way, so `[providers.uv] kind = "lib", python = "system"` is refused up front there. Options: a CLI tool is `uv tool` (the default `kind`, an isolated venv, works everywhere); a library a script imports is `kind = "venv"` with `requirements = "requirements.txt"`, which creates `~/.local/share/dots/venvs/<name>`. Limit of the venv: the system `python3` does not see it, so scripts must run with that venv's python (`~/.local/share/dots/venvs/<name>/bin/python`). Installing into the system python anyway needs the explicit opt-in `break_system_packages = true` (sudo when the target is not writable): say so in `MIGRATION.md`, do not default to it.
- Version lag: apt on an LTS can be years behind for fast CLIs. List `cargo` or `archive` for those instead of `apt`.

## 4. Linked directories that apps write into

If the old setup linked a whole directory (`~/.config/herdr -> repo/herdr`) and the app also writes sockets, logs, sessions, caches, plugin state or lock files into it, then those land in the repo (usually hidden by `.gitignore`), and after the migration they would still be written through the link, or be seen by dots as `foreign-entries`. Fix:

1. Link only the config files individually (`[[files]]` with a `dst` per file).
2. The real directory stays owned by the app.
3. **Cutover step** (not before): while the app is stopped, move the runtime entries out of the old repo directory into a new real directory, remove the old directory symlink, put the new directory in its place. Put exact commands in the machine's checklist.

Evidence to look for in the old repo: `.gitignore` entries inside the app's directory, `git status --ignored` showing `*.log`, `*.sock`, `sessions/`, `plugins/`, `.locks/`. Typical: terminal multiplexers, terminal emulators with a shaders or plugin clone, editors with a plugin manager directory.

## 5. Files that apps rewrite

- JSON/TOML settings that an app saves back (`karabiner.json`, an editor's `settings.json`, an agent's `settings.json`) stay `link`, so the app's edits land in the repo as before. Making them a `render` would turn every app write into `modified`.
- If you do render something an app edits, `dots adopt <dst>` writes the app's change back to a layer.
- `~/.zshrc`, `~/.zshenv`, `~/.bashrc`, `~/.ssh/config`: do **not** link them if other tools append to them (version managers, work tooling). Use `inject`. dots leaves the lines outside its marked block alone.
- **Old links are written through.** If the target of a new `[[files]]` entry (above all an `inject` target like `~/.zshrc`, or any file under a directory that is a symlink, as stow's folding creates) is still a symlink into the old repo, dots follows it and modifies the old repo's file. A stow cutover did exactly this. Removing the old links before the first real apply is mandatory, not optional; phase 7 step 2 and the commands in `migration-md.md` cover it. dots' own `backup/<run-id>/` does not help: it saves what it replaces, but here it replaces nothing, it edits through.
- A symlink to a file inside a submodule: a link whose destination is written through will edit the submodule. Check where the link target lives before choosing `link`.

## 6. Submodules and clones

- Submodules stay submodules for the first migration: move each one inside the package directory that links it (`git mv`; this works on a submodule that is not checked out and rewrites `.gitmodules` for you), and update `.gitmodules` URLs from `git@github.com:` to `https://github.com/` when the repo is public (Docker and fresh machines have no ssh keys). A private submodule needs the ssh key: gate with `not(tag = "sandbox")`.
- `git submodule update --init --recursive` steps are dropped: clone recursively (`git clone --recursive`, `git submodule update --init`), and say so in the README.
- `[[files]] mode = "git"` is in the design but rejected by this build (`not-implemented`); the `git` provider clones into dots' data dir and has no destination. Use a script package (`git clone`, `check = "test -d <dst>/.git"`, `versionless = true`) and log an open item to switch later.

- After `git mv` of stow package directories, delete the empty directories that remain (`find "$NEW" -type d -empty -not -path '*/.git/*'`, then `rmdir`); git does not track them but they confuse a reader.
- **Deployed links look indirect.** `dots` links point into `~/.local/state/dots/active/packages/<pkg>/...`, and `active` is a symlink to the repo checkout in use (or `gen/...` for rendered files). `readlink ~/.zshrc` therefore does not name the repo. That is by design (a worktree switch is one rename) and worth telling the user before the cutover.

## 7. Windows

- **Elevated shells cannot follow links a normal session created.** Windows refuses (`ERROR_UNTRUSTED_MOUNT_POINT`) when a High-integrity process (an elevated PowerShell, an ssh session on an admin account) reads a symlink a Medium-integrity process created. dots detects it: `plan` and `apply` refuse with `elevated-untrusted-links`, and `dots doctor` lists the links. Run dots from the same kind of shell that created the links (normally a normal, non-elevated shell). `DOTS_ALLOW_ELEVATED=1` is the escape hatch; say so, do not set it for the user. In the cutover checklist, tell the user which shell to use for each step.
- Creating symlinks on Windows needs Developer Mode (or an elevated first run); otherwise dots falls back to hard links or junctions. `dots doctor` reports it. A manual action "Enable Developer Mode" is the right way to record it.
- Windows has its own provider list: `winget` and `scoop` (and `cargo`, `uv`, `npm`, `archive`). brew- and apt-only packages cannot install there. Either give each package a Windows provider table (a winget `id`) or gate it with `when = 'os = "windows"'` / `not(os = "windows")`. Cross-platform bundles that list brew-only packages fail on Windows: use separate Windows bundles when that is simpler.
- Old Windows steps usually need a different treatment: registry tweaks become `[[registry]]`; font loops become `font` packages; Startup-folder copies and autostart commands become `[service]`; `msys2`/`pacman` installs of tools that have a winget id become winget packages.
- Paths use `%APPDATA%` and `%LOCALAPPDATA%` through `[paths]`; shell steps use `shell = "pwsh"` in `[providers.script]`.
- You cannot test Windows on a Mac or Linux box. Lint, say in `MIGRATION.md` that Windows is unverified, and put "run `dots plan` on the Windows machine" first in its checklist.

## 8. Scripts that stay scripts

- Any script package without a real `check` is a bug: `check = "false"` makes `plan --check` never go idle, and `true` hides failures. If you cannot write a check, use a manual action.
- Do not put `sudo` inside a script: set `needs_root = true` on the script provider. A `needs_root` script runs through `sudo -n`; dots passes `HOME`, `PATH` and the `DOTS_*` variables through a private temporary file, so they still work (`docs/providers.md` in the dots repo explains it). Root scripts must be bash or sh. A plain `apply` skips sudo steps and lists them; the user runs `dots apply --with-sudo` for them. Use `requires_sudo = true` for a step that is not root but needs the admin password (a cask with a `.pkg` installer).
- stdin is `/dev/null`: no prompts, no `newgrp`, no `read`. `interactive = true` marks the rare script that needs a terminal, and it runs last, serially.
- Do not `source ~/.cargo/env` or `eval "$(brew shellenv)"` in a script: dots puts provider bins and `[env] path` on `PATH` already.
- Packages that rewrite one shared file (several `pi install` calls updating one settings file) need the same `lock = "<key>"` on their script tables so they never run at once.

## 9. Things that look like config but are not

- Caches, `node_modules`, compiled output, `.DS_Store`, history files, `*.log` tracked by accident: drop them, log it, and add them to `.gitignore`.
- **Generated configs** (an app config a script assembles, such as common plus per-OS files merged into one). Pick by what the generator does:
  - a plain merge of structured files (toml, json, yaml, ini): a `render` with `layers` (`common`, then per-OS layers with `when`); delete the generator and the committed output;
  - a few per-OS lines in a text file: `dots:if` blocks, or a layered `text` render;
  - substitutions of facts or settings: `@dots(fact.os)@` expressions in a layer, or `template = "jinja"` for full templating (opt-in, because `{{ }}` collides with many config formats);
  - logic that really needs code (reads other files, calls tools): keep the generator as a script in the package and run it from a hook (`post_files`, or `post_install`) so it reruns when its trigger changes. dots then does not own the output, so add a manual action or `check` that tells when it is stale, and log an open item.
  Never commit both the generator and its output.
- Old repo hooks (`pre-commit` that auto-adds submodules, `Makefile update`): drop, or rewrite for the new layout. Log it.
- Documentation of manual steps (README sections, `MANUAL.md`): each step becomes `manual/<id>.md` under the package that owns it, not a loose file.

## 10. Lint-green is not proof

`dots lint` checks structure; it does not check meaning. Before calling a package done:

- **The `dst` is what the old setup linked.** Lint checks that every `src` exists (`file-source-missing`; it hints when a submodule is not checked out) and rejects unknown provider keys (`schema-unknown-key`, built-in and declarative alike), but it cannot know whether the destination is the right one. Compare each `dst` with the old link list.
- **`requires` targets must be packages in this repo** (`unknown-package` otherwise): add the dependency package or drop the edge.
- **A package with no `[providers]` table is installed by every provider in the priority list, under its own name.** The first one in priority wins. So a package that exists only for a manual action, files or env is installed anyway unless it is a meta package. A manual-only package called `homebrew` would run `brew install homebrew`.
  - Meta package, the right way: no `[providers]`, no `bin`/`bins`, no `version`/`prefer`/`[service]`, and some other content: `[[files]]`, `[env]`, hooks, `requires`, or a `manual/*.md` file. dots installs nothing for it.
  - Explicitly: `providers_only = true` with no `[providers]` table forbids any provider.
  - Verify both ways: `d lint` passes, and `d plan` shows no `+ <name>  <provider>` line for it (only the manual action in "Heads up", or nothing). `templates.md` has an example.
- **`d plan <pkg>` only shows packages the profile reaches.** Plan warns `target-not-active` for a named package the profile does not reach: add it to a bundle the scratch profile includes.

## 11. Process traps

- **Do not run `dots apply` to "just see".** Use `plan`. `plan` and `status` read the real brew, npm, `defaults` and `PATH` even with `--home`; that is safe, but it is the real machine's state.
- **Do not rehearse an apply with installs.** In the scratch home use `d apply --files-only`, and know that `pre_files`/`post_files` hooks still run.
- **Do not edit the old checkout.** Only the worktree. The one exception is the `before-dots` tag and the worktree registration, which the user was told about.
- **Do not skip questions silently.** Without a user, log `assumed: ...` in `MIGRATION.md` section 1.
- **Do not mix chunks in one commit.** One area per commit makes review and revert possible.
- **Do not leave a `TODO` only in a file.** Every `TODO(dots-migration)` also has a line in `MIGRATION.md` section 4, with the reason.
- **Do not claim a machine is verified when you only linted it.** Say exactly what was checked: linted, planned on a scratch home, planned on the real machine read-only, applied in a throwaway container.
