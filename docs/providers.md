# Providers

A provider is the one place dots knows how to talk to a package manager. The rest of dots
(planning, status, apply) only sees the `Provider` trait in `crates/dots-providers`. Error codes
are in [errors.md](errors.md).

## The provider contract

Every provider exposes these operations:

| Operation | What it does |
|-----------|--------------|
| `availability` | `Ready { bin_path }`, `Bootstrap { pkg }` (usable after installing `pkg`) or `Unsupported`. The provider finds its own binary in known locations, never through `PATH`. `availability_in` is the same with the execution context. |
| `installed` | ONE batched query returning name, version, pinned and source for everything installed. |
| `latest` | Batched and cacheable: the latest available version per package. `plan`, `apply` and `upgrade` announce every package they will look up, so a shared provider (brew, apt, cargo, uv) gets one `latest` call with all of them; if that call fails, each package is asked on its own. Per-package instances (script, git, custom) are asked per package. |
| `plan` | Pure. Turns `Install`, `Upgrade`, `Remove`, `Pin` and `Unpin` ops into the exact commands (`Action.argv`). `dots plan -v` shows these. It runs nothing and writes nothing. |
| `exec` | Runs exactly `Action.argv`, writes the output to `<log_dir>/<pkg>.<action>.log` and returns the log path. |
| `bins` | The executables each installed package put on disk. Batched. |
| `owner_of` | Optional reverse lookup from a path to the owning package. |

All commands run through `Ctx::runner`, so tests can script outputs and count calls.

### Capabilities

Each provider declares `Caps`:

| Capability | Meaning |
|------------|---------|
| `batch_install` | One action may install several packages. When `false`, `plan` returns one action per op. |
| `exact_version` | `Yes`, `Limited` or `No`. With `No`, planning an install with a version is an error; a provider never silently ignores a version. |
| `pin` | Supports `Pin` and `Unpin`. |
| `needs_root` | Every action is marked `needs_root` (and needs `sudo`). |
| `uninstall` | Supports `Remove`. When `false`, the plan says "cannot uninstall". |
| `exclusive_lock` | Never run two batches of this provider at the same time. |

Behavior that depends on a capability is visible to the user.

### Sudo steps

A step is a *sudo step* when `dots apply` must not run it without being asked: a provider action marked `needs_root` (every `apt` action; a script with `needs_root = true`; a uv `break_system_packages` install into a system directory the user cannot write), a root system setting (`root = true`), or a package that declares

```toml
requires_sudo = true              # the whole package, whatever provider installs it

[providers.brew]
cask = true
requires_sudo = true              # or on one provider block only
```

Use `requires_sudo` for a step that is not run as root by `dots` but still needs the admin password: a brew cask with a `.pkg` installer, a kernel extension. A plain `dots apply` skips sudo steps (and the steps that depend on them); `--with-sudo` runs everything; `--sudo-only` runs only the sudo steps. A package's hooks follow its install step: when the install is skipped so are its hooks. `dots lint` warns when `requires_sudo` is set on a provider that is always root anyway (`apt`, a `needs_root` script). The step's batch never mixes sudo and ordinary packages of one provider, so a cask that needs the password does not hold back the formulae next to it.

A provider may also implement `stale_reason(ctx, spec)`: for an installed package the version rules leave alone, it returns why the package must be upgraded anyway (apt: its declared `repo` is not configured yet, so it still comes from the distribution archive; cargo: the crate was installed from a different source than the declared `git` or `path`, such as a local build when the repo wants a fork). The plan shows the reason and upgrades the package; the default is no reason. It must read local state only.

A provider may also implement `retry_each(action)`: when a batched install or upgrade of several packages exits non-zero, it returns the per-package actions to run instead (apt and brew do). The engine first asks `installed()` which packages of the failed batch are present and marks those ok (`brew install --cask a b c` stops at the first failure and leaves the packages before it installed and the ones after it untried), then runs the retries for the rest one at a time. Only the packages that still fail are failures, each with its own log. Without `retry_each` the packages the failed command did install are still kept, and the rest fail together with the batch. Packages that fail with the same error are reported once in the summary, listed under it.

### Conformance kit

`dots-testkit` ships the conformance suite every provider must pass: batched `installed`, pure
`plan`, honored capabilities, no `PATH` dependence, `exec` running exactly `Action.argv` with a
log, and an install round trip.

