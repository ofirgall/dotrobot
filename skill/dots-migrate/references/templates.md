# Templates

Copy, then adapt. Every key shown here exists in the current `dots`; parsing is strict, so a typo is an error and `dots lint` names it. If you need a key that is not here, check `dots lint` after adding it, and do not keep a key lint rejects.

Run dots through the `d` function from phase 0 (`d() { dots --home "$SCRATCH/home" --machine-config "$SCRATCH/machine.toml" "$@"; }`).

## Scratch `machine.toml` (not committed; lives in `$SCRATCH`)

```toml
schema = 1
root = "/path/to/dotfiles-dots"      # the worktree ($NEW)
profile = "mac"                       # optional: machines/mac.toml in the repo
bundles = ["base", "cli"]             # or leave to the profile
tags = ["work"]
exclude = []

[facts]                               # overrides: only sudo, gui and wsl; os/distro/arch are always detected
# gui = true                          # os, distro and arch overrides do not: lint another OS, do not plan it
```

## `dots.toml`

```toml
schema = 1
name = "me/dotfiles"

[priority]                            # first provider that supports the package AND is available wins
any     = ["cargo", "uv", "npm", "archive", "font", "script"]
macos   = ["brew", "cargo", "uv", "npm", "archive", "font", "script"]   # brew before font: font packages install as casks
debian  = ["apt", "cargo", "uv", "npm", "archive", "font", "script"]
windows = ["winget", "scoop", "cargo", "uv", "npm", "archive", "font", "script"]

[tags]                                # declare tags so typos are caught
remote  = "headless or ssh-only machine: no GUI packages"
work    = "work machine"
sandbox = "docker or CI: no ssh keys, no private repos"

[paths]                               # variables usable in file destinations
app_support = { macos = "~/Library/Application Support", linux = "~/.config", windows = "%APPDATA%" }

[providers]
use = ["gh-ext"]                      # enable bundled definitions: gh-ext, herdr-plugin, pi-package, hyprpm, psmodule
```

## Bundle (`bundles/cli.toml`)

```toml
schema = 1
description = "Terminal tooling"
include = ["base"]
recommended = true                    # offered as a default on a new machine
packages = [
  "ripgrep", "fd", "bat",
  { name = "wiremix", when = 'os = "linux"' },
  { name = "bluetuith", when = 'all(os = "linux", not(tag = "remote"))' },
]
```

## Machine profile (`machines/work-mbp.toml`, committed)

```toml
schema = 1
bundles = ["base", "cli", "mac-desktop", "work"]
tags = ["work"]
exclude = ["spotify"]

[facts]
# sudo = false                        # replaces a ~/.no_sudo_indicator marker file
```

## Packages

Install-only package, brew and apt:

```toml
schema = 1
name = "jq"
bin = "jq"
[providers.brew]
[providers.apt]
```

Package with a different name and binary per provider:

```toml
schema = 1
name = "fd"
bin = "fd"
[providers.brew]
[providers.apt]
name = "fd-find"
bin = "fdfind"
shim = "fd"                           # dots owns ~/.local/bin/fd -> fdfind
[providers.cargo]
name = "fd-find"
```

A Rust CLI: brew and cargo, not apt (apt lags):

```toml
schema = 1
name = "difftastic"
bin = "difft"
[providers.brew]
[providers.cargo]
```

macOS cask plus its config files and a reload hook:

```toml
schema = 1
name = "karabiner"
when = 'os = "macos"'
[providers.brew]
name = "karabiner-elements"
cask = true
[[files]]
src = "karabiner.json"
dst = "~/.config/karabiner/karabiner.json"
[hooks]
post_files = "touch -h ~/.config/karabiner/karabiner.json"
```

Per-OS config, rendered from layers:

```toml
schema = 1
name = "ghostty"
[providers.brew]
cask = true
[[files]]
dst = "~/.config/ghostty/config"
mode = "render"
layers = ["config/common", { src = "config/macos", when = 'os = "macos"' }, { src = "config/linux", when = 'os = "linux"' }]
```

Per-platform destination and an app that writes runtime files (link files, not the directory):

```toml
schema = 1
name = "herdr"
[[files]]
src = "config.toml"
dst = "~/.config/herdr/config.toml"
[[files]]
src = "herdr-256color.terminfo"
mode = "terminfo"
```

An rc file the user owns: an inject block, never a link:

```toml
schema = 1
name = "zsh"
[[files]]
mode = "inject"
src = "zshrc-block.zsh"               # the block; dots manages the marked lines only
dst = "~/.zshrc"
[env]
path = ["~/.local/bin"]
```

A directory to create:

```toml
[[files]]
mode = "dir"
dst = "~/workspace/personal"
```

A release download (replaces `download_latest_release`, go.dev tarballs):

```toml
schema = 1
name = "bluetuith"
[providers.archive]
source = "github:darkhz/bluetuith"
asset = { linux-x86_64 = "bluetuith_.*_Linux_x86_64.tar.gz", macos-aarch64 = "bluetuith_.*_Darwin_arm64.tar.gz" }
bins = ["bluetuith"]
```

A font (release archive through the `font` provider; add a brew cask for macOS if you want brew to own it). Which one wins on macOS is decided by `[priority]`: `brew` before `font` installs the cask; `font` before `brew` copies the files into `~/Library/Fonts`, the same as on Linux and Windows. A font has no moving version, so there is no `version` key in `[providers.font]`:

```toml
schema = 1
name = "font-jetbrains-mono-nerd"
[providers.font]
source = "github:ryanoasis/nerd-fonts"
asset = "JetBrainsMono.tar.xz"
files = ["*.ttf"]
[providers.brew]
name = "font-jetbrains-mono-nerd-font"
cask = true
```

