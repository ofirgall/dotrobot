## Why

Claude Code plugins are declared in `settings.json` (`extraKnownMarketplaces`, `enabledPlugins`), which dots links, but Claude Code installs them into a registry of its own per config dir (`plugins/known_marketplaces.json`, `installed_plugins.json`) and never reconciles that registry with the declaration. Changing a marketplace's source in the repo (the dotfiles moved `claude-markdown-viewer` from GitHub to the `mdp` clone, and back) leaves every machine with a stale registration that Claude drops as "not found", and fixing it by hand with `claude plugin marketplace add` rewrites the linked `settings.json` with an absolute path. A machine with several config dirs (`~/.claude` plus cswap profiles) needs the fix once per dir. Nothing records which plugin commit the config needs.

## What Changes

- New built-in provider `claude-plugin`: one package per plugin, `[providers.claude-plugin] plugin`, `marketplace` and `source` (`github = "owner/repo"` with optional `ref`, or `directory = "<path>"`).
- dots registers the marketplace, installs and enables the plugin in every Claude config dir it finds: `~/.claude`, `$CLAUDE_CONFIG_DIR`, and every cswap profile (`<cswap root>/sessions/*`), running `claude` with `CLAUDE_CONFIG_DIR` set per dir. `dots.toml` can add dirs (`config_dirs`) or turn discovery off.
- The user's settings file changes only by the plugin's `enabledPlugins` entry, which dots writes itself, preserving formatting: marketplaces are declared with `--scope local` from a dots-owned scratch dir, `--scope` is always explicit on `remove`, and every `claude` call is guarded so any other change to a user settings file is restored and reported.
- `installed` and `stale_reason` compare the declared source with each dir's registration; a mismatch plans a re-registration (`remove --scope local` + `add`) and a plugin install, with the reason naming the dir.
- `min_rev` / `pin_on_commit` (from `pin-config-dependencies`) for GitHub-sourced plugins: the installed commit is the registry's commit, ancestry is read from a bare mirror of the repo, and an upgrade refreshes the marketplace and updates the plugin. A directory source takes no `min_rev`: the package owning that clone carries the floor.
- `enabled = true` (default) makes dots set `enabledPlugins."<plugin>@<marketplace>"` in each config dir's settings; a dir that differs is an upgrade step. A settings file linked into the repo gets the line in the repo.
- A plan warning when a config dir's user settings declare the same marketplace with a different source than the package (Claude would drop it).

## Capabilities

### New Capabilities

- `claude-plugins`: Claude Code plugins as packages: declaration, config dirs, config dir discovery (cswap included), registration that leaves user settings alone, enablement, satisfaction (source and `min_rev`), and the warning about conflicting declarations.

### Modified Capabilities

- `provider-contract`: `Built-in providers` gains `claude-plugin`.

## Impact

- `crates/dots-providers`: new `claude_plugin.rs` (native provider: multi-dir state, scratch-dir registration, settings guard, mirror-based ancestry from `ancestry.rs`).
- `crates/dots-model`: key table and lint for `[providers.claude-plugin]` and `dots.toml` `[provider.claude-plugin] config_dirs` / `discover`.
- `crates/dots-cli/src/providers.rs`: registration of the provider and its config dirs.
- Docs: `docs/providers.md`, `docs/errors.md` (new codes), CHANGELOG.
- Dotfiles (after release): `prismantis`, `markdown-preview`, `ofir-mods` plugins become packages; cswap profiles are found without configuration; `settings.json` keeps `enabledPlugins` (dots now maintains it) and drops or matches `extraKnownMarketplaces`.
