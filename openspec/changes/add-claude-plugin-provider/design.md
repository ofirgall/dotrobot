## Context

See proposal.md - Why. Facts this design rests on, observed with Claude Code's CLI:

- Per config dir (`CLAUDE_CONFIG_DIR`, default `~/.claude`), the registry is `plugins/known_marketplaces.json` and `plugins/installed_plugins.json`. `claude plugin marketplace list --json` gives `{ name, source, repo | path, installLocation }`; `claude plugin list --json` gives `{ id, version, scope, enabled, installPath, ... }`.
- A marketplace whose registered source differs from the one the user settings declare is dropped ("Marketplace 'x' not found").
- `claude plugin marketplace add <src>` declares in user settings by default and rewrote a linked `settings.json` with `~` expanded. `--scope local` declares in `<cwd>/.claude/settings.local.json` instead and still registers for the whole config dir.
- `claude plugin marketplace remove <name>` without `--scope` removes the declaration from every scope, user settings included.
- `marketplace add <new source> --scope local` for a name already registered replaces the registration ("plugins already installed from it now update from the new source"); no `remove` is needed for a source change. `remove --scope local` only finds declarations made from the same cwd, so the scratch dir must be stable.
- After a source change `claude plugin install` reports the plugin as installed at its old version; `claude plugin update <plugin>@<marketplace>` moves it (seen: 0.11.4 to 1.0.0).
- A directory-sourced plugin loads in place from the directory; `claude plugin install` on an already-installed plugin reports and changes nothing.
- dots already has: per-package provider instances, `stale_reason`, `step_note`, the `ancestry` module (bare mirrors under `<cache>/dots/git-revs/`), `min_rev` plumbing and `Provider::{built_commit, commit_contains, commit_on_remote}` from `pin-config-dependencies`.

## Goals / Non-Goals

**Goals:**
- One `dots apply` makes every config dir on the machine (default, `CLAUDE_CONFIG_DIR`, cswap profiles) match the repo: marketplace source, plugin installed, plugin enabled.
- The user settings file changes only by a package's own `enabledPlugins` entry, even when Claude's CLI tries more.
- GitHub-sourced plugins can carry `min_rev` / `pin_on_commit` like git, cargo and script packages.

**Non-Goals:**
- Plugin options (`pluginConfigs`) and `extraKnownMarketplaces`: they stay in the repo's `settings.json`.
- Managing cswap itself (accounts, profile creation): dots only finds the profiles cswap made.
- Project- or local-scope plugins of other repos.
- Marketplaces Claude hosts (`--claudeai`) and plugin `userConfig` values.

## Decisions

**D1. A native provider, not a bundled declarative one.** `gh-ext` and `herdr-plugin` are bundled declarative definitions: one command per operation. This provider runs per config dir, re-registers on a source change, guards a file around each command and answers ancestry, none of which the declarative format expresses. It lives in `crates/dots-providers/src/claude_plugin.rs` and is built in (no `use`), like `vscode-ext`.

**D2. Config dirs are discovered.** The set is `~/.claude`, `$CLAUDE_CONFIG_DIR` (when set and different), and every directory under `<cswap root>/sessions/`. The cswap root follows cswap's own rule (`claude_swap/paths.py` `get_backup_root`): `~/.claude-swap-backup` on macOS and Windows; `$XDG_DATA_HOME/claude-swap` (absolute values only, default `~/.local/share/claude-swap`) on Linux and WSL, where the legacy `~/.claude-swap-backup` is also checked. Profile dirs are named `<number>-<email slug>`; dots takes every directory there rather than matching `cswap list --json` (which does not report paths), so a profile marked stale still counts. Dirs are deduplicated by canonical path. `dots.toml` `[provider.claude-plugin]` adds `config_dirs` (paths or globs) and `discover = false`, for unusual layouts; the machine config can override both. Alternative rejected: asking the repo to list cswap's paths, which differ per OS and broke the first time a profile was added.

**D3. One query per dir, cached per run.** `installed` runs `claude plugin marketplace list --json` and `claude plugin list --json` once per dir and caches them for the run; a package's state is the conjunction over dirs. The provider binary is found like the `claude-code` package installs it (`~/.local/bin/claude`, then `PATH`); availability is `Bootstrap(claude-code)` when it is missing.

**D4. Registration from a dots-owned scratch dir.** Every `marketplace add` and `marketplace remove` runs with cwd `<state>/claude-plugin/scope` (stable across runs, so a later `remove --scope local` finds the declaration) and `--scope local`, so declarations land in that dir's `.claude/settings.local.json`. `remove` always passes `--scope local`. A source change is a single `add` (it replaces the registration) followed by `claude plugin update`. Plugin installs run `claude plugin install <plugin>@<marketplace> --scope user` (a local-scope install would only be enabled for the scratch dir); enablement then comes from the user settings, which the repo owns.

