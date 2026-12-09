## 1. Model, lint and settings

- [ ] 1.1 `[providers.claude-plugin]` keys (`plugin`, `marketplace`, `source` with `github` + optional `ref` or `directory`, `min_rev`, `pin_on_commit`) in `dots-model` (`types.rs`, `defs.rs`), forwarded as spec opts in `dots-resolve/src/spec.rs`, and the compat snapshot updated. Verify with a model test loading a github and a directory package.
- [ ] 1.2 Lint: `source` with both or neither kind, `min_rev` on a `directory` source (message names the package and says the owning package carries the minimum), `min_rev` rules from `config-dependency-pins` for `github`, and two packages declaring one `marketplace` with different sources. Verify with one test per rule and the "Conflicting marketplace sources" scenario.
- [ ] 1.3 Config dir discovery: `~/.claude`, `$CLAUDE_CONFIG_DIR`, every dir under the cswap root's `sessions/` (macOS/Windows `~/.claude-swap-backup`; Linux/WSL `$XDG_DATA_HOME/claude-swap`, default `~/.local/share/claude-swap`, plus the legacy root), deduplicated by canonical path; `dots.toml` `[provider.claude-plugin] config_dirs` (paths, globs) and `discover = false`, overridable from the machine config. Verify with tests for "cswap profiles found", "Without cswap", "Discovery off", the Linux XDG root, and a `CLAUDE_CONFIG_DIR` that is one of the profiles (counted once).

## 2. Provider: state

- [ ] 2.1 `crates/dots-providers/src/claude_plugin.rs`: binary lookup (`~/.local/bin/claude`, then `PATH`), availability `Bootstrap(claude-code)`, per-dir `marketplace list --json` and `plugin list --json` with `CLAUDE_CONFIG_DIR`, cached per run, plus `installed_plugins.json` for commits. Record fixtures from the current CLI into the tests. Verify with fixture tests for parsing and the run cache (one call per dir).
- [ ] 2.2 Source normalization (`github:<repo>[@ref]`, `directory:<canonical path>`) and `installed` / `stale_reason` over all dirs: missing in a dir → not installed; registered from another source → stale with `marketplace <name> is registered from <registered> in <dir>, repo wants <declared>`; `step_note` lists the dirs a step changes. Verify with the "Two config dirs, one missing the plugin" and "GitHub to directory" scenarios against fixtures.
- [ ] 2.3 Enablement state and the conflict warning: read `enabledPlugins` and `extraKnownMarketplaces` from each dir's `settings.json`; a dir whose entry differs from `enabled` is stale (`not enabled in <dir>` / `enabled in <dir>, repo disables it`); a conflicting declaration is the warning `claude-marketplace-conflict` (code in `dots-core/src/errors.rs` and `docs/errors.md`). Verify with the "Not enabled" (plan part) and "Settings declare another source" scenarios.

## 3. Provider: actions

- [ ] 3.1 Settings guard: snapshot each listed dir's `settings.json` target before a mutating `claude` call, restore changed bytes after it (writing the link target, never replacing the link), warn `claude-settings-restored`. Verify with a test whose fake `claude` rewrites the settings file: content restored, link intact, warning emitted.
- [ ] 3.2 Install/upgrade per config dir that differs: from cwd `<state>/claude-plugin/scope`, `marketplace add <source> --scope local` (replaces a registration from another source), `plugin install <plugin>@<marketplace> --scope user`, and `plugin update` after a source change; re-read state after. Verify with a recording-runner test of the command sequence per dir, and an end-to-end CLI test with a fake `claude` script that keeps a registry file, asserting the repo's `settings.json` is unchanged when it already enables the plugin ("Linked settings stay unchanged").
- [ ] 3.3 Enable key writer: a format-preserving JSON edit of `enabledPlugins."<plugin>@<marketplace>"` (set or delete), applied once per canonical settings target after the guarded calls, writing through links. Verify with the "Not enabled" (apply part) and "Linked settings in the repo" scenarios: three dirs linking one file give one write and a one-line `git diff`.
- [ ] 3.4 Uninstall: `plugin uninstall` and the enable entry removed in every dir; `marketplace remove --scope local` only when no remaining package declares the marketplace. Verify with the "Last plugin of a marketplace" scenario against the fake `claude`.
- [ ] 3.5 Register the provider in `dots-cli/src/providers.rs` (built in, no `use`), including the forwarding wrapper if one applies, and add `claude-plugin` to the built-in provider list. Verify with the provider-contract "Claude plugin provider" scenario and the provider conformance suite.

## 4. Minimum commit

- [ ] 4.1 `built_commit` (the registry commit of `~/.claude`, else the first config dir found), `commit_contains` / `commit_on_remote` on the mirror of `https://github.com/<repo>`, and `stale_reason` for `min_rev` naming the dir (`built <c> is older than min_rev <m> (<dir>)`). Verify with the "Plugin behind its minimum" scenario using a temp origin as the repo url.
- [ ] 4.2 Upgrade for a `min_rev` miss: `marketplace update <name>` then `plugin update <plugin>@<marketplace>` in that dir, re-read, `min-rev-not-reached` when still behind; unknown (fetch failure) is a warning. Verify with fake-`claude` tests for reached, still behind and fetch failure, and `dots pin --from-build` raising a github plugin's `min_rev`.

## 5. Docs and acceptance

- [ ] 5.1 `docs/providers.md` section for `claude-plugin` (keys, config dir discovery and cswap, `config_dirs` / `discover`, the one settings key dots writes and what it never touches, the conflict warning, `min_rev` on github only), CHANGELOG entry. Verify the examples with `dots lint` on a temp repo.
- [ ] 5.2 Acceptance on the author's Mac: dotfiles get packages for `markdown-preview` (github, `min_rev` + `pin_on_commit`), `prismantis` and the `ofir-mods` plugins as in design.md Migration Plan, no `config_dirs`; `dots plan` lists `~/.claude` and both cswap profiles; `dots apply` brings profile 1 its missing `prismantis`; `claude plugin marketplace list` and `enabledPlugins` in each dir match the packages; `git -C ~/dotfiles status` is clean afterwards; a pushed commit in `~/workspace/personal/claude-markdown-viewer`, installed with `dots upgrade markdown-preview`, raises `min_rev` on the next dotfiles commit.

## Workflow follow-up

- `pin-config-dependencies` is still open (its acceptance task 5.2 on the second machine); archive it before archiving this change, since group 4 builds on its `config-dependency-pins` spec.
