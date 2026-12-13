# Changelog

## v1.2.0 (unreleased)

v1.1.0 was never released: its entries ship in v1.2.0, so `requires_dots = ">=1.2"` is the gate for them.

Sharing: take bundles and packages from someone else's dots repo and keep their updates under your control.

- `dots add bundle|pkg <source>:<name>` follows an item from a source: an `[[upstream]]` entry in `dots.toml` and a pinned rev in `dots.lock`, no files copied. `--copy` copies the item into your repo with an `[origin]` instead. `--as` renames, `--exclude <pkg>` leaves a package out, `--no-deps` copies only a bundle's members.
- A preview of what `add` would do on this machine (new, adopt, upgrade, shadow, conflict for packages; new, same, replace, edit, blocked for files) before it asks. Read-only, and `--dry-run` stops there.
- A review of every script, hook, check command and skill that will run, with line counts and a `v` viewer; per-source `trust = "review"` and `scripts = "deny"` (shown as `blocked-by-policy`).
- `dots search <source>` lists a source's bundles and packages. `dots sources` shows how far behind each source is, what changed and what would stop a pull, without touching the network unless `--refresh` is given.
- `dots pull [<source|item>] [--dry-run] [--to <rev>]` moves followed pins (stopping, with the lock unchanged, when an override or patch no longer applies) and three-way merges copies into your edits.
- `dots eject` turns a followed item into your own copy; `dots uneject` turns a copy back into a followed item when every edit can be an override.
- Patch layers on followed files and `dots adopt --as-patch`, applied without fuzz and atomically (`patch-does-not-apply`).
- Integrity: content hashes for followed items in `dots.lock`, author pins (`[integrity]`) that make a pull refuse a changed file, a `dots verify` that checks upstream content, and a warning when a source's history was rewritten.
- `dots try <pkg> --from <source>` trials a package from a source in a worktree.
- `dots ui`: a Sources panel and a "Bundle updates" line on Home, fed by `dots sources --json`; a source that could only be read from its cached copy says so.
- `dots ui` shows category folders in the Packages and Bundles panels as rows with item counts and a needs-attention count; Enter drills in (breadcrumb `Packages › desktop › linux`), "Needs attention" still lists every package from all folders with its category, `/` searches every item below a folder and shows matches flat with their category, and package details show the folder. Packages no bundle on this machine uses are listed dimmed in their folder. `dots status --all --json` gains an additive `path` on each package and bundle (absent for unmanaged and orphan items) and an `unselected` list of repo packages no active bundle reaches. A flat repo looks as before.
- `dots lint` reports a hand-written or malformed `[origin]` (`origin-modified`).
- Forks you build from source: `[providers.git]` takes `dst`, `branch` and `build` (plus `check`, `uninstall`, `shell`, `timeout`). The clone is your working copy: dots clones or adopts it, pulls only when it is clean and on its branch, never resets it, runs `build` in it and records the built commit (`-dirty` with uncommitted changes) as the version. `dots outdated` lists it when the branch moved.
- `[providers.cargo] branch` follows a fork branch (`cargo install --git … --branch …`); `dots outdated` lists the crate when the branch moved.
- `min_rev` (with `pin_on_commit`) on git working copies, cargo git crates (both with `branch`) and script packages (with the new `repo` key): a minimum commit the install must contain. `dots apply` moves a behind install forward with the working-copy rules (`min-rev-not-reached` when it cannot), leaves one that is ahead alone, and warns `min-rev-unchecked` when ancestry cannot be read. `dots pin <pkg> <commit>`, `dots pin --from-build [<pkg>...] [--staged]` (for a pre-commit hook) and `--allow-downgrade` write it; `DOTS_NO_PIN=1` skips one commit. Additive: `dots lint` rejects `min_rev` with `rev` or without `branch`/`repo`.
- `claude-plugin` provider: Claude Code plugins as packages (`plugin`, `marketplace`, `source = { github, ref } | { directory }`, `enabled`, `min_rev`, `pin_on_commit`), installed in every Claude config dir (`~/.claude`, `$CLAUDE_CONFIG_DIR`, every cswap profile; `[provider.claude-plugin] config_dirs` / `discover` override). dots registers the marketplace in a scope of its own, installs and enables the plugin, and changes a user `settings.json` only by the `enabledPlugins` entry (format-preserving, through links); any other change a `claude` command makes to it is restored with `claude-settings-restored`, and a different `extraKnownMarketplaces` source warns `claude-marketplace-conflict`. `min_rev` works for github sources like the other providers (`dots pin --from-build` reads `~/.claude`). Additive.
- Categories: `packages/` and `bundles/` may hold category folders of any depth, purely for organizing. A directory with a `package.toml` is a package, any other directory is a category, and any `*.toml` under `bundles/` is a bundle named by its stem. Names stay the only identity (bundles, `machine.toml`, `dots.lock`, overrides and commands use the bare name), and overrides stay keyed by name. Two items with the same name in different categories are the error `duplicate-name`, naming both paths. Output shows real paths. `dots add --copy` and `dots eject` take `--category <path>`; without it new items go to the category `flat`, and existing items keep their location. To organize a repo, `git mv` the folders, then `dots lint` and `dots plan`; the next apply relinks the moved packages' links without backups or service restarts. `dots log <pkg>` path history stops at the move. `dots pin --from-build --staged` (the pre-commit hook) finds a moved package's `HEAD` copy by name, so a move is not mistaken for a hand edit of `min_rev`. Additive: a flat repo works unchanged.
- A `[[defaults]]` change that macOS blocks because the domain is protected (`com.apple.universalaccess` and others) now says the terminal needs Full Disk Access, instead of passing on `defaults`' misleading "Domain not found" or "Could not write domain".
- `browser-ext` no longer takes an empty user data directory for an installed browser (1Password creates one for Edge), and a browser dropped from `browsers` (or uninstalled) makes the package stale, so apply removes the extension file it wrote there.
- Link watcher, for apps that watch their config folder but do not follow symlinks (FSEvents and inotify report an edit at the real path in the repo, not at the link):
  - `poke = true` on a `link` entry (opt-in, default off) asks dots to bump the link's own timestamp (`lutimes`, no relink) whenever its source changes, so the app sees a change at the link path and reloads. `plan` and `verify` stay clean. `poke` on any other mode is the error `poke-not-link` (load and `dots lint`). Apply records the flag in `files.json` without rewriting the link (additive; the ledger schema is unchanged).
  - `dots watch [--list]` does the watching. It reads `files.json`, watches the real source of every poke link (recursively for folders), ignores `.git/` and editor temp files, groups changes over about 200 ms, and reloads its watch set after `apply` or `use`. `dots watch --list --json` prints `dots/watch@1`. macOS and Linux only.
  - Apply runs it as a background service of dots' own (`dev.dots.watch` LaunchAgent, `dots-watch.service` user unit) while any entry has `poke`, and takes it down when none does. `dots status` shows a `dots watcher` row. If you downgrade dots while it runs, stop it by hand: `launchctl bootout gui/$UID/dev.dots.watch` or `systemctl --user disable --now dots-watch`.
  - Package names starting with `@` are now rejected (`schema-name-mismatch`), because the prefix is reserved for dots' own services.