A GitHub CLI extension. The owner/repo is the provider's `name` (what `gh extension list` reports); `"gh-ext"` must be in `[providers] use` in `dots.toml`, and `gh` itself must be a package:

```toml
schema = 1
name = "gh-dash"
[providers.gh-ext]
name = "dlvhdr/gh-dash"
```

An editor extension. The provider needs the editor itself as a package named `vscode` (for a fork, `cursor` or `codium`) in the same repo; without it the plan warns `no-provider-satisfies`:

```toml
# packages/vscode/package.toml
schema = 1
name = "vscode"
bin = "code"
[providers.brew]
name = "visual-studio-code"
cask = true
```

```toml
# packages/vscode-ext-rust-analyzer/package.toml
schema = 1
name = "vscode-ext-rust-analyzer"
[providers.vscode-ext]
name = "rust-lang.rust-analyzer"
# bin = "cursor"                      # for a fork
```

A browser extension. `method = "external"` (the default) works for Chromium browsers only; Firefox needs `method = "policy"` (admin) and plan refuses `external` for it:

```toml
schema = 1
name = "vimium"
[providers.browser-ext]
chrome = "dbepggeogbaibhgnhhndojpepiihcmeb"
browsers = ["chrome"]
# firefox = "{d7742d87-e61d-4b78-b8a1-b469842139fa}"   # then add "firefox" to browsers and set method = "policy"
```

An agent skill:

```toml
schema = 1
name = "my-skill"
[providers.agent-skill]
src = "skill/"                        # dir with SKILL.md inside the package
agents = ["claude", "codex"]
```

A skill that belongs to an app the package also installs (one package, any number of skills):

```toml
schema = 1
name = "herdr-app"
[providers.git]
url = "git@github.com:me/herdr.git"
build = "cargo build --release"
[[skills]]
name = "fork-msg"                     # placed at ~/.claude/skills/fork-msg/
src = "skills/fork-msg"               # default: skills/<name>
agents = ["claude"]                   # default: every agent found on the machine
```

macOS settings and a service:

```toml
schema = 1
name = "macos-defaults"
when = 'os = "macos"'
[[defaults]]
domain = "NSGlobalDomain"
key = "KeyRepeat"
value = 2
[[defaults]]
domain = "com.apple.dock"
key = "autohide"
value = true
restart = ["Dock"]
```

```toml
schema = 1
name = "sketchybar"
when = 'os = "macos"'
[providers.brew]
tap = "felixkratz/formulae"
[service]
name = "sketchybar"
manager = "brew"
enabled = true
running = true
```

The `script` escape hatch (last resort). `check` and `version` are required (or `versionless = true`); `install` is a file in the package dir or shell text:

```toml
schema = 1
name = "go"
bin = "go"
[providers.brew]
[providers.script]
when = 'os = "linux"'
check = "test -x $HOME/.local/go/bin/go"
version = "$HOME/.local/go/bin/go version | awk '{print $3}' | sed 's/^go//'"
install = "install.sh"                # runs with bash; DOTS_OS, DOTS_ARCH, DOTS_PKG_DIR are set
# TODO(dots-migration): replace with an archive provider
[env]
path = ["~/.local/go/bin"]
```

A pinned installer script instead of `curl | sh`:

```toml
[providers.script]
fetch = { url = "https://sh.rustup.rs" }
install = "sh {fetched} -y --no-modify-path"
check = "test -x $HOME/.cargo/bin/rustup"
versionless = true
```

Script rules: scripts run with bash and `set -euo pipefail` prepended (not for a file argument: put it in the file), cwd is the package dir, stdin is `/dev/null` (nothing may prompt), and `DOTS_OS`, `DOTS_ARCH`, `DOTS_DISTRO`, `DOTS_PKG_DIR`, `DOTS_ROOT`, `DOTS_TAGS` are set. Root steps use `needs_root = true`, not an inline `sudo`. After `install` exits 0, `check` must pass or the run records a failure.

A package that must **not** be installed by any provider (a tool the user installs by hand, a manual-only step, a config-only package). Without a `[providers]` table a package is offered to every provider in `[priority]` under its own name, so a bare `name = "homebrew"` becomes `brew install homebrew`. Two safe forms; verify with `d lint` and `d plan <pkg>` (no `+ <pkg>  <provider>` line):

```toml
# packages/homebrew/package.toml: a meta package (no providers, no bin, other content: the manual/ dir below)
schema = 1
name = "homebrew"
description = "Homebrew is installed by hand"
```

```toml
# or, with nothing else in it, forbid every provider explicitly
schema = 1
name = "homebrew"
providers_only = true
```

```markdown
<!-- packages/homebrew/manual/install.md -->
---
id: install-homebrew
title: Install Homebrew
after: install
check: "command -v brew"              # closes the todo once brew exists
---
Run the installer from https://brew.sh, then open a new shell.
```

Do not add `bin` to such a package unless you also give it a real provider: `bin` makes it installable again. If a tool should be installed by a script, use the `script` provider with `install` and a real `check` (below), not this form.

## Manual action (`packages/<pkg>/manual/<id>.md`)

```markdown
---
id: permissions
title: Grant Input Monitoring and Accessibility
when: 'os = "macos"'
after: install                        # install | files | always
check: "pgrep -x karabiner_grabber >/dev/null"   # optional: closes the todo by itself
requires: [logout]                    # logout | reboot | restart-app:<name>
revision: 1                           # bump when the steps change: pending again on every machine
---

1. System Settings > Privacy & Security > Input Monitoring: enable `karabiner_grabber`.
2. Verify: press a remapped key.
```

Account steps (`chsh`, `usermod -aG`) use `after: always` and a `check` such as `id -nG | grep -qw dialout`. dots never changes accounts itself.

## `MIGRATION.md`

See `migration-md.md`.