```rust
use std::sync::Arc;
use dots_testkit::{ConformanceFixture, conformance_test};

conformance_test!(my_provider_conforms, {
    let provider = MyProvider::new();
    let fixture = ConformanceFixture::new("installed-pkg", "missing-pkg")
        .exact_version("1.2.3")
        .backend(Arc::new(MyFakeBackend::default())); // or Arc::new(RealRunner)
    (provider, fixture)
});
```

## The `script` provider

The escape hatch, kept honest. One provider instance exists per package, built from its
`[providers.script]` table:

```toml
[providers.script]
check     = "test -x ~/.local/bin/kv"      # REQUIRED: exit 0 = installed
version   = "kv --version | awk '{print $2}'"  # REQUIRED unless versionless = true
latest    = "git ls-remote https://github.com/KoalaVim/kv HEAD | cut -c1-12"
install   = "scripts/install.sh"           # REQUIRED
upgrade   = "scripts/install.sh"           # default: install
uninstall = "scripts/uninstall.sh"         # absent: the plan says "cannot uninstall"
shell     = "bash"                         # bash | sh | pwsh
needs_root = false
interactive = false                        # true: stdin attached, one at a time
timeout   = "20m"
lock      = "pi"                           # optional: same key = never run at the same time
```

`check`, `version`, `latest`, `install`, `upgrade`, `uninstall` and package hooks are shell text, or
a file: a value that is one token naming an existing file in the package dir (`install =
"install.sh"`) runs that file with the script's shell (`bash ./install.sh`), cwd = the package dir.
`lock` serializes script packages that write shared state: packages with the same key never run
concurrently.

After `install` (or `upgrade`) exits 0, `check` must pass. If it does not, the action fails with
`check-failed-after-install` ("install succeeded but check fails") and the log is linked. A script
that runs longer than `timeout` (default 20 minutes) is killed together with every process it
started and fails with `timeout`.

### Script runtime environment

Every script dots runs (install, upgrade, uninstall, check, version, latest) runs with:

- the package dir as the working directory;
- stdin set to `/dev/null`, unless `interactive` (a script that reads stdin sees end-of-file);
- `PATH` set to the `[env] path` directories of every active package, then the inherited `PATH`, plus provider bins (so `check` and `version` see tools in `~/.local/bin`, `~/.bun/bin`, ...);
- all output in `logs/<run-id>/<pkg>.<action>.log`;
- these variables:

| Variable | Value |
|----------|-------|
| `DOTS_OS` | `macos`, `linux` or `windows` |
| `DOTS_ARCH` | `x86_64` or `aarch64` |
| `DOTS_DISTRO` | distro id, empty when none |
| `DOTS_WSL` | `1` under WSL, else `0` |
| `DOTS_SUDO` | `1` when sudo is usable, else `0` |
| `DOTS_TAGS` | the machine's tags, space-separated |
| `DOTS_TAG_<NAME>` | `1` for each tag; the name is upper-cased, other characters become `_` |
| `DOTS_PKG` | the package name |
| `DOTS_PKG_DIR` | the package directory |
| `DOTS_ROOT` | the active repo root |
| `DOTS_STATE` | the dots state directory |
| `DOTS_BIN` | where dots puts executables, `~/.local/bin` |
| `DOTS_LIB` | shared shell helpers |
| `DOTS_VERSION_WANTED` | the requested version, empty for latest |
| `DOTS_DRY_RUN` | `1` for a dry run, else `0` |
| `DOTS_SETTING_<NAME>` | one per resolved setting; `font_size = 15` gives `DOTS_SETTING_FONT_SIZE=15` |

For bash, `set -euo pipefail` is prepended to each command.

A script with `needs_root = true` runs through `sudo -n`, whose default `env_reset` would drop `HOME` (it becomes `/root`), the `DOTS_*` variables (settings and secrets included) and the `[env]` `PATH` directories. So `dots` writes `HOME`, `PATH` and the `DOTS_*` variables to a file in a private temporary directory (mode 0600, directory 0700), and the script starts by sourcing it (`set -a; . <file>; set +a`). Nothing but the file path appears in the command line, so no other user can read your secrets with `ps`. The file is deleted when the action ends, however it ends. This also works when `dots` is already root. Root scripts need the `bash` or `sh` shell; a `needs_root` script with `shell = "pwsh"` is refused with an error.

### Binaries of a script package

`dots bins` and `dots which` attribute a script package's binaries without a `bins` list when
they live in one of the package's own `[env] path` directories and carry the package's declared
`bin` (or an entry of `bins`; the package name when none is declared). `~/.fzf/bin/fzf` belongs
to the `fzf` package when it declares `[env] path = ["~/.fzf/bin"]`. A binary outside those
directories, or one the package does not declare, still shows as an unknown owner.

