## Purpose

Installs Claude Code plugins as ordinary packages through the `claude-plugin` provider, in every Claude config dir of the machine, so that a marketplace source, a plugin's enablement and its minimum commit declared in the repo reach every machine with `dots apply`, while the user's settings file changes only by the plugin's enable key.

## ADDED Requirements

### Requirement: Plugin declaration
`[providers.claude-plugin]` SHALL accept:
- `plugin`: the plugin's name in its marketplace (default: the package name);
- `marketplace`: the marketplace name (REQUIRED);
- `source`: exactly one of `github = "owner/repo"` (with an optional `ref`) or `directory = "<path>"` (`~` expanded), the marketplace's source;
- `min_rev` and `pin_on_commit` for a `github` source, with the meaning the `config-dependency-pins` capability gives them.

#### Scenario: Directory marketplace
- **WHEN** package `question-frame` declares `plugin = "question-frame"`, `marketplace = "ofir-mods"` and `source = { directory = "~/.claude/mods" }`
- **THEN** `dots plan` on a machine without the plugin shows one install step for `question-frame` with provider `claude-plugin`

#### Scenario: GitHub marketplace with a minimum
- **WHEN** package `markdown-preview` declares `marketplace = "claude-markdown-viewer"`, `source = { github = "ofirgall/claude-markdown-viewer" }`, `min_rev = "206f930"` and `pin_on_commit = true`
- **THEN** `dots lint` accepts it

### Requirement: Lint of plugin declarations
`dots lint` SHALL reject a `source` with both or neither of `github` and `directory`, `min_rev` on a `directory` source (naming the package and saying that the package owning that directory carries the minimum), and two packages that declare the same `marketplace` with different sources.

#### Scenario: Minimum on a directory source
- **WHEN** a package declares `source = { directory = "~/.claude/mods" }` and `min_rev = "206f930"`
- **THEN** `dots lint` fails naming the package and `min_rev`

#### Scenario: Conflicting marketplace sources
- **WHEN** two packages declare `marketplace = "ofir-mods"`, one with a `github` source and one with a `directory` source
- **THEN** `dots lint` fails naming both packages and the marketplace

### Requirement: Config dir discovery
The provider SHALL act on every Claude config dir it finds on the machine, without configuration:
- `~/.claude`, the default config dir;
- `$CLAUDE_CONFIG_DIR` when it is set to another directory;
- every cswap profile: each directory under `<cswap root>/sessions/`.

The cswap root SHALL be found as cswap finds it. Every `claude` command dots runs for a dir SHALL run with `CLAUDE_CONFIG_DIR` set to that dir. Dirs that resolve to the same directory SHALL count once.

#### Scenario: cswap on Linux
- **WHEN** a Linux machine has `XDG_DATA_HOME` unset and cswap profiles under `~/.local/share/claude-swap/sessions/`
- **THEN** those profiles are config dirs, and so are any under the legacy `~/.claude-swap-backup/sessions/`

#### Scenario: cswap profiles found
- **WHEN** the machine has `~/.claude` and cswap profiles `~/.claude-swap-backup/sessions/1-a_example.com` and `2-b_example.com`
- **THEN** `dots plan` checks the plugin in all three dirs, with no `dots.toml` setting

#### Scenario: Without cswap
- **WHEN** no cswap root exists and `CLAUDE_CONFIG_DIR` is unset
- **THEN** the provider acts on `~/.claude` only

### Requirement: Config dir overrides
`dots.toml` `[provider.claude-plugin]` SHALL accept `config_dirs` (paths or globs, `~` expanded, existing dirs only) added to the discovered ones, and `discover = false` to use `config_dirs` alone. The machine config SHALL be able to override both.

#### Scenario: Discovery off
- **WHEN** `dots.toml` sets `discover = false` and `config_dirs = ["~/.claude"]` on a machine with cswap profiles
- **THEN** the provider acts on `~/.claude` only

### Requirement: Installed in every config dir
A package SHALL count as installed only when the plugin is installed and its marketplace is registered from the declared source in every config dir. The plan's step SHALL name the dirs it will change.

#### Scenario: Two config dirs, one missing the plugin
- **WHEN** `config_dirs = ["~/.claude", "~/.claude-swap-backup/sessions/*"]` matches `~/.claude` and one profile, and only `~/.claude` has the plugin
- **THEN** `dots plan` shows the install step naming the profile dir, and `dots apply` installs it there and leaves `~/.claude` unchanged

### Requirement: User settings change only by the enable key
dots SHALL change the user settings file (`settings.json`) of a config dir only to set the `enabledPlugins` entry of a package's plugin, leaving every other byte as it was. Marketplace declarations dots makes SHALL go to a settings scope inside a directory dots owns, and every removal SHALL name that scope. When a `claude` command changes a user settings file in any other way, dots SHALL restore its previous content and warn, naming the command and the file.

