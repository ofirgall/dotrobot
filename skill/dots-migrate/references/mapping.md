# Mapping: old patterns to dots constructs

Use this while converting (phase 4 of `SKILL.md`). Find the row that matches what the old setup does, then take the construct on the right. Templates for the TOML are in `templates.md`. If a row says "script", the script needs a real `check` and `version` (or `versionless = true`).

Always prefer a **real provider** over a script. Providers give you `plan`, `status`, `outdated`, version pins, uninstall and lock entries. A script gives you only what you write into it.

## 1. Links and files

| Old | dots | Notes |
|-----|------|-------|
| dotbot `link: ~/.zshrc: zsh/zshrc`, stow package file, `ln -s repo/x ~/x` | `[[files]]` with `src` and `dst` (default `mode = "link"`) | `git mv` the file into `packages/<tool>/`. The link points into the active root, not the checkout, so worktree switching works. |
| The same link in several configs (common + macOS + Linux YAML) | **one** `[[files]]` entry, with `when` if it only applies on some platforms | Ask: was the platform-only link intended? Do not invent a condition silently; log it. |
| A link whose destination differs per OS (`~/Library/Application Support/x` vs `~/.config/x`) | `dst = { default = "~/.config/x", macos = "{app_support}/x" }` and a `[paths]` variable in `dots.toml` | |
| A link of a whole app directory | A link of the directory **if** the app only reads it. If the app writes runtime files (sockets, logs, sessions, plugin state, caches) into it, link the config files one by one | The old repo's `git status --ignored` shows the runtime junk. See `pitfalls.md`. |
| A file an app saves back to (`settings.json`, `karabiner.json`) | `mode = "link"` (default) | App edits land in the repo, as they did before. |
| Per-OS or per-machine variants of a config, `cp config.macos config`, `config.platform` symlinks | `mode = "render"` with `layers = ["config/common", { src = "config/macos", when = 'os = "macos"' }]`, or `layers = { dir = "config", auto = true }` | Never edit the rendered output: change a layer. If an app edits a rendered file, `dots adopt` pulls the edit back. |
| A config a script generates (merge of common and per-OS files) | a `render` with layers for structured formats; `dots:if` / `@dots(fact.os)@` for text; a script kept as a hook only when real code is needed | See `pitfalls.md` section 9. |
| A config with an include directive of its own (`config-file = ?config.platform`) | Keep the include; link two entries with opposite `when` | Simpler than a render, no new feature needed. |
| A few lines that differ in an otherwise shared text file | `# dots:if os = "macos"` ... `# dots:end` blocks inside the file (the file's own comment leader) | Lint catches unbalanced blocks. |
| `echo 'source ...' >> ~/.zshrc`, "prepend a line to an untracked rc file" | `mode = "inject"` with `src` (the block) and `dst = "~/.zshrc"` | dots owns one marked block and never touches the rest. The user's untracked rc file keeps its other lines. |
| A file that several tools contribute to (`~/.gitconfig` with `[delta]` from the delta package) | `mode = "fragment"` entries with a `priority`; one package owns the base | Only for multi-package composition. For one owner, use link or render. |
| An app that refuses symlinks or replaces them atomically | `mode = "copy"` | dots tracks the hash. |
| `mkdir -p ~/workspace/personal`, dotbot `create:` | `mode = "dir"`, `dst = "~/workspace/personal"` | |
| `ln -s ~/.config/app/file <repo>/file` (a link in the repo to a file the app writes) | `mode = "reverse"`, `src` = the path in the package, `dst` = the app's file | dots owns the link in the repo, never the app's file. |
| `tic -x file.terminfo` | `mode = "terminfo"` (`dst` defaults to `~/.terminfo`) | `ok` when `infocmp -x <name>` matches. |
| Machine-local untracked file the old repo expects (`~/secrets.zsh`, `~/.git_work`) | **Nothing.** Do not declare it. Guard the `source` line (`[[ -f ... ]] && source ...`) | Never read it, never commit it. See `pitfalls.md`. |
| Git submodule inside the repo | Keep it a submodule, moved inside the package directory that links it | `[[files]] mode = "git"` is in the file-modes list of the spec but this build rejects it as not implemented; the `git` provider clones into dots' own data dir, not to a destination you choose. Check `dots lint` before trusting either. |
| A plain `git clone` of a plugin repo into `~/...` (tpm, shaders, zinit) | A `script` package: `install = "git clone ..."`, `check = "test -d ~/path/.git"`, `versionless = true`, with a `TODO(dots-migration)` open item | Only until `git` file mode lands. |

## 2. Installing software

| Old | dots | Notes |
|-----|------|-------|
| `brew install x`, Brewfile `brew "x"` | package `x` with `[providers.brew]` (empty table = defaults) | One package per formula. |
| `brew install --cask x`, Brewfile `cask "x"` | `[providers.brew]` with `cask = true` | On macOS only, add `when = 'os = "macos"'` to the package or its provider table. |
| `brew tap a/b` + install | `[providers.brew]` with `tap = "a/b"` | |
| `mas install <id>` | `[providers.mas]` with `id = "<app store id>"` | macOS only. Cannot uninstall or pin. |
| `apt install x` | `[providers.apt]`; add `name = "..."` when the apt name differs, `bin = "..."` and `shim = "..."` when the binary is named differently (Debian `fd-find` ships `fdfind`) | Root needed: a plain `apply` skips sudo steps and lists them; `--with-sudo` runs them. |
| `add-apt-repository ppa:x/y` | `[providers.apt]` with `repo = { ppa = "x/y" }` | |
| apt repo with keyring + `sources.list.d` lines | `repo = { url = "...", suite = "...", components = ["main"], key = "<key url>", fingerprint = "..." }`; flat repos use `flat = true` | Never `apt-key`. A key that does not match the fingerprint is refused. Optional `pin = { origin = "...", priority = 1000 }`. |
| `winget install --id X` | `[providers.winget]` with `id = "Publisher.App"` | Installer arguments: `installer_override`, `args`. |
| `scoop install x` | `[providers.scoop]`; `bucket` or `bucket_url` for a bucket scoop does not know | |
| `cargo install x`, `--locked`, `--features a` | `[providers.cargo]` with `locked`, `features = ["a"]` | `locked` defaults to true; `locked = false` for crates whose lockfile no longer builds. |
| `cargo install --git URL` / `--path dir` | `[providers.cargo]` with `git`/`rev` or `path` (relative to the package dir) | |
| `pip install x`, `pipx install x` | package with `[providers.uv]` (a `uv tool`, isolated venv) | `pip install --break-system-packages` is never the answer. |
| `pip install` of a library a script needs | `[providers.uv]` with `kind = "venv"` and `requirements = "requirements.txt"` (a venv under `~/.local/share/dots/venvs/<name>`; the system `python3` will not see it) | `kind = "lib"`, `python = "system"` fails on externally managed Pythons (PEP 668: `uv pip install --system` is refused); see `pitfalls.md` section 3. Lint does not warn. |
| `pip install git+ssh://...`, `uv tool install --from` | `[providers.uv]` with `git = "..."` or `path = "..."` | Private repos: add `when = 'not(tag = "sandbox")'`. |
| `npm install -g x`, `bun add -g` | `[providers.npm]` | The global prefix is managed by dots. Needs `node` as a dependency (`requires`). |
| `go install`, `gem install`, other managers dots has no provider for | A custom declarative provider in `dots.toml` `[providers.<id>]` (a table with `installed`, `install`, ...) or a `script` as a last resort | Look at the bundled definitions first. |
| `download_latest_release`, `wget .../releases/download/...`, `curl -L ... | tar xz`, go.dev or ziglang tarballs | `[providers.archive]` (alias `github-release`): `source = "github:owner/repo"` + `asset` (regex, or a table keyed `<os>-<arch>`), or `url` with `{version}`, `{os}`, `{arch}` placeholders; `sha256`, `latest`, `extract`, `bins` | Checksums are verified; with none published the hash is recorded on first install and a later republished asset is refused. Installs to the user's home, no sudo (except a `.deb`). |
| `.deb` download + `dpkg -i` | `archive` with a `.deb` asset | Needs root. |
| `curl -fsSL https://x/install.sh | sh` | `[providers.script]` with `fetch = { url = "...", sha256 = "..." }` and `install = "sh {fetched} ..."`, plus a `check` | `sha256` optional: recorded in `dots.lock` on first use. An unpinned `curl | sh` in a script is a lint warning. |
| Source build (`make install`, zig build, a git clone + compile) | `script` with `install`, a real `check`, `version` | Mark the package `needs_root = true` on the script if it runs `sudo`; do not hide `sudo` inside the script. |
| `code --install-extension a.b` loop | one `[providers.vscode-ext]` package per extension (name = `publisher.name`); `bin = "cursor"` or `"codium"` for forks | One batched read for all of them. |
| `.vsix` from a release | an `archive` package with a `.vsix` asset (it hands off to `vscode-ext`) | |
| Chrome/Firefox extension installed by hand or by a script | `[providers.browser-ext]` with `chrome`, `firefox`, ... ids; `method = "external"` or `"policy"` | Installs on the browser's next launch; usually raises a manual "enable in browser" action that closes itself. Settings inside the extension stay a manual action. |
| Fonts: nerd-fonts tarballs, `font-*` casks, a Windows font registry loop | a `font` package: `[providers.font]` with `source = "github:owner/repo"`, `asset`, `files = ["*.ttf"]` (no `version` key there); optionally also `[providers.brew]` with `cask = true` for macOS | Put `font` in `[priority]`. On macOS, `brew` before `font` installs the cask (brew owns upgrades, but a cask can collide with fonts already in `~/Library/Fonts`); `font` before `brew` installs the same files on every OS, which is simpler to reason about. One `fc-cache` per run on Linux. |
| `gh extension install owner/repo` | package `gh-dash` with `[providers.gh-ext]` and `name = "owner/repo"` (the native name is `owner/repo`, which is what `gh extension list` reports); add `"gh-ext"` to `[providers] use` in `dots.toml` | Bundled definition. Without `name`, the installed check looks for the package name and never sees the extension. |
| `herdr plugin install`, `pi install`, `hyprpm add`, `Install-Module` | `[providers.herdr-plugin]`, `pi-package`, `hyprpm`, `psmodule`, each listed in `[providers] use` | Bundled definitions. Any build step they run is code on the machine. |
| Agent skills copied or linked into `~/.claude/skills`, `~/.codex/skills` | one `[[skills]]` entry per skill (`name`, `src` default `skills/<name>`, optional `agents = ["claude", "codex"]`) in the package that owns the app, or `[providers.agent-skill]` with `src = "skill/"` for a package that is only one skill | Skill files are integrity-enforced: a manual edit shows as `tampered`. A skill name is one path component, and two packages cannot place the same name for the same agent. `agent-skill` never installs anything, so do not put it next to a real provider. |
| `chsh -s zsh`, `usermod -aG dialout`, "grant permission in System Settings" | a manual action `manual/<id>.md` with a `check` where one is possible (`getent passwd`/`dscl`, `id -nG \| grep -qw dialout`) and `requires: [logout]` | dots never changes accounts itself. Do not use `newgrp`: it hangs non-interactive runs. |
| `git submodule update --init --recursive` | Drop. A checkout with submodules is the repo's job (clone `--recursive`). Log the drop. | |
| `source ~/.cargo/env`, `eval "$(brew shellenv)"`, `export PATH=...` in install scripts | `[env] path = [...]` / `vars = {...}` on the package that owns the tool | dots generates one env file and one marked block in the shell rc. Provider bins are already on `PATH` during runs. |

## 3. Settings, services, hooks

| Old | dots | Notes |
|-----|------|-------|
| `defaults write NSGlobalDomain KeyRepeat -int 2` | `[[defaults]]` with `domain`, `key`, `value` (TOML types), optional `restart = ["Dock"]`, `root = true` for sudo | The type comes from the TOML value (see below). A dotted `key` edits one entry of a dict. Values are checked for drift. |
| `killall Dock` after `defaults write` | `restart = ["Dock"]` on the entry | One restart per run. |
| `reg add`, `Set-ItemProperty` | `[[registry]]` with `key`, `name`, `type`, `value` | Windows. |
| `xdg-mime default`, `xdg-settings set` | `[[xdg]]` with `mime`, `app`, or `setting`, `value` | Linux. |
| `brew services start x`, `systemctl --user enable --now x`, login items, Startup-folder copies | `[service]` with `name`, `manager`, `enabled`, `running` | |
| `open -a App` after install, `touch -h file` to reload an app, "run X after install" | `[hooks]` with `post_install` or `post_files` (idempotent, runs only when its trigger changed) | Preferred over a script package whose only job is to run a command. |
| `pmset`, `mdutil`, other root-only one-offs with no declarative form | a `script` with `needs_root = true` and a real check | |

**`defaults` value forms.** The TOML type is the written type, so match what the old `defaults write` flag said:

| `defaults write` | TOML `value` |
|---|---|
| `-bool true` / `YES` | `true` (a TOML bool; `1` would write an int) |
| `-int 2` | `2` (an int; `true` would write a bool) |
| `-float 0.5` | `0.5` (a float; write `1.0`, not `1`, for a float 1) |
| `-string x` | `"x"` |
| `-array a b` | `["a", "b"]` |
| `-dict k v ...` | `{ k = "v", n = 1 }` (an inline table) |
| `write dom Outer -dict-add Inner -dict ...` | `key = "Outer.Inner"` (dotted key edits one entry), `value = { enabled = false }` |

```toml
[[defaults]]
domain = "com.apple.finder"
key = "FXPreferredViewStyle"
value = "Nlsv"
[[defaults]]
domain = "com.apple.dock"
key = "persistent-apps"
value = []                              # an empty array
[[defaults]]
domain = "com.apple.symbolichotkeys"
key = "AppleSymbolicHotKeys.64"         # one entry of a dict
value = { enabled = false }
```
Check each against `defaults read-type <domain> <key>` on a machine that has it (read-only). A bool stored as `1` by an old script is an int: keep `1`.

## 4. The shell entry points

| Old | dots |
|-----|------|
| `install`, `install.sh`, `bootstrap` (the thing the user runs on a new machine) | `dots init --from <repo-url>` (clones the repo, picks the profile, writes `machine.toml`; it does not apply) then `dots apply`. Document it in the repo README. Delete the old script (and the Brewfile) only at the end, once every line is mapped (phase 7, step 8). `dots init` with no `--from` only scaffolds an empty repo, which is not needed when migrating. |
| `Brewfile` | One row per line: `brew "x"` to a brew package; `cask "x"` to `cask = true`; `tap "a/b"` to `tap = "a/b"` on the package that needs it; `mas "App", id: 123` to `[providers.mas] id = "123"`; `vscode "a.b"` to a `vscode-ext` package; `brew bundle` (the command that applies it) to nothing, because `dots apply` replaces it. Tick every line off in `MIGRATION.md` section 2.2, then delete the Brewfile on the branch. |
| `Makefile` targets that run install scripts | Thin `plan`/`apply` targets, or delete. |
| A README "manual steps" section, `MANUAL.md` | one `manual/*.md` per step under the package that owns it, with `id`, `title`, `when`, `after`, optional `check`, `requires`, `revision` |
| Marker files (`~/.remote_indicator`, `~/.no_sudo_indicator`) | tags (`remote`) and facts (`[facts] sudo = false` in the profile) |
| One branch per machine | machine profiles `machines/<name>.toml`, selected by hostname or `profile = ...` |

## 5. Choosing between two candidates

- **Link or render?** Link unless the file differs per OS or machine, or needs settings. A link is simplest, and app edits land in the repo.
- **One package or many?** One package per tool, including its config, env, manual steps and hooks. Do not make "config" packages separate from the tool, unless several tools share one config.
- **Bundle or profile?** A bundle is a purpose (`cli`, `dev`). A profile is a machine (which bundles, which tags). Marker files and branches become profiles.
- **Provider order on one package.** List every provider the tool supports (brew and apt, brew and cargo). `[priority]` in `dots.toml` picks per platform. Do not list `apt` for tools whose apt version lags far behind; list `brew` and `cargo`.
- **Script or manual action?** If it can be automated and has a testable end state, a package with a check. If a human must click, a manual action.