### Switching providers

When a package's provider changes (the repo now declares `script` where dots installed it with
`apt`), `dots apply` installs with the new provider first, then removes the copy `state.json`
says dots installed with the old one. The plan shows `~ fzf apt -> script` and lists the
removal command. A copy dots did not install (adopted), a native package another declared
package still uses, a provider that cannot uninstall, and a removal that would also remove other
packages are all left in place and reported. The `dots.lock` row of the old provider is replaced
by the new provider's. A copy left behind (the old provider is no longer listed by the package, or
`apply` kept it) is removed explicitly with `dots migrate <pkg> --from <provider> --to <current>`;
`dots which` / `dots bins` print exactly that command on the duplicate copy. It asks first
(`--yes` or `--no-input` skips the question) and refuses when removing it would take other
packages along. Without `--from`, migrating to the provider a package already uses reports
"Nothing to migrate" instead of pretending to move anything. If the new install fails, the old copy is untouched. Plan JSON carries a
`replaces` object on the step; apply JSON lists `removals`.

## The `git` provider: forks you build from source

Without the keys below, `[providers.git]` clones `url` to `<data>/git/<name>` and keeps it at a
`rev` or the remote `HEAD`. For a fork you edit and build yourself (an app, a tool), declare
where the clone lives, the branch it follows and how to build it:

```toml
[providers.git]
url    = "git@github.com:me/app.git"
dst    = "~/workspace/app"       # must start with ~/
branch = "master"
build  = "make install"          # runs in dst after every clone or update
check  = "test -d /Applications/App.app"
```

- **The clone is a working copy, and dots never damages it.** dots clones it when `dst` is
  missing. When `dst` already holds a clone whose `origin` is `url`, dots adopts it, syncs it as on
  an update, and builds. Anything else in `dst` is refused, untouched. On an update, and on adopting
  a clone, dots pulls (`pull --ff-only`) only when the clone has no uncommitted changes to tracked
  files and `branch` is checked out.
  Otherwise it builds the clone as it is, and the plan says why (`local changes, not pulled`,
  `on <other>, not pulled`). It never resets, stashes, switches branches or deletes the clone.
  A branch that diverged from the remote fails the action and leaves the clone as it was.
  Untracked files (build output) never count as changes.
- **The build runs like a script install.** It runs with the same environment, `shell` and
  `timeout` (20 minutes by default), and its output goes to `<state>/logs/<run>/<pkg>.build.log`.
  `check`, when declared, must pass afterwards. `uninstall` runs on `dots remove`; the clone
  stays. `check`, `uninstall` and `shell` need `build`.
- **The version is the commit that was built.** After the build and `check` succeed, dots
  records `<sha7>` (or `<sha7>-dirty` when built with uncommitted changes) in
  `<state>/git-builds.json`, and that is the `dots.lock` row. A failed build keeps the previous
  record. The package is outdated when the remote `branch` moved past the built commit and the
  clone would be pulled, and it is rebuilt without a pull when you committed or edited in the
  clone since the build.
- **A branch is not a pin.** On a fresh machine the branch tip is built, and the plan shows the
  lock row moving. A locked commit is never checked out into your clone. For a fixed version,
  declare `rev` instead of `branch` (they cannot be combined).
- **Shared packages.** A package from someone else's repo lists `build`, `check` and `uninstall`
  in the code review, and a source with `scripts = "deny"` refuses it.

### `min_rev`: the commit your config needs

A followed `branch` is satisfied by any commit, so a machine that pulls new config keeps an old
build. When the repo's config only works with a build that has some commit (herdr-app mods call
its newer APIs), declare it:

```toml
[providers.git]
url    = "git@github.com:me/app.git"
dst    = "~/workspace/app"
branch = "master"
build  = "make install"
min_rev = "4b58117"              # the install must contain this commit
pin_on_commit = true             # the pre-commit hook raises it (see `dots pin --from-build`)
```

`min_rev` is a **minimum**: an install whose commit contains `min_rev` satisfies the spec,
one that does not is wrong, and `dots apply` moves it forward with the working-copy rules above
(fast-forward only, never a reset; a clone with local changes is not pulled and the action fails
with `min-rev-not-reached`). A clone that is ahead of `min_rev` is left alone, so the machine you
develop on never fights the pin. If the branch tip does not contain `min_rev` either, the action
also fails with `min-rev-not-reached`. It takes 7 to 40 hex characters.

The same key exists on the other two providers that build from git:

```toml
[providers.cargo]                # a crate from a fork
git     = "https://github.com/me/kv"
branch  = "master"
min_rev = "c615c7a"
pin_on_commit = true

[providers.script]               # a package whose version is a commit of a repo you already have
check   = "test -d ~/.local/share/kvim-envs/main/lazy/KoalaVim"
version = "git -C ~/.local/share/kvim-envs/main/lazy/KoalaVim rev-parse --short HEAD"
install = "scripts/install.sh"
repo    = "~/.local/share/kvim-envs/main/lazy/KoalaVim"   # where ancestry is read
min_rev = "c615c7a"
pin_on_commit = true
```

- **Script packages** need `repo`, and their `version` must print a commit (a `-dirty` suffix is
  allowed; it only matters to `dots pin`). `install` or `upgrade` is what moves the commit, so
  they must bring `repo` forward; afterwards the version is read again and `min-rev-not-reached`
  fails the action when it still misses `min_rev`.
- **Where ancestry is read.** "Contains" is `git merge-base --is-ancestor`, read from the
  working copy (git), from `repo` (script), or, for cargo where you have no clone, from a bare
  mirror dots keeps under `<cache>/dots/git-revs/<hash>.git`. When the commit is not known
  locally dots runs `git fetch origin` once (per url and run, within the query timeout).
- **Unknown is not satisfied, and not a failure.** With `--offline`, or when the fetch fails or
  the commit does not exist on the remote, the package is left as it is and the run warns
  `min-rev-unchecked`.
- **No rollback.** Lowering `min_rev` (or removing it) does not move any machine back. To roll
  back a bad build, revert it in the fork and pin the revert commit: it is a descendant, so every
  machine moves forward onto it.
- **A tool needed by `check`.** A script whose `check` runs a tool that only a recent build has
  (kv-env runs `kv check`, which needs a new kv) needs that tool pinned first: give the tool its
  own `min_rev` and list it in `requires`, so it is installed first. The `check` itself must
  tolerate the old tool (fail, not hang or crash), because it also runs before the tool moved.
- **Lint.** `min_rev` with `rev`, `min_rev` without `branch` (script: without `repo`),
  `pin_on_commit` without `min_rev`, and a `min_rev` that is not 7 to 40 hex characters are errors.
  Other providers reject both keys as unknown. `branch` with `rev` stays an error.

