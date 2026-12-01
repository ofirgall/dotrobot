# Changelog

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