- A repo whose `requires_dots` this dots does not meet now fails with `dots-too-old` even when it also uses keys this dots does not know (before, the unknown key was reported and the version requirement was never reached). Bump `requires_dots` when the repo starts using a new key.
- New JSON documents `dots/sources@1`, `dots/pull@1`, `dots/eject@1`, `dots/add@1` extended with `preview` and `review` (additive).

## v1.0.1

- A package named in another package's `replaces` is now uninstalled when dots installed it. The plan installs the replacement first, then removes the old copy with the provider that installed it, and shows the removal with its reason (`replaced by neovim`). `--dry-run` shows it, apply confirms it like any other removal, and the journal records it. A copy dots did not install is left alone and the plan says so. This fixes the v1.0.0 known issue below.
- `plan --json` has an optional `replaced` list, and `apply --json` removals an optional `reason` (additive).

## v1.0.0

`dots` describes a machine once (packages, config files, settings) and makes any machine match it. Every change starts with a plan you can read first.

- Supported on macOS and Ubuntu/Debian. Packages come from brew, apt, cargo, uv and more; files are linked or generated; a journal records every run.
- `dots ui` opens a full-screen view of bundles, packages, files, todos and history. Every action is one key away.
- Slow reads (`doctor`, `todo`, `bins`, `which`, outdated checks) are cached. `--refresh` (Ctrl-r in the UI) bypasses the cache.
- Windows is a preview. The winget and scoop providers, the hardlink and junction fallback, `env.ps1`, the Developer Mode hint and the elevated-shell refusal are in the binary, but none of it is verified on a real machine, and CI does not build on Windows yet. Full support is tracked in the OpenSpec change `full-windows-support`.
- Sharing (`add`, `search`, `sources`, `follow`, `pull`) comes in v1.1. The commands exist in `--help` but are not usable yet.

### Known issues

- A package named in another package's `replaces` is dropped from the set but not uninstalled: a copy dots installed earlier stays on the machine. Remove it by hand (for example `brew uninstall vim`). Uninstalling it is planned for v1.0.x.