**D5. A settings guard around every `claude` call.** Before a mutating command, dots reads each config dir's `settings.json` target bytes; after it, a changed file is rewritten with the old bytes and a `claude-settings-restored` warning names the command and file. This covers CLI behaviour we do not control (an install adding `enabledPlugins` with its own formatting, `~` expanded paths, a future CLI that writes user scope). Alternative rejected: running with a throwaway copy of the settings, which would hide the user's `enabledPlugins` from the CLI. The guard writes the link's target, never replaces the link.

**D5b. dots writes the enable key itself.** Enabling is a format-preserving JSON edit of one entry, `enabledPlugins."<plugin>@<marketplace>"` = `enabled`, done by dots after the guarded `claude` calls, not `claude plugin enable` (which reserializes the whole file). Settings files are grouped by canonical target, so three dirs linking the repo's `settings.json` give one write. Removal deletes the entry the same way. Alternative rejected: a rendered (non-linked) `settings.json` generated from packages, which would stop the app's own edits from landing in the repo.

**D6. Source comparison is normalized.** Declared and registered sources compare as `github:<owner/repo>[@ref]` or `directory:<canonical path>`, with `~` and symlinks resolved, so `~/x` and `/Users/me/x` match.

**D7. `min_rev` on GitHub sources only.** Installed commit: the registry's record for the plugin (`gitCommitSha` in `installed_plugins.json`, read directly because `plugin list --json` reports a version, not always a commit). Ancestry: `ancestry::contains_via` on the mirror of `https://github.com/<repo>`. Upgrade: `claude plugin marketplace update <name>` then `claude plugin update <plugin>@<marketplace>`; `plugin update` compares versions, so when the registry commit did not move (a newer commit under the same version: "already at the latest version (1.0.0)", seen in acceptance), dots reinstalls (`plugin uninstall --keep-data`, `plugin install --scope user`), which lands on the refreshed marketplace's commit. Then re-read and fail with `min-rev-not-reached`. The uninstall rewrites the user settings (it dropped the plugin's `pluginConfigs` entry in acceptance), which the guard (D5) restores. A directory source is refused `min_rev` by lint: its clone belongs to another package (`mdp`), whose `min_rev` already holds it; the plugin package declares `requires` on it. `built_commit` for `--from-build` reads the first listed dir. `dots upgrade <pkg>` moves a github plugin to the marketplace's tip (offered through `git ls-remote` of the declared `ref` or the default branch) with the same update-then-reinstall sequence, in every dir at another commit; `plan` and `apply` never chase the tip.

**D8. A conflicting declaration is a warning.** A user-settings `extraKnownMarketplaces` entry that names the package's marketplace with another source makes Claude drop the marketplace; dots does not own that key, so the plan warns (`claude-marketplace-conflict`) and the step still runs. Enablement is a step (D5b), not a warning.

## Risks / Trade-offs

- [Claude CLI output or registry layout changes] → All parsing in one module with recorded fixtures from the current CLI; unknown shapes make the state unknown (warning), never "installed".
- [The guard reverts a concurrent edit a running Claude session made to settings.json during the command] → The window is one CLI call; the warning names the file so the user can redo it. Documented.
- [`--scope user` install may write `enabledPlugins` its own way; the guard reverts it] → dots then writes the entry itself (D5b), so the file only ever gains the one line.
- [Enabling writes into the repo when settings.json is linked there] → Intended: the line shows in `git diff` once, like any other edit the app makes to the linked file; the plan names the file.
- [cswap changes its root or profile layout] → Discovery is one function with tests per OS; `config_dirs` and `discover = false` cover a layout it misses.
- [A cswap profile created after `apply` lacks the plugins] → The next `dots plan` shows the missing dir; cswap profiles are listed by glob.
- [Running `claude` per dir is slow] → One list call per dir per run; installs only for dirs that differ.

## Migration Plan

Additive: no existing package changes. Dotfiles after release:
1. No `dots.toml` setting: `~/.claude` and the cswap profiles are discovered.
2. New packages `markdown-preview` (github `ofirgall/claude-markdown-viewer`, `min_rev` + `pin_on_commit`: the commit you push from `~/workspace/personal/claude-markdown-viewer` becomes the floor on your next dotfiles commit), `prismantis` (github, `min_rev` + `pin_on_commit`), and one per `ofir-mods` plugin (directory `~/.claude/mods`, `requires = ["claude"]`).
3. `packages/claude/settings.json`: `enabledPlugins` is now maintained by dots (entries stay); `extraKnownMarketplaces` matches the packages' sources (or the entries are dropped).

Rollback: remove the packages; registrations stay as they are.

## Open Questions

- Whether a later CLI lets `claude plugin update` take a target commit; until then an upgrade moves to the marketplace's tip (reinstalling when the version is unchanged) and the post-check enforces `min_rev`.