#### Scenario: Linked settings stay unchanged
- **WHEN** `~/.claude/settings.json` is a link into the repo and `dots apply` registers a marketplace and installs a plugin
- **THEN** the repo's `settings.json` is byte-for-byte unchanged when it already enables the plugin, and `git status` of the repo shows no change

### Requirement: Source changes are re-registered
When a config dir registers the declared `marketplace` from another source, the package SHALL be planned as an upgrade with the reason `marketplace <name> is registered from <registered> in <dir>, repo wants <declared>`. Applying it SHALL remove that registration from dots' scope only, register the declared source and install the plugin, in that dir.

#### Scenario: Directory back to GitHub
- **WHEN** a cswap profile registers `claude-markdown-viewer` from `directory ~/workspace/personal/claude-markdown-viewer` and the package declares `github = "ofirgall/claude-markdown-viewer"`
- **THEN** `dots plan` shows `markdown-preview` as an upgrade with that reason naming the profile dir, and after `dots apply` `claude plugin marketplace list` there shows the GitHub source

### Requirement: Minimum commit of a GitHub plugin
For a `github` source with `min_rev`, the installed commit SHALL be the commit the config dir's registry records for the plugin, ancestry SHALL be read from a repository dots fetches the `github` repo into, and an install whose commit does not contain `min_rev` in some dir SHALL be planned as an upgrade that refreshes the marketplace and updates the plugin in that dir.

#### Scenario: Plugin behind its minimum
- **WHEN** `prismantis` declares `source = { github = "ofirgall/prismantis" }` and `min_rev = "a1b2c3d"`, and `~/.claude` records commit `9f8e7d6`, an ancestor of `a1b2c3d`
- **THEN** `dots plan` shows `prismantis` as an upgrade with the reason `built 9f8e7d6 is older than min_rev a1b2c3d (~/.claude)`

### Requirement: Upgrading a plugin to its minimum
After an upgrade for `min_rev`, a commit that still does not contain `min_rev` SHALL fail with `min-rev-not-reached`, naming the dir and the reached commit. A fetch that fails SHALL make the state unknown (a warning), never satisfied.

#### Scenario: Marketplace tip still behind
- **WHEN** the plugin is updated in `~/.claude` and the recorded commit still does not contain `min_rev`
- **THEN** the action fails with `min-rev-not-reached` naming `~/.claude` and the reached commit

### Requirement: Raising a plugin's minimum
`dots pin --from-build` SHALL read a `claude-plugin` package's built commit from the registry of `~/.claude` (else the first config dir found), with the keep rules of the `config-dependency-pins` capability.

#### Scenario: Newer plugin build
- **WHEN** `prismantis` has `min_rev = "9f8e7d6"`, `pin_on_commit = true`, and `~/.claude` records `a1b2c3d`, a descendant that `origin`'s default branch contains
- **THEN** `dots pin --from-build` writes `min_rev = "a1b2c3d"`

### Requirement: Plugins are enabled
`[providers.claude-plugin]` SHALL accept `enabled` (default `true`). A package SHALL count as installed only when the `enabledPlugins` entry `<plugin>@<marketplace>` in each config dir's settings equals `enabled`; otherwise the plan SHALL show an upgrade with the reason `not enabled in <dir>` (or `enabled in <dir>, repo disables it`). Applying it SHALL set that one entry, preserving the file's formatting, through a link to its target, once per target file.

#### Scenario: Not enabled
- **WHEN** the plugin is installed in `~/.claude` and `enabledPlugins` there does not contain `markdown-preview@claude-markdown-viewer`
- **THEN** `dots plan` shows `markdown-preview` as an upgrade with the reason `not enabled in ~/.claude`, and after `dots apply` the settings file has `"markdown-preview@claude-markdown-viewer": true` and no other change

#### Scenario: Linked settings in the repo
- **WHEN** `~/.claude/settings.json` and both cswap profiles' `settings.json` link to the repo's `packages/claude/settings.json`, which lacks the entry
- **THEN** `dots apply` adds the entry to the repo file once, and `git diff` of the repo shows only that line

### Requirement: Conflicting marketplace declarations
When a config dir's user settings declare the package's `marketplace` in `extraKnownMarketplaces` with a different source, the plan SHALL warn that Claude will drop the marketplace, naming the dir and both sources. dots SHALL NOT change `extraKnownMarketplaces`.

#### Scenario: Settings declare another source
- **WHEN** the repo's `settings.json` declares `claude-markdown-viewer` with a `directory` source and the package declares a `github` source
- **THEN** `dots plan` warns naming the marketplace, the dir and both sources

### Requirement: Removal
Removing a `claude-plugin` package SHALL uninstall the plugin and remove its `enabledPlugins` entry in every config dir. It SHALL remove the marketplace registration from dots' scope only when no remaining package declares that marketplace.

#### Scenario: Last plugin of a marketplace
- **WHEN** `markdown-preview` is the only package with `marketplace = "claude-markdown-viewer"` and it is removed from the bundles
- **THEN** `dots apply` uninstalls the plugin, removes its `enabledPlugins` entry and removes the marketplace registration in every config dir, and makes no other change to the user settings files