Raise it by hand with `dots pin <pkg> <commit>`, or from the commit this machine built with
`dots pin --from-build` (see [commands](commands.md#dots-pin-and-dots-unpin)).

## Provider options worth knowing

- **cargo `branch`.** `[providers.cargo] git = "…", branch = "fork-v0.9.x"` installs with
  `cargo install --git … --branch …` and follows the branch: `dots outdated` lists the crate when
  the remote branch tip is not the commit cargo recorded at install, and the upgrade reinstalls
  with `--force`. Use `rev` instead for a fixed commit; `branch` and `rev` cannot be combined. `min_rev` (with `branch`) makes the crate a
  minimum instead; see [`min_rev`](#min_rev-the-commit-your-config-needs).
- **cargo `locked`.** `cargo install` runs with `--locked` by default. Set `[providers.cargo] locked = false` for an old crate whose lockfile no longer builds with the current rustc. If a `--locked` install fails with a compile error, the failure message suggests it.
- **uv `kind = "lib", python = "system"`.** On an externally managed python (PEP 668, e.g. Ubuntu 24.04, detected by the `EXTERNALLY-MANAGED` marker in the stdlib dir) the install fails with a message suggesting `kind = "venv"`. To install into the system python anyway, opt in with `break_system_packages = true`: `dots` passes `--break-system-packages` and uses sudo only when the target directory is not writable.

## Windows

- **winget.** `[providers.winget] id = "Git.Git"` names the package by its winget id. `installed`
  reads `winget export --include-versions` (the one machine-readable listing; the table `winget
  list` prints is truncated to the console width and is only the fallback), `latest` reads
  `winget show --id X --exact`. Installs, upgrades and removals run with `--exact --silent
  --disable-interactivity` and accept the package and source agreements. "Already installed" and
  "no applicable upgrade" are success. `override = "..."` is passed as `--override` (installer
  arguments, e.g. the Visual Studio Build Tools workloads); `args = ["--location", "D:\\Tools"]`
  adds arguments to install and upgrade. Ids are matched as winget reports them (`Git.Git`).
- **scoop.** `[providers.scoop] bucket = "extras"` names the app's bucket (add
  `bucket_url = "https://..."` for one scoop does not know by name); dots runs `scoop bucket add`
  once before the installs that need it. `installed` is one `scoop export` (a held app is
  pinned), `latest` one `scoop status` plus `scoop info` for apps not installed. A version
  installs as `app@version`. Scoop cannot move an installed app to an exact version in place, so
  an upgrade to a version is an uninstall (persisted data stays) then that install; pin is
  `scoop hold`.
- **Links.** `link` and `render` files are symlinks. A Windows account may not create them
  without Developer Mode or elevation; dots then makes a hardlink for a file and a junction for
  a directory, and records which in `files.json` (`link_kind`). A hardlink is only the same file
  until something replaces the target by rename (every dots write does), so `status` compares
  content and the next `dots apply` links again. `dots doctor` says which case this machine is in.
- **Elevated shells.** A symlink made by a normal (Medium integrity) shell cannot be followed by
  an elevated (High integrity) one: Windows answers "The path cannot be traversed because it
  contains an untrusted mount point" (programs report "failed to stat ..."). When `dots plan`,
  `apply`, `upgrade`, `adopt`, `remove` or `restore` runs elevated and a link dots owns fails
  that way, dots stops with `elevated-untrusted-links` and names the links. Run dots from a normal
  shell and use `--with-sudo` for steps that need admin; `DOTS_ALLOW_ELEVATED=1` goes on anyway.
  `dots doctor` lists the same links.
- **Shell.** Script packages, hooks, manual-action checks and declarative providers run in
  PowerShell on Windows. Set `shell = "bash"` (Git for Windows' bash) or `"pwsh"` on a script or
  declarative provider, or `shell:` in a manual action's front matter, to choose another.
- **Environment.** `env.ps1` sits beside `env.sh` and is sourced from the PowerShell profile
  (`Documents\PowerShell\Microsoft.PowerShell_profile.ps1`).

## User-defined providers

Declare a provider in `dots.toml` to support a package manager dots does not know (go, gem, pipx,
nix-env) without writing Rust:

```toml
[providers.go]
available = "command -v go"
bootstrap = "go"                                        # package that provides it
installed = { cmd = "ls ~/go/bin", parse = "lines" }
version   = "go version -m ~/go/bin/{bin} | awk '/^\\tmod/{print $3}'"
install   = "go install {source}@{version|latest}"
batch     = false
```

| Key | Meaning |
|-----|---------|
| `available` | Command that succeeds when the backend is usable. Its first output line, when an absolute path, is the provider binary. It runs at plan time (once per run) with the `[env] path` directories of the active packages on `PATH`. |
| `bootstrap` | Package that provides the backend. When `available` fails, availability becomes `Bootstrap(<pkg>)` (the packages using the provider are planned after it, and the provider's `installed` is not run until then); without it, `Unsupported`. |
| `installed` | A command plus a parse mode (`cmd`, `parse`); a plain string means `lines`. Run once per query. |
| `version` | Command printing one package's version, for listing entries that carry none. |
| `install` | The install command template. |
| `batch` | `true`: one action installs all ops; `install` must contain `{names}`. |
| `shell` | `bash`, `sh` or `pwsh`: the shell the command lines run in. Default `/bin/sh` on unix, PowerShell on Windows. |

Parse modes for `installed`:

- `lines`: one package per line, `name` or `name version`;
- `json:<path>`: a dotted path to an array (of names, or objects with `name` and `version`) or to
  an object (name to version string, or to an object with `version`); `.` is the root;
- `regex:<re>`: applied to each line, with named groups `name` and `version` (or groups 1 and 2).

Placeholders are filled from the spec and the facts: `{name}` (the provider-native name: the
package's `[providers.<id>] name`, else the package name), `{source}` (the `source` key of the
package's `[providers.<id>]` block, else the spec-level source, else the native name; in
`{names}` each entry follows the same rule), `{version}`, `{version|latest}` (a default when no version is requested;
a bare `{version}` without one is an error), `{bin}`, `{names}` (batch only), `{os}`, `{arch}`,
`{distro}`, `{home}`, `{user}` and `{hostname}`. Other braces, such as an awk body, are left alone.

A plain command line becomes the action's argv; one using shell syntax runs as
`/bin/sh -c <line>`. For the example above, a package declaring
`[providers.go] source = "github.com/x/y"` plans `go install github.com/x/y@latest`. Without an
`uninstall` the plan says "cannot uninstall"; custom providers cannot pin.

### Extensions

- `upgrade`, `uninstall`, `latest`: like `install`. `upgrade` falls back to `install`; `latest`
  prints the newest version (first word of its first line) of one package.
- **Source-kind tables.** Any of `install`, `upgrade`, `uninstall` and `latest` may be a table keyed
  by the kind of the package's `source`: `github` (a bare `owner/repo`), `local` (`local:~/p/x`),
  `url` (http, https) or any `<kind>:` prefix; `default` catches the rest. In a table, `{source}` is
  the source without its kind prefix.
- **Placeholder filters.** `{source|repo}` (`owner/repo`, no subdir), `{name|base}` (last path
  segment), `{name|strip:gh-}`, `{source|kind}`, `{source|path}` (`~` expanded). `{version:--ref }`
  is the text and the version when a version is set (a block's `version` is a rev to pin to),
  nothing otherwise.
- **Projections.** `parse = "json:result.plugins[].{id: plugin_id, version: source.resolved_commit,
  source: source.resolved_commit, enabled: enabled}"` reads several fields per item (`[]` flattens
  an array). `id` is the native name. A disabled item is still installed.
- **`vars`**: `vars.plugin_config = "herdr plugin config-dir {name}"` makes `{plugin_config}` usable
  in the `dst` of the package's `[[files]]`; before the plugin exists the plan shows the file as
  "resolved after install".
- **`review = { manifest, commands }`**: the file in the plugin's source and the paths of the
  commands in it (`build[].command`). `CustomProvider::review` reads it at the pinned rev before
  anything is installed, and `scripts = "deny"` (`with_scripts_deny`) refuses a plugin that lists
  any. Listing them in the `add`/`pull` review comes with sharing in v1.1.
- **`lock = "pi"`**: instances sharing a lock never run at the same time.
- **Package-scoped.** A package's own `[providers.<id>]` with `install` and `installed` defines a
  provider seen by that package and by every package that requires it, and by no other.
- A package's `id` (or `name`) is the native name: `id = "persiyanov.reviewr"` matches that id in
  the listing.

### Bundled definitions

`gh-ext`, `herdr-plugin`, `pi-package`, `hyprpm` and `psmodule` ship in the binary
(`crates/dots-providers/bundled/*.toml`). Enable them in `dots.toml`, and override single keys
with a table of the same id:

```toml
[providers]
use = ["gh-ext", "herdr-plugin"]

[providers.gh-ext]                # optional: replaces just these keys
upgrade = "gh extension upgrade --force {name|base|strip:gh-}"
```

A package naming a bundled provider that `use` does not list gets an "unknown provider" error that
says so. A repo's own full `[providers.<id>]` definition of the same id (not listed in `use`)
stays as it is.

## `npm`, `archive` and `mas`

```toml
[providers.npm]                       # global packages in ~/.npm-packages (or $NPM_CONFIG_PREFIX)

[providers.archive]                   # Go from go.dev; github-release is the same table
url     = "https://go.dev/dl/go{version}.{os}-{arch|go}.tar.gz"
latest  = { url = "https://go.dev/VERSION?m=text", parse = "regex:^go(\\S+)" }
extract = { strip = 1, to = "{data}/go" }
bins    = ["bin/go", "bin/gofmt"]

[providers.github-release]
source = "github:darkhz/bluetuith"
asset  = { linux-x86_64 = "bluetuith_.*_Linux_x86_64.tar.gz", macos-aarch64 = "bluetuith_.*_Darwin_arm64.tar.gz" }
bins   = ["bluetuith"]

[providers.mas]                       # macOS only
id = "497799835"
```

`npm` runs every command with `NPM_CONFIG_PREFIX` set to the managed prefix, batches installs
(`npm install -g a@1 b`) and reads `bins` from each package's `package.json`. `archive` does its
download and extraction in process, so its `exec` runs no command except `dpkg -i` for a `.deb`
(a root action); the conformance fixture marks this with `in_process_exec()`. A republished
asset (same tag, different hash than `dots.lock` recorded) fails with `integrity-mismatch`;
the checks are the shared `verify::verify_download`. Besides `tar.gz`, `tar` and `zip`,
`tar.xz` is decompressed in process (nerd-fonts), and a `.vsix` asset is handed to the
`vscode-ext` provider after verification (`bin = "cursor"` selects a fork's CLI). `font`
packages with `url`, or `source` + `asset`, use the same download, verification and lock rows
(`archive:<pkg>`).
`mas` installs and upgrades by App Store id; it cannot install a given version or uninstall.

## `browser-ext`

```toml
# packages/vimium/package.toml: one extension per package
schema = 1
name = "vimium"
when = "gui"

[providers.browser-ext]
chrome   = "dbepggeogbaibhgnhhndojpepiihcmeb"  # Brave and Chromium reuse it unless they have their own key
edge     = "djnmhfbpocmdjinfoeolkdfnfbhkkgfn"  # optional: Edge Add-ons ids differ
firefox  = "{d7742d87-e61d-4b78-b8a1-b469842139fa}"  # needs method = "policy"
browsers = ["chrome", "brave"]                  # default: every supported browser found on the machine
profiles = ["Default"]                          # default: every profile (directory or display name)
method   = "external"                           # external (default) | policy
# [providers.browser-ext.managed]               # policy only: rendered as 3rdparty.extensions.<id>
```

`external` writes the file each browser reads to install an extension (`External Extensions/<id>.json`
on macOS, `/usr/share/<browser>/extensions/` on Linux, `HKCU\Software\<vendor>\Extensions\<id>`
on Windows). `policy` adds the extension to the ONE dots-owned policy document of each browser
(`/etc/opt/chrome/policies/managed/dots.json`, macOS managed preferences, Firefox
`policies.json`, the `HKLM` policy key): it is edited in place, other policies in it are left
alone, and the file goes with its last extension. Firefox has no `external`
(`method-unsupported`); only `latest` is a version (`version-unsupported`).

- **Root.** The machine-wide writes (every `policy`, and `external` on Linux) are `needs_root`
  actions: they run under the engine's single sudo prompt, and `apply` without `--with-sudo`
  skips them like any root step. `DOTS_SYSTEM_ROOT=<dir>` redirects every machine-wide path
  into a directory (sandboxes, tests); the tests never touch a real system path.
- **State.** `installed()` reads the ledger `<state>/browser-ext.json` (what dots wrote) and
  takes the version from each browser's profiles (`Secure Preferences`/`Preferences`, or
  `extensions.json`); until a profile lists the extension the version is `unknown` (never
  written to `dots.lock`) and `status` shows `↻ pending-restart` (`restart chrome`); `apply` ends
  with the same note.
- **Enable step.** For `external` on Chromium the provider attaches the manual action
  `<pkg>/enable-<browser>` ("Enable <name> in <browser>"): Chromium installs the extension
  disabled. Its check reads the profile's enabled state, so `dots todo check` (and the end of
  `apply`) closes it as `auto`. It only exists where the browser is installed.
- **Settings** that live in browser storage (Vimium options, Tampermonkey scripts) stay a
  manual action in the same package, with the export file shipped next to it.

## `claude-plugin`

Claude Code plugins, installed in every Claude config dir of the machine, so a marketplace source,
a plugin's enablement and its minimum commit declared in the repo reach every machine with
`dots apply`.

```toml
# packages/markdown-preview/package.toml: a plugin from a GitHub marketplace
schema = 1
name = "markdown-preview"

[providers.claude-plugin]
marketplace   = "claude-markdown-viewer"
source        = { github = "ofirgall/claude-markdown-viewer" }   # optional: ref = "main"
min_rev       = "206f930"        # the installed plugin must contain this commit
pin_on_commit = true             # the pre-commit hook raises it (see `dots pin --from-build`)
```

```toml
# packages/question-frame/package.toml: a plugin from a marketplace in a local directory
schema = 1
name = "question-frame"

[providers.claude-plugin]
plugin      = "question-frame"           # the name in the marketplace (default: the package name)
marketplace = "ofir-mods"
source      = { directory = "~/.claude/mods" }
```

- **Keys.** `marketplace` and `source` are required. `source` is exactly one of
  `{ github = "owner/repo", ref = "..." }` (`ref` optional) or `{ directory = "<path>" }` (`~` is
  expanded). `enabled` (default `true`) is the plugin's `enabledPlugins` value; `enabled = false`
  installs the plugin and keeps it off. `min_rev` and `pin_on_commit` take the meaning of
  [`min_rev`](#min_rev-the-commit-your-config-needs).
- **Native name.** The package's native name is Claude's own id, `<plugin>@<marketplace>`
  (`markdown-preview@claude-markdown-viewer`): that is the name in `dots.lock`, plans and
  `dots outdated`.
- **Config dirs.** dots acts on every config dir it finds, with no setting: `~/.claude`,
  `$CLAUDE_CONFIG_DIR` when it points elsewhere, and every cswap profile (each directory under
  `<cswap root>/sessions/`). The cswap root is found as cswap finds it: `~/.claude-swap-backup` on
  macOS and Windows; on Linux `$XDG_DATA_HOME/claude-swap` (an absolute value; default
  `~/.local/share/claude-swap`) and then the legacy `~/.claude-swap-backup`. Dirs that resolve to
  the same directory count once. Every `claude` command runs with `CLAUDE_CONFIG_DIR` set to its
  dir. A package is installed only when the plugin is installed, its marketplace is registered
  from the declared source and `enabledPlugins` matches `enabled` in every dir; the plan's step
  names the dirs it will change.
- **Overrides.** `[provider.claude-plugin]` in `dots.toml` and in the machine config takes
  `config_dirs` (paths or globs, `~` expanded, existing dirs only), added to the discovered
  ones, and `discover = false` to use `config_dirs` alone. The machine config replaces the
  repo's value per key.

  ```toml
  [provider.claude-plugin]
  discover    = false
  config_dirs = ["~/.claude", "~/.claude-swap-backup/sessions/*"]
  ```

- **What dots runs**, per dir:
  - `claude plugin marketplace add <source> --scope local`, run from `<state>/claude-plugin/scope`
    (a directory dots owns, so the registration lands in a `local` settings scope there and never
    in your `settings.json`);
  - `claude plugin install <plugin>@<marketplace> --scope user`;
  - when the marketplace is registered from another source, the plan shows an upgrade with the
    reason `marketplace <name> is registered from <registered> in <dir>, repo wants <declared>`.
    Apply registers the declared source (`marketplace add` replaces the old registration),
    installs the plugin and runs `claude plugin update`;
  - for `min_rev` (below): `claude plugin marketplace update <marketplace>` and
    `claude plugin update <plugin>@<marketplace>`. `plugin update` compares versions, so when
    the commit did not move (a newer commit under the same version) dots reinstalls the plugin
    (`plugin uninstall --keep-data`, then `plugin install`), which lands on the refreshed
    marketplace's commit.
- **The one settings key dots writes.** `enabledPlugins.<plugin>@<marketplace>` in each dir's
  `settings.json`, set to `enabled`; the plan shows `not enabled in <dir>` (or
  `enabled in <dir>, repo disables it`) as an upgrade until it matches. The edit keeps the rest of
  the file byte for byte (format-preserving), follows a link to its target (a `settings.json`
  linked into your repo is edited there, so `git diff` shows that one line) and happens once per
  target file when several dirs link to the same one. dots never touches `extraKnownMarketplaces`
  or `pluginConfigs`.
- **Settings guard.** If a `claude` command changes a user `settings.json` in any other way, dots
  restores the previous content and warns `claude-settings-restored`, naming the command and the
  file. A running Claude session that saved the file during the command can cause this; make the
  edit again.
- **Marketplace conflict.** When a dir's `extraKnownMarketplaces` declares the package's
  marketplace with a different source, Claude drops the registration, so the plan warns
  `claude-marketplace-conflict` naming the dir and both sources. dots does not edit that key: make
  it match or remove it.
- **`min_rev`, github sources only.** The installed commit is the one the config dir's registry
  (`plugins/installed_plugins.json`) records for the plugin; ancestry is read from a bare mirror
  of the `github` repo that dots fetches, like the cargo provider does. A commit that does not
  contain `min_rev` in some dir is an upgrade (`built <commit> is older than min_rev <rev> (<dir>)`)
  that refreshes the marketplace and updates the plugin there; if the commit still misses it the
  action fails with `min-rev-not-reached` naming the dir and the commit. A failed fetch or
  `--offline` leaves the package alone with `min-rev-unchecked`. `dots pin --from-build` reads the
  built commit from `~/.claude` (else the first config dir found).
- **`dots upgrade`, github sources only.** `dots upgrade <pkg>` moves the plugin to the newest
  commit of its marketplace's `ref` (or the remote's default branch), asked with `git ls-remote`,
  in every config dir at another commit, the way a `min_rev` miss is moved (a marketplace the
  remote has not fetched yet leaves a dir behind with `claude-plugin-tip-not-reached`, a warning);
  `plan` and `apply` never chase the tip.
- **Directory sources have no `min_rev`.** `dots lint` rejects it, naming the package: put the
  minimum on the package that owns the directory (git, script) and list it in `requires`. Lint also
  rejects a `source` with both or neither of `github` and `directory`, and two packages that
  declare the same `marketplace` with different sources.
- **No pinned version.** `claude plugin update` moves a plugin to its marketplace's tip, so a
  `version` other than `latest` is not supported.
- **Removal.** Removing the package uninstalls the plugin and removes its `enabledPlugins` entry in
  every dir. The marketplace registration (from dots' scope) goes only when no remaining package
  declares that marketplace; other `settings.json` content is left as it is.
