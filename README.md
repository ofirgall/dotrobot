<div align="center">

# dotrobot

**Describe your machine once: packages, config files and settings. `dots` shows a plan, applies it on macOS and Ubuntu/Debian (Windows is a preview), and keeps a record.**

<sub>repo: <code>dotrobot</code> · CLI: <code>dots</code> · single Rust binary · macOS, Linux & Windows (preview) · MIT</sub>

</div>

`dots` keeps your tools, their config files and their settings in one repo, and makes any machine match it. It installs software with the package managers you already have (brew, apt, cargo, uv, winget and more), links or generates your configs, and tracks what it did. Every change starts with a plan you can read before anything runs. Checksums catch files that changed behind its back, a journal records every run, and a worktree lets you try a change and switch back. Design docs: [ARCHITECTURE.md](ARCHITECTURE.md) and [UX.md](UX.md).

## Install

```sh
curl -fsSL https://raw.githubusercontent.com/ofirgall/dotrobot/main/install.sh | sh
```

On Windows (a preview in v1.0.0, see [Windows](#windows-preview)), in PowerShell:

```powershell
irm https://raw.githubusercontent.com/ofirgall/dotrobot/main/install.ps1 | iex
```

The installer downloads the release binary for your OS, checks its SHA-256 and puts `dots` in `~/.local/bin` (`DOTS_INSTALL_DIR` changes that, `DOTS_VERSION` picks a release). From source instead:

```sh
cargo install --git https://github.com/ofirgall/dotrobot dots-cli
```

## Windows (preview)

In v1.0.0 Windows is a preview. It works: winget and scoop packages, links (with a hardlink or junction fallback when symlinks are refused), `env.ps1`, a Developer Mode hint in `dots doctor`, and a refusal to run from an elevated shell when that would break links. It is not verified yet. CI does not build on Windows, and the code has not been run on a real machine, so expect rough edges. macOS and Ubuntu/Debian are the supported platforms. Reports are welcome. Full Windows support is the OpenSpec change `full-windows-support`; see the roadmap.

## Quick start

Create a repo (default `~/dotfiles`). `dots init` asks a few questions, and Enter takes the recommended answer:

<!-- golden: init -->
```console
$ dots init --defaults      # or plain `dots init` to answer the questions
```

A package is a directory with a `package.toml`. This one links one config file:

```toml
# ~/dotfiles/packages/ripgrep/package.toml
schema = 1
name = "ripgrep"

[[files]]
src = "ripgreprc"            # packages/ripgrep/ripgreprc in the repo
dst = "~/.ripgreprc"
```

To install the tool too, name the providers that can. Add a `name` or `bin` only where it differs from the package name:

```toml
[providers.brew]
[providers.apt]
[providers.winget]
name = "BurntSushi.ripgrep.MSVC"
```

Put the package in a bundle, and select the bundle for this machine (`bundles = ["base"]` in the `machine.toml` that `init` printed):

```toml
# ~/dotfiles/bundles/base.toml
schema = 1
packages = ["ripgrep"]
```

Then look at what would happen, and do it:

<!-- golden: quickstart-plan -->
```console
$ dots plan
 Plan   1 file change

 Files

   +  ~/.ripgreprc  link  → packages/ripgrep/ripgreprc

   → dots apply
```

<!-- golden: quickstart-apply -->
```console
$ dots apply
```

Run `dots lint` after editing the repo; it names typos in keys, tags and settings.

## Core concepts

- **Package**: one tool. How to install it per OS, its config files, its settings and its manual steps. A directory under `packages/`.
- **Bundle**: a named list of packages (and other bundles), in `bundles/<name>.toml`.
- **Categories**: folders you add under `packages/` and `bundles/` to keep a big repo tidy, such as `packages/dev/rust/cargo-nextest/`. A directory with a `package.toml` is a package; any other directory is a category. Any `*.toml` under `bundles/`, at any depth, is a bundle named by its file stem. Categories are only for you: names are the only identity, so bundles, `machine.toml`, `dots.lock`, overrides and every command use the bare name. Two packages (or two bundles) with the same name in different categories are a `duplicate-name` error that names both paths. New items from `dots add --copy` and `dots eject` go to the category `flat` unless you pass `--category <path>`. To organize a repo you already have, move things with plain `git mv packages/<name> packages/<category>/<name>`, then run `dots lint` and `dots plan`. The plan only relinks the moved packages' own links, with no backups and no service restarts; the next `dots apply` does that. `dots log <pkg>` follows a package by path, so its history stops at the move; commits made by `dots` are still found. Commit the move on its own.
- **Machine and profile**: each machine has a `machine.toml` (not in the repo) that selects bundles, tags and excluded packages. A profile (`machines/<name>.toml` in the repo) is the same thing committed, so several machines can share it. `dots facts` shows what was detected: OS, distro, architecture, WSL, sudo, GUI.
- **Platform rules**: anything can have sections that go from general to specific, `linux › debian › ubuntu › ubuntu-22.04` (plus architecture and WSL). `[platform.ubuntu]` covers every Ubuntu, `[platform."ubuntu-22.04"]` just that release, and the most specific wins.
- **Providers**: `dots` drives brew, apt, cargo, uv, npm, winget, scoop, mas, GitHub releases and archives (`archive`), fonts, VS Code extensions, browser extensions, agent skills, Claude Code plugins (`claude-plugin`), git repos and a package's own `script`. You can declare your own in `dots.toml`. The first provider in your priority list that supports the package and is available wins, so one package uses brew on a Mac and apt on Ubuntu (or cargo, when you have no sudo).
- **Files** have a mode: `link` (the default: the file in the repo is the config), `copy`, `render` (built from layers, settings and conditions), `inject` (one managed block inside a file you own, like `~/.zshrc`), `fragment` (several packages contribute to one file), `dir`, `terminfo` and `reverse` (a link in the repo to a file the app owns, like a generated `AGENTS.md`). Existing files are backed up before they are replaced, and `dots restore <run-id>` puts them back. An app that watches its config folder but does not follow symlinks will miss edits made behind a `link`. Add `poke = true` to that entry (opt-in, default `false`, `link` only) and `dots watch` bumps the link's own timestamp whenever its source changes, without relinking anything. Keep it on config-only sources, because every write the app makes inside the folder pokes the link again. Using `poke` on another mode is a `poke-not-link` error. `dots apply` runs `dots watch` for you as a background service (a launchd agent or a `systemd --user` unit) while any entry has `poke`; `dots status` shows it as `dots watcher`, and macOS logs to `~/.local/state/dots/logs/watch.log` (see `docs/commands.md` for stopping it by hand).
- **Settings**: typed knobs a package declares, such as `font_size`, each with a recommended default. `dots config set <pkg>.<key> <value>` sets one for this machine, `dots config list` shows them and `dots config explain` says where a value comes from.
- **Overrides**: change a package, a bundle or a file without editing it, for this machine (`~/.config/dots/`) or for all of them (`overrides/` in the repo). `dots override list` shows them.
- **Editing**: `dots edit <target>` opens the file behind a name in `$VISUAL` (else `$EDITOR`, else `vi`): a package (`ghostty`), one of its files (`ghostty:config/macos`), a bundle, an override address (`pkg:ghostty`), a manual action (`karabiner/permissions`) or `machine`. `--json` prints the file and its `sha` instead, and `--write --expect <sha|none>` saves new content from stdin only if the file still has that `sha`, then reports lint problems in the saved file. Details in `docs/commands.md`.
- **Manual actions**: steps a human has to do, such as granting a macOS permission. A package keeps them in `manual/*.md`. They show up in `dots todo`, and `dots todo check` completes the ones that can verify themselves.
- **Lock and versions**: `dots.lock` records what was installed. `dots outdated` lists newer versions, `dots upgrade` moves to them, and `dots pin <pkg> <version>` holds one back. A fork you build from source can declare `min_rev`, the commit your config needs: `apply` moves a build that is behind forward, and `dots pin --from-build --staged` in a pre-commit hook raises it for you.
- **Integrity**: every file `dots` places has a SHA-256. `dots verify` recomputes them and reports drift. If an app rewrites a managed file, `dots adopt <path>` brings the edit back into the repo.
- **History**: `dots log` shows every change on this machine with the repo commit it ran from. `dots why <pkg>` explains why something is installed.
- **Try and use**: `dots try` makes a worktree to experiment in, and `dots use` switches the machine between roots. See below.

### Sudo is opt-in

A plain `dots apply` never asks for a password and never runs a sudo step. It applies everything else, skips what depends on a skipped step, and ends with a warning that lists what it skipped. Skipped steps are not failures (exit code 0), and the next plain apply warns again.

- `dots apply --with-sudo`: everything, password once at the start.
- `dots apply --sudo-only`: only the sudo steps.

Without a terminal (`--no-input`, `--json`, piped output, a script, the web UI), dots can't prompt for the password. `--with-sudo` and `--sudo-only` then work in this order:

1. A cached sudo credential (`sudo -n true`) is used silently.
2. Otherwise sudo's askpass mechanism shows a password dialog: your own `SUDO_ASKPASS` program if it is set, else dots' helper (the macOS system dialog; zenity, kdialog or ssh-askpass on Linux with a desktop session). The password goes from the dialog straight to sudo; it never passes through dots, its logs or its output.
3. With no way to ask (no desktop session or dialog program) or a cancelled dialog, the sudo steps and what depends on them are skipped, not failed. The run ends with the warning `sudo-unavailable` or `sudo-declined`, hints `dots apply --sudo-only` (or `dots upgrade --sudo-only`) to run in a terminal, and exits 0. In these runs sudo never prompts on a controlling terminal.

`--json` reports how root was obtained in `data.sudo_auth` (`method`: `cached`, `terminal`, `askpass` or null; `authorized`).

`dots upgrade` takes the same two flags. A step needs sudo when its provider runs as root (apt), when a script declares `needs_root = true`, when it is a `root = true` system setting, or when its package declares `requires_sudo = true`. `dots plan` marks and counts these steps.

### Settings

<!-- golden: config-set -->
```console
$ dots config set delta.side_by_side true    # a knob the delta package declares; this machine only
$ dots apply
```

### Configs that adapt

```ini
# packages/ghostty/config
font-size = @dots(setting.font_size)@

# dots:if os = "macos"
macos-option-as-alt = true
# dots:end
```

That is the whole template language. It lives in comments, so the file stays valid in its own format.

### Try a change without risking your setup

<!-- golden: try -->
```console
$ dots try zellij                  # a worktree on branch try/zellij, active at once
$ dots diff main..try-zellij       # what would change between the two, applying nothing
$ dots use main                    # switch back; links only the trial had are removed
```

Your links go through one pointer, so switching roots is a single atomic swap: files the two roots share are never touched. Software a trial installed is not removed silently: when you leave, `dots` asks per package whether to **remove** it, **keep** it (it shows as an orphan) or **adopt** it into the root you are going to.

### One screen for the whole machine

<!-- golden: dashboard -->
```console
$ dots
 dots  ~/dotfiles · main @ f452241 · work-mbp · macOS arm64

 ▲ 3 things need attention
   ↑ 3 updates available        bottom, delta, yazi        → dots upgrade
   ✎ 1 config changed by app    ~/.claude/settings.json    → dots adopt ~/.claude/settings.json
   ○ 2 manual steps left        karabiner permissions, …   → dots todo

   ✓ 64 packages · 86 files ok
```

Every problem comes with the command that fixes it.

Prefer to browse? `dots ui` opens a full-screen view of the same data (bundles, packages and what needs them, files, todos, history), with every action one key away and the command it runs shown in the status bar. In a repo with [categories](#core-concepts), the Packages and Bundles lists show the folders with counts; Enter opens one, and `/` searches every item below it. Set `home = "ui"` in `~/.config/dots/ui.toml` to make a bare `dots` open it. Scripts and agents keep using the commands and `--json`; to follow an `apply`, `upgrade`, `restore` or `todo check` while it runs, use `--events` ([docs/events.md](docs/events.md)). See [UX.md](UX.md) and [docs/commands.md](docs/commands.md).

### In a browser

`dots web` serves the same data as a page in your browser, on this machine only. It starts a local server, prints its address and opens it. Run it again and it opens the server that is already running.

```sh
dots web                  # open the page on a free port
dots web --port 7979      # listen on a fixed port
dots web --no-open        # print the address and leave the browser alone
```

Requirements: [Bun](https://bun.sh) 1.2 or newer on your `PATH`. Only `dots web` needs it; without it the command stops with `bun-missing` and says how to install Bun (`bun-too-old` names the version it found). The page itself is inside the `dots` binary. When you build `dots` from source, the build packs it if Bun is installed; set `DOTS_WEB_SKIP=1` to leave it out (then `dots web` reports `web-not-built`). `dots web` has no `--json` output: use `dots status --json` for the data.

Editing: every Edit button offers **Edit here** (an editor in the page, saved through `dots edit`) and **Open in editor**. Set which one the button does, and your editor, in `~/.config/dots/ui.toml`:

```toml
[web]
edit = "here"            # or "external": the Edit button opens your editor instead
editor = "code"          # the command for Open in editor; the file path is added last
```

Without `editor`, Open in editor uses the system's default app for text files (`open -t` on macOS, `xdg-open` on Linux). `$EDITOR` and `$VISUAL` are not used: they usually name terminal editors, which cannot open without a terminal, and that is what Edit here is for. The editor command does not need to wait for the window to close (no `--wait`), because `dots web` creates a missing file from its scaffold before starting it. The command is split into words like a shell would, but no shell runs, so quote arguments with spaces and do not expect `~` or `$VAR` expansion.

How it is kept private:

- The server listens on `127.0.0.1` only. Requests whose `Host` or `Origin` is not that address are refused, so another site you have open cannot talk to it.
- Every launch makes a new random token. It reaches the page in the address fragment (`#t=...`), which browsers never send over the network, and the page removes it from the address bar. Data requests without it are refused. The token is handed to the server through a pipe, not on its command line.
- Actions are `POST` requests that run only an allowlist of `dots` commands, never through a shell.
- Pages are served with a strict Content-Security-Policy (no inline scripts, no outside sources).

## Coming from another tool

If you have dotfiles managed by dotbot, stow, chezmoi, an install script or a Brewfile, the way in is the migration skill. There is no `dots import` command.

```sh
dots skill install dots-migrate
```

Then point your coding agent at your dotfiles directory and ask it to migrate. The skill works on a `migrate-to-dots` branch in a git worktree, so your checkout and your machine are untouched. It backs up before every delete, turns links, shell steps and installs into packages and bundles, keeps its decisions in `MIGRATION.md`, checks the result with `dots plan` and `dots status`, and ends with a checklist for switching each machine over.

## Agent skills

```sh
dots skill install           # every bundled skill, for each agent found on this machine
dots skill install dots      # only the `dots` skill
dots skill list              # what is bundled and where it is installed
```

The `dots` skill teaches a coding agent the repo layout, where a change belongs (this machine or all of them) and how to debug a setup, so it can add a tool or fix a config for you. `--agent <id>` picks the agents.

To ship a skill of your own, put it in a package. A package that builds an app can place the app's skills next to it with `[[skills]]`; a package that is only a skill can use `[providers.agent-skill]`:

```toml
# packages/herdr-app/package.toml
schema = 1
name = "herdr-app"

[providers.git]
url    = "git@github.com:me/herdr.git"
build  = "cargo build --release"

[[skills]]
name   = "fork-msg"                  # placed at ~/.claude/skills/fork-msg/; its files are in skills/fork-msg/
agents = ["claude"]                  # default: every agent found on this machine
```

Change one skill without touching the package: `[skills.fork-msg.frontmatter] disable-model-invocation = true` in an override, or drop it with `[skills.fork-msg] remove = true`. A skill's files are protected like any other (an edit shows as `tampered`, and the next apply restores it). Two packages that place the same skill name for the same agent are an error naming both, and neither is placed.

Skills from a repo you follow are not placed until you accept their exact content. `dots add`, `dots pull` and `dots try` show each skill (agents, final frontmatter, every file) and ask, default no; `--yes` never answers it, `--accept-skills` accepts what the run shows. Without a terminal a skill is held and its package still installs, with a warning naming `dots skill accept <item>`. Read first, then accept: `dots add pkg friend/dots:app --dry-run --json` lists each skill with its hash and text. A pull that would change a skill you accepted shows the diff and stops unless you accept it. The acceptance is a row in `dots.lock`, so your other machines place the skill without asking. `skills = "deny"` on an `[[upstream]]` keeps a source's skills off the machine. An accepted script or hook can still write a skill itself: dots does not sandbox code you let run. See [Skills from a followed source](docs/commands.md#skills-from-a-followed-source).

## Shell completions

```sh
eval "$(dots completions zsh)"                            # zsh, in ~/.zshrc
eval "$(dots completions bash)"                           # bash, in ~/.bashrc
dots completions fish | source                            # fish, in config.fish
dots completions pwsh | Out-String | Invoke-Expression    # PowerShell, in $PROFILE
```

They complete commands, flags, and your repo's packages, bundles, settings and todo ids.

## Sharing

Take bundles and packages from someone else's dots repo, and keep their updates under your control. A source is `owner/repo` on GitHub, any git URL, or a local path.

<!-- golden-skip: add-bundle | v1.1 | needs a remote source; covered by crates/dots-cli/tests/add.rs and add_preview.rs -->
```console
$ dots search ofirgall/dotfiles          # list their bundles and packages
$ dots add bundle ofirgall/dotfiles:cli  # follow a bundle (the default)
$ dots add pkg ofirgall/dotfiles:yazi --copy   # or take your own copy of one package
```

`add` shows what would happen on this machine before it asks: which packages are new, which you already have (adopted, nothing is reinstalled), which would shadow a binary already on `PATH` (`--exclude <pkg>` leaves it out), and which files would replace one of yours (shown as a diff, and backed up first). It also lists every script, hook, check and skill that will run, with line counts and a `v` key to read each one. `--dry-run` stops after the preview.

- **Follow** (default): their repo is pinned at a commit in your `dots.lock`, nothing is copied into your repo, and your changes live in small overrides (or patches) on top.
- **Copy** (`--copy`): the files are copied into your repo with an `[origin]` note. The copy has no runtime dependency on the source.

<!-- golden-skip: pull | v1.1 | needs a remote source; covered by crates/dots-cli/tests/pull.rs -->
```console
$ dots sources                           # how far behind each source is, no network
$ dots sources --refresh                 # fetch first
$ dots pull                              # weeks later: bring in their changes
$ dots pull ofirgall --dry-run           # what would change, changed scripts first
$ dots pull ofirgall --to 3f2a9c1        # pin to a specific commit (older is fine)
```

A pull moves the pin only if your overrides and patches still apply to the new content; otherwise it stops and `dots.lock` stays as it was. Only code that changed since you last accepted it is shown for review. For a copy, `pull` merges their changes into your edits and leaves standard conflict markers where both changed the same lines.

<!-- golden-skip: eject | v1.1 | needs a followed source; covered by crates/dots-cli/tests/eject.rs, patch_layers.rs and source_integrity.rs -->
```console
$ dots eject ofirgall:ghostty            # make a followed package your own copy
$ dots uneject ghostty                   # go back to following, if your edits can be overrides
$ dots adopt --as-patch ~/.config/ghostty/config   # keep a local edit of a followed file as a patch
$ dots try ghostty --from ofirgall       # trial a package from a source in a worktree
```

Per source you can set `trust = "review"` (confirm changed code on every pull) and `scripts = "deny"` (no script packages, hooks or render-time commands from that source). `dots verify` checks that what a source brought in still matches `dots.lock`, and authors can pin a file or a tree to a hash. See [docs/commands.md](docs/commands.md) for the details.

<details>
<summary><b>FAQ</b>: existing files · uninstall · git · checksums · secrets</summary>

**What happens to my existing files?** Any file `dots` would replace is backed up first, and the plan says so before you confirm. `dots restore <run-id>` puts the backup back.

**Uninstall?** `dots remove <pkg>` uninstalls the package and deletes only the files `dots` created. `apply` is idempotent: rerunning it does only what the plan shows.

**Is it git under the hood?** Your dotfiles repo is a plain git repo, and you make the commits. Per-machine state (what is installed and linked on this machine, plus the journal) stays out of git on purpose. Commands that change the repo take `--commit` if you want `dots` to commit for you.

**Checksums?** Every file `dots` places has a SHA-256, and downloads are verified. A managed file changed on disk shows as drifted or tampered, and `dots verify` rechecks everything.

**Secrets?** `dots` never stores them. Machine-only values (`dots config set`, `~/.config/dots/`) are never committed.

</details>

## Roadmap

- [x] **v0.1 to v0.4**: packages, bundles, providers, files, settings, overrides, lock, manual steps, worktrees, history, integrity, the migration skill, a first Windows implementation (unverified)
- [ ] **v1.0**: macOS and Ubuntu/Debian, the `dots ui` TUI, release binaries and installer, this README, frozen file and JSON schemas, Windows as a preview
- [ ] **Full Windows support** (`full-windows-support`): Windows CI, tests on a real machine with Developer Mode off and on, elevated shells, scoop, winget and fonts; then "preview" goes away
- [ ] **v1.1**: sharing: `add`, `search`, `sources`, `pull`, `eject`/`uneject`, patch layers, review of code before it runs, content hashes and author pins (implemented, unreleased)

Open an issue to challenge the design while it is still cheap to change.

## Compared with other tools

|  | [stow] | [dotbot] | [yadm] | [chezmoi] | [home-manager] | **dots** |
|---|:-:|:-:|:-:|:-:|:-:|:-:|
| Links or manages config files | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |
| Per-OS / per-host config | — | conditional links | alt files, templates | templates | Nix | layers, `dots:if`, platform rules |
| Installs software | — | shell steps | bootstrap script | `run_` scripts | Nix packages | brew, apt, cargo, uv, winget, scoop… |
| Shows installed / outdated packages | — | — | — | — | — | ✅ |
| Version lock | — | — | — | — | flake.lock | `dots.lock` |
| Plan before apply | `--simulate` | — | — | `diff` | `build` + diff | `dots plan`, `--dry-run` |
| Tracked manual steps | — | — | — | — | — | ✅ |
| History of what changed | — | — | — | — | generations | `dots log` |
| Try a change and switch back | — | — | — | — | generations | `dots try`, `dots use` |
| Reuse someone's setup and keep their updates | — | — | — | externals (whole files) | import modules | v1.1 |
| Secrets | — | — | encryption | password managers | third-party | not in scope |
| Windows | — | ✅ | — | ✅ | — | preview¹ |
| Needs | Perl | Python | bash, git | single binary | Nix | single binary |

¹ Windows works in v1.0.0 but is not verified on a real machine or in CI yet. See [Windows (preview)](#windows-preview).

[stow]: https://www.gnu.org/software/stow/
[dotbot]: https://github.com/anishathalye/dotbot
[yadm]: https://yadm.io
[chezmoi]: https://www.chezmoi.io
[home-manager]: https://github.com/nix-community/home-manager

## License

[MIT](LICENSE)

---

<sub>**dotrobot** is named after [dotbot](https://github.com/anishathalye/dotbot), which has run my [dotfiles](https://github.com/ofirgall/dotfiles) since their very first commit in June 2021. Thanks, dotbot.</sub>
