# Commands

Short reference for the commands implemented so far. Every command accepts the global flags
(`--json`, `--color`, `--quiet`, `--home`, `--machine-config`, ...); with `--json` stdout holds
exactly one document, described by `schemas/dots-<command>.schema.json`. Error codes are in
[errors.md](errors.md).

The repo is found from `root` in `machine.toml` (default `~/dotfiles`).

Sharing (taking items from someone else's repo) is spread over these sections: [Sources and
`dots search`](#sources-and-dots-search), [`dots add`: follow or copy](#dots-add-follow-or-copy)
(preview, `--exclude`, `--copy`), [patch layers and `adopt --as-patch`](#patch-layers-and-dots-adopt---as-patch),
[`dots sources` and `dots pull`](#dots-sources-and-dots-pull), [`eject` and
`uneject`](#dots-eject-and-dots-uneject), [reviewing a source's code](#reviewing-a-sources-code)
(`trust`, `scripts = "deny"`), [integrity and author pins](#integrity-of-followed-content-and-author-pins)
(`dots verify`) and [`dots try <pkg> --from <source>`](#dots-try-pkg---from-source).

## `dots lint`

Check the repo without changing anything.

```
dots lint
```

v0.1 checks:

- schemas (unknown keys, wrong types, unsupported schema, name mismatches, escaping paths);
- conditions: syntax, unknown facts (`unknown-fact`), undeclared tags (`unknown-tag`) and
  unknown platform keys (`unknown-platform`), each with a "did you mean" suggestion. This covers
  `when` on packages, requirements, providers, bundle members, files, layers and settings, plus
  the keys of `[priority]` and the parents in `[platforms]`;
- tags in `machine.toml` that `dots.toml` does not declare;
- bundles, includes and requirements that name something that does not exist
  (`unknown-package`, `unknown-bundle`), and cycles in `include` or `requires`
  (`dependency-cycle`);
- warnings: `//` repo-root paths (`escape-hatch-path`) and script providers without a `check`
  (`script-no-check`).

Fragment collisions, directives, links to directive files and stale or redundant overrides are
checked once those features exist.

Exit codes: `0` when there are no errors (warnings are fine), `1` when there is at least one
error.

```
$ dots lint
error[unknown-tag]: unknown tag `wrok`
  at packages/tool/package.toml
  -> Declare it under `tags` in dots.toml; did you mean `work`?
lint: 1 error, 0 warnings
$ echo $?
1
```

`--json` data: `{ packages, bundles, errors, warnings }` (counts); the problems are in
`errors[]` and `warnings[]`.

## Progress while `plan` and `apply` work

Progress goes to stderr, so stdout (and `--json`) stay clean; `--quiet` drops it.

- `dots plan` and the planning part of `dots apply`/`dots upgrade` show one transient line on a terminal while they ask providers what is installed and what is the latest version (`Checking installed packages`, `Looking up latest versions`, `Running 12 script checks`). It is erased when the plan prints. Without a terminal nothing is printed.
- A running `dots apply` on a terminal shows each running step as a sentence with a spinner, the elapsed time and the last line of the tool's output (`Installing plantuml, deno, zsh (brew)  1m 04s  ==> Pouring deno...`), and an overall bar (`Applying  [█████░░░░░░░░░░░░░░░]  9/23 steps · 1 failed · 3m 12s`). Finished steps stay above it (`Installed plantuml, deno, zsh  43s`).
- Without a terminal (ssh without a tty, a pipe, CI) or with `DOTS_REDUCE_MOTION`, the same events are plain ASCII lines (`[..] Installing kv (cargo)`, `[x] Installed kv  3m 05s`), and a step that runs longer than 30 s adds `[..] still running: Installing kv (cargo) (1m 30s)` every 30 s. Set `DOTS_HEARTBEAT_SECS` to change the interval, or `0` to turn it off. The lines are also appended to the run log (`~/.local/state/dots/logs/<run-id>/run.log`).
- Ctrl-C clears the live region; the first press stops after the running steps, the second ends the process at once.

## `dots status`: what it promises

`status` asks the same question `apply` asks (`dots_engine::decide_package` for versions, the plan's sudo rule for root), so a row with a `dots apply <pkg>` hint is one that `apply` acts on:

- **Package drift** is a package step (install, upgrade, downgrade), or a lock row that `apply` rewrites without any step: `locked 2.104.0, installed 2.105.0; apply updates the lock`. That happens when the installed version is newer than the row and the provider cannot install an older one (brew, apt), and for packages built from a git or `path` source (their version comes from the source, so the row cannot be restored by reinstalling). A version installed outside dots is adopted by the next `apply`. A package outside its version spec that the provider cannot move (it cannot install an older version) is drift with no hint: edit the spec.
- **Sudo.** A package, provider entry or setting that needs root (`requires_sudo`, `needs_root`, `root = true`) is badged `needs sudo` in its note (`"sudo": "<reason>"` in `--json` items), with the hint `dots apply --with-sudo <pkg>` (a plain apply skips it; per-package selection works with the flag). The headline counts them: `3 things need attention (2 wait on sudo)`, and a group of them on the bare `dots` screen says `dots apply --sudo-only`. A root setting that cannot be read without a cached sudo credential is `unknown` (root's preferences are a different plist from the user's), also badged.
- **Settings** read a key (or a whole domain) nobody wrote as `unset`: it differs from the declared value, so it is `missing`, not `unknown`. `unknown` and `failed` are for reads that really could not happen (no sudo credential, a tool that is missing, a permission error).

### `status <pkg>`, `status --all` and `facts`: relations and conditions

These fields exist so a person (or the `dots ui` view) can walk the repo without running many commands. All of them are in `--json`; the deep view prints the same data.

- **`dots status <pkg>`** adds, next to the package's state, provider and versions:
  - `depends_on`: the package's own requirements, each `{ name, constraint, state }` (`constraint` is null for a bare name; a requirement with a `when` also has `condition`);
  - `needed_by`: `{ packages: [{ name, constraint }], bundles: [{ name }] }`, the packages that require it and the bundles that list it;
  - `conditions`: one entry per `when` that decides whether it applies (the package's own, and the `when` of each bundle member that lists it): `{ expr, applies, text, from }`, where `text` is a plain sentence ("only on machines tagged remote (this machine: work, gui)") and `from` is `package` or `bundle <name>`;
  - for every file that is not `ok`, a `diff` of the file on disk against what dots would write: structural for JSON, TOML and YAML, line-based for text, `null` when there is nothing to compare.
- **`dots status --all`** adds `bundles`: every bundle with `{ name, description, applies, reason, included_by, includes, packages }`. `included_by` contains `machine` when `machine.toml` lists the bundle. Each package is `{ name, applies, reason, state }`; `reason` is the plain-language reason a package does not apply here, or null.
- **`path`** (additive) is on each package item and each bundle of `dots status --all --json`: the package's repo-relative directory (`packages/cli/ripgrep`) and the bundle's repo-relative file (`bundles/dev/rust.toml`). Items that are not in the repo (unmanaged, orphans) have no `path`. The names stay the identity; `path` only tells a viewer which category folder an item is in.
- **`unselected`** (additive) is a list in `dots status --all --json` of every package defined in the repo that no bundle used on this machine reaches, each with `name` and `path`. These are not inventory items and do not change `counts`.
- **`dots facts`** adds `skipped`: the bundles and packages the repo defines that do not apply on this machine, each `{ kind: "bundle" | "package", name, reason }`.

### The link watcher service

While at least one desired entry has `poke = true`, `dots apply` runs `dots watch` as a background service of its own: a launchd agent on macOS (`dev.dots.watch`), `systemd --user` on Linux (`dots-watch.service`). dots generates the unit (it runs the absolute path of the `dots` binary that applied it, with `HOME` and all four `DOTS_*_DIR` pinned, so a service manager with a different environment still finds your state), owns it like any other file, and removes the service and the unit again when no entry has `poke`. Moving or upgrading the `dots` binary rewrites the unit and restarts the service once, also when it had crashed. Planning (`plan`, `status`, `--dry-run`) writes nothing for it, and a `--files-only` run (`dots use`, `dots try`) leaves the unit and the service alone: the next full `dots apply` adds or removes both.

- **Status.** `dots status` shows a `dots watcher` row in the services (package `@dots` in `--json`) with the state `running`, `stopped` or `failed`, read in the same single `launchctl print` / `systemctl` call as the other services. A desired watcher that is not running makes `status` not `ok`; `dots apply` starts it again. The row also shows while the watcher is still owned after the last `poke` went (the next `dots apply` takes it down), and then `status` is not `ok`. A repo without `poke` that never ran the watcher has no row. On Windows the entries are linked and recorded, and the row reads `n/a on this platform`.
- **Log.** On macOS stderr goes to `~/.local/state/dots/logs/watch.log` (under `$DOTS_STATE_DIR` when set). On Linux read it with `journalctl --user -u dots-watch`.
- **Stopping it by hand**, for example when you downgrade to a dots that does not know the service (it would leave the watcher running): `launchctl bootout gui/$UID/dev.dots.watch` on macOS, `systemctl --user disable --now dots-watch` on Linux. Delete the unit too (`~/Library/LaunchAgents/dev.dots.watch.plist`, `~/.config/systemd/user/dots-watch.service`) so it does not come back.
- `@dots` is the owner name of services dots manages itself, so a package named `dots` with its own `[service]` is independent of the watcher.

### Cached data, `checked_at` and `--refresh`

`status` and `outdated` do not ask the providers every time:

| Data | Cache | Default TTL | `ui.toml` |
|---|---|---|---|
| Installed versions | `~/.cache/dots/installed/<provider>.json` | 15 minutes | `[cache] installed` |
| Latest versions | `~/.cache/dots/latest/<provider>.json` | 6 hours | `[cache] latest` |
| Provider probes: availability (`pi --version`), service managers (`brew services list`), dependency roots (`brew info --installed`) | `~/.cache/dots/probes/<hash>.json`, one file per command | 15 minutes | `[cache] installed` |

- Durations are a number and a unit: `30s`, `15m`, `6h`, `1d`. An invalid value is reported with the file and line, and the defaults are used.
- `status` (summary, `--all`, `<pkg>`) and the bare `dots` screen use fresh installed answers and never fetch latest versions. `outdated` fetches the latest versions whose cache is older than the TTL.
- `doctor`, `todo` (the list), `bins`, `which` and `why` read the same caches, so a warm `dots status` takes a fraction of a second even with hundreds of packages. All of them but `why` take `--refresh`.
- `plan` and `apply` always read the live state. `apply` and `upgrade` replace the installed cache of the providers they ran and empty the probe cache, so the next report shows the change even within the TTL; `adopt` and `restore` empty the probe cache too.
- `--json` of both commands has `checked_at: { "installed": <RFC 3339 UTC or null>, "latest": <RFC 3339 UTC or null> }`: the oldest fetch time among the cached answers the report used.
- `--refresh` (on `status`, `outdated`, `doctor`, `todo`, `bins`, `which`) ignores every TTL, ask the providers again and rewrite the caches (`--offline` skips the latest-version fetch).

## `dots pin` and `dots unpin`

```
dots pin <pkg> [<version>|<commit>] [--allow-downgrade] [--commit]
dots pin --from-build [<pkg>...] [--staged]
dots unpin <pkg> [--commit]
```

For most providers `dots pin <pkg> <version>` writes `version` into `package.toml` and
`dots pin <pkg>` pins the installed version. A package that declares `min_rev` (git working
copies, cargo git crates and script packages with `repo`, see
[providers](providers.md#min_rev-the-commit-your-config-needs)) takes a commit instead, and only
`min_rev` is written (the rest of the file keeps its bytes):

- `dots pin <pkg> <commit>` sets `min_rev`. Raising needs no flag: the new commit must contain the
  old one. Lowering (older or diverged) fails with `min-rev-downgrade`, and a commit dots cannot
  compare (unknown to the repo, offline) with `min-rev-incomparable`; `--allow-downgrade` writes
  it anyway. A value that is not a commit is `pin-unsupported`.
- `dots pin <pkg>` raises `min_rev` to the commit installed here, with the rules of
  `--from-build` below.
- `dots unpin <pkg>` removes `min_rev` and `pin_on_commit`.
- `--commit` commits the change as `dots: pin <pkg> min_rev <sha7>` like the other pins.

`dots pin --from-build [<pkg>...]` raises `min_rev` of every package with `pin_on_commit = true`
(or of the named ones) to the commit this machine **built**, read from what the provider
recorded (the build receipt, cargo's install record, the script's `version`), not from the
clone's HEAD. A package is kept as it is, with one line, when the build:

```
herdr-app: min_rev 4b58117 -> 9c1d2e3         # raised
herdr-app: build of 9c1d2e3 has local changes (-dirty), kept
herdr-app: 9c1d2e3 is not on origin/master, kept
herdr-app: built 2bffc21 is older than min_rev 4b58117, kept
herdr-app: built 2bffc21 and min_rev 4b58117 have diverged, kept
herdr-app: built 4b58117 is min_rev, kept          # nothing to raise
herdr-app: no build to read (...), kept
herdr-app: cannot compare built 2bffc21 with min_rev 4b58117 (...), kept
```

Kept is never an error: the exit code is 0 and the commit goes through. A package named
explicitly that has no `min_rev` is `pin-unsupported`.

`--staged` is for a pre-commit hook. It writes the new `min_rev` into the git index copy of
`package.toml` (made from the staged blob, only that line replaced) and into the working-tree
file, so a partial commit gets the pin and nothing else and the next commit does not revert it.
If the staged `min_rev` already differs from `HEAD`'s, a hand edit wins and the package is kept
(`min_rev is changed in the staged package.toml (a hand edit), kept`). During a merge, rebase or
cherry-pick it does nothing (`pin --from-build --staged does not run during a merge`).
`DOTS_NO_PIN=1` skips `--from-build` for one commit (`DOTS_NO_PIN=1 git commit ...`); another
running dots makes it skip too. dots does not install the hook; the repo's pre-commit hook gets
one line:

```sh
dots pin --from-build --staged
```

`--json` (`dots/pin@1`) keeps its old fields and adds `packages: [{name, from, to, kept_reason}]`
(`to` is null when kept, `kept_reason` null when written), `staged` (bool) and `skipped` (a
reason string when the whole run was skipped, else null).

## `dots apply`, `dots upgrade` and sudo steps

`dots apply` has three modes for the steps that need root (see "Sudo steps" in `providers.md`):

| Command | Sudo steps | Password |
|---|---|---|
| `dots apply` | skipped, with everything that depends on them; listed in a warning at the end | never asked |
| `dots apply --with-sudo` | run, with everything else | asked once at the start: a cached credential, else on the terminal, else (no terminal) an askpass dialog. A refused terminal password fails root steps with `sudo-failed`; with no terminal and no dialog, or a cancelled one, they are skipped with `sudo-unavailable`/`sudo-declined` (exit 0) |
| `dots apply --sudo-only` | the only steps run, with their `pre_install`/`post_install` hooks and root settings | asked once at the start |

`--with-sudo` and `--sudo-only` conflict. Skipped steps are not failures: if everything else succeeded the exit code is 0, and nothing skipped is recorded in `state.json` or `dots.lock`, so the next plain apply skips them and warns again. The warning:

```
[!] 5 steps need sudo and were not applied:
    + orbstack        brew          requires_sudo
    + locale          script        needs_root
    ~ com.apple.foo   defaults setting  root
    + herdr-thing     brew          depends on orbstack
  -> dots apply --sudo-only   (or dots apply --with-sudo for everything)
```

With `--sudo-only`, a sudo step whose ordinary dependency is not installed yet is skipped with the reason "run `dots apply` first"; the ordinary steps are not applied and one line gives their count. Files, ordinary settings and services are left for a plain `dots apply` (run it after `--sudo-only` to finish the sudo packages' files). `dots upgrade` takes the same `--with-sudo` / `--sudo-only` flags (they conflict) with the same meaning: a plain `dots upgrade` skips the packages whose step needs sudo (and their dependents), records nothing for them, warns with the list and `dots upgrade --sudo-only` / `--with-sudo` suggestions, and exits 0. When `dots` runs as root, sudo steps are ordinary: a plain apply runs them and prints no warning.

`--json` (`dots/apply@1`, and `dots/upgrade@1` for `dots upgrade`) carries `sudo: { mode: "skip"|"with"|"only", skipped: [{ name, kind, provider, reason }], not_applied_ordinary }` and `sudo_auth: { method: "cached"|"terminal"|"askpass"|null, authorized } | null` (how root was obtained; null when no root was needed); skipped package steps appear in `results` with status `skipped-sudo` (or `skipped-due-to-dep`, `not-selected` for `--sudo-only`). `dots plan --json` marks each step with `sudo` (the reason, or null) and counts them in `summary.sudo_steps`; the plan's "Heads up" says that N steps need sudo and a plain apply skips them.

### Do not run dots with `sudo`

`sudo dots apply --with-sudo` is refused with `error[run-as-root]`: under sudo every command (each package's `check`, `version`, `git` over ssh) would run as root with your `HOME`, and state, logs and installed files would end up root-owned. Run `dots apply --with-sudo` as yourself; dots asks for the password once and runs only the steps that need root as root. `--help` and `--version` still work. A real root login (a container or CI job as root, no `SUDO_USER`) is not sudo and works as before. To run under sudo anyway, set `DOTS_ALLOW_SUDO=1`.

### Commands never prompt, and queries time out

Every command dots runs for a package that is not `interactive` runs detached from your terminal (its own session, stdin at `/dev/null`), with `GIT_TERMINAL_PROMPT=0` and `GIT_SSH_COMMAND="ssh -o BatchMode=yes"` (unless you set `GIT_TERMINAL_PROMPT`, `GIT_SSH_COMMAND` or `GIT_SSH` yourself). ssh and git prompt on the terminal, not stdin, so a host-key or passphrase question that nobody could see used to hang a plan; now it fails at once. This also covers installs: a `git+ssh` fetch with an encrypted key and no ssh-agent fails instead of waiting invisibly (add the key to the agent, or run the command yourself once). `GIT_SSH_COMMAND` takes precedence over `core.sshCommand` in your git config; if you rely on that, set `GIT_SSH_COMMAND` yourself. `~/.ssh/config` still applies. `sudo` and `interactive` commands keep the terminal.

The read-only questions a plan asks (a script's `check`, `version` and `latest`) have a 60 second limit (`DOTS_QUERY_TIMEOUT`, e.g. `90s` or `5m`; never longer than the script's own `timeout`). A `version` or `latest` that times out is unknown, with a `version-query-timeout` warning; the plan goes on. A `check` that times out is `error[query-timeout]` naming the command, for that package only: `dots plan` still shows the rest of the plan and exits 1, and `dots apply` stops before changing anything, since the state of that package is unknown.

## `dots todo`: manual actions

Steps software cannot do for you (granting a permission, clicking an enable button, changing the
login shell) are one markdown file each, `packages/<pkg>/manual/<id>.md`:

```markdown
---
id: tailscale                 # optional, defaults to the file name; full id is <pkg>/<id>
title: Tailscale CLI with HTTPS certificates
when: 'os = "macos"'          # optional platform condition
after: always                 # install (default) | files | always
check: 'tailscale status --json | grep -q CertDomains'   # optional; exit 0 means done
requires: [logout]            # logout | reboot | restart-app:<name>; shown as badges
revision: 1                   # bump when the steps change: pending again on every machine
interactive: false            # needs a terminal (parsed and badged; apply does not walk them yet)
---

1. Install the CLI from the Tailscale app.
2. Enable HTTPS certificates at https://login.tailscale.com/admin/dns.
```

Unknown front matter keys are errors (`dots lint` reports `manual-invalid`, and
`manual-duplicate-id` for two files with one id; `when` is checked like every other condition).

```
dots todo                          # pending actions, with requires badges
dots todo show <pkg>/<id>          # the markdown, plain text
dots todo done <pkg>/<id> [--note <text>]
dots todo skip <pkg>/<id>          # not listed again until its revision increases
dots todo reopen <pkg>/<id>        # pending again on this machine (no-op if it already is)
dots todo check                    # run the checks, close what passes
```

An id is `<pkg>/<id>` or the address `pkg:<pkg>/manual:<id>`.

`dots todo reopen` also works on `skipped` and automatically closed (`auto`) actions, records the time, and succeeds without changing anything when the action is already pending. An unknown id fails like the other subcommands. `dots todo --json` has each action's markdown `body` (without the front matter), the same text `dots todo show <id> --json` returns, so one call reads the whole list.

- **When an action exists.** Its package is active, its `when` holds and, for `after: install`,
  the package is installed (or dots owns it). `after: files` and `after: always` need only the
  active package.
- **Per machine.** The record (`status` pending/done/skipped/auto, `revision`, `at`, `repo_rev`,
  `note`) is in `state.json` under `manual`, so doing it on the laptop says nothing about the
  desktop. A record counts only for the revision it was made against: raising `revision` reopens
  the action everywhere, including where it was skipped.
- **Checks** run in two places only: at the end of `dots apply` and on `dots todo check`, each
  through `/bin/sh -c` in the package directory with a 10 second timeout (a timeout is "not
  yet"). A passing check closes the action as `auto`. An `after: always` action closed by its
  check opens again when the check stops passing (login shell, group membership). `status`,
  `plan` and a bare `dots todo` only read the record, so they never run your commands.
- **Where they show.** `dots status` lists them under TODO (`dots status --all` includes the
  closed ones), `dots plan` adds "N manual actions pending, 1 requires logout" to Heads up, and
  `dots apply` ends with the same line (`data.manual` in `--json`).
- The logout / reboot requirements settings raise are listed by `dots todo` too, marked
  `[from a setting]`; they close themselves once the setting reads as declared.

Not done yet: `interactive` actions are not run one by one at the end of `apply`, `show` does
not render the markdown with termimad or offer to open links, and a hook cannot wait on a
manual action.

### Pending `post_install` hooks

`[hooks] post_install` runs when dots installs or upgrades the package. A package dots only
*adopted* (it was already installed) never had its setup run, so that hook is owed:

- `state.json` records `hooks_pending` for an adopted package that declares `post_install`, and
  for a `post_install` that was skipped (an earlier hook of the package failed). `hooks_failed`
  already covered a hook that ran and failed.
- `dots plan` lists the hook (`adopted, never ran` / `failed last run`), `dots apply` runs it and
  clears the entry, `dots status` shows `<pkg>:post_install` as pending.
- A package dots installed before this record existed has no entry and is assumed done: only
  adoptions and failures from now on are owed, so nothing re-runs after an upgrade of dots.
- The hook script is not hashed, so editing it does not run it again.

## `dots why <pkg>`

Explain why a package is (or is not) on this machine: every inclusion path as a tree from the
machine through its bundles and requirements, the chosen provider with the reasons for the
choice, and the version constraints with their sources.

```
dots why <pkg>
```

Exit codes: `0` when the package is known (including when it is inert, excluded or not
included), `1` when the package does not exist in the repo or resolution found an error
(cycle, collision, conflict, unknown name). A package that has no usable provider is a
warning here (`no-provider-satisfies`), because the provider section explains it.

```
$ dots why rust
rust: active
machine
└─ cli
   ├─ jless
   │  └─ requires rust >=1.80
   └─ kv
      └─ requires rust >=1.80

provider: cargo
  apt skipped: needs root
  cargo chosen: first usable in the priority list for `debian`

version constraints:
  >=1.80  from required by jless (packages/jless/package.toml)
  >=1.80  from required by kv (packages/kv/package.toml)
```

A path whose condition is false is shown marked `(inactive: `<when>` is false)`. A package
installed by a provider that is not its preferred one stays on it and `why` prints the
`dots migrate <pkg> --to <provider>` hint.

`--json` data: `package`, `status` (`active`, `inert`, `excluded`, `replaced`,
`not-included`), `paths[]` (each with `text`, `active`, `steps[]` and `conditions[]`),
`provider` (`chosen`, `ranking`, `candidates[]`, `reasons[]`, `hint`) and `constraints[]`.

Provider implementations are not part of this build yet, so every provider currently reports
"not implemented in this build".

## `dots log`

What dots did on this machine, newest first, joined with the repo's commits. `dots log --json` has `runs`: one entry per journal run, newest first, `{ run, ts, command, changes, failures, machine, rev }`. `command` is the command line that started the run (`apply`, `upgrade bottom`, `adopt ~/.zshrc`) and is `null` for runs recorded before commands were kept. `dots restore <run>` undoes a run; the History panel of `dots ui` uses these fields.

## `dots watch`

```
dots watch [--list]
```

Some apps watch their config folder without following symlinks, so an edit made behind a `link` goes unseen. `dots watch` sets the access and modification times of the link itself (like `touch -h`) when its source in the repo changes. It never relinks, rewrites or follows the link, and it never touches the source.

- **What it pokes.** Only owned `link` entries with `poke = true` (opt-in, default `false`, `link` only: `poke` on another mode is `poke-not-link`). The set comes from `<state>/files.json`, with each source resolved through `<state>/active`. A file entry is poked when that file changes. A folder entry is poked when anything under the folder is created, modified, removed or renamed. When entries are nested, each one that contains the changed path is poked. A link that was replaced by a real file, or removed, is left alone.
- **Ignored.** Anything with a `.git` component below the watched source (the checkout itself may live anywhere), and editor temporary files: names ending in `~`, `.swp`, `.swx` or `.tmp`, names starting with `.#`, vim's `4913` probe and `.DS_Store`. An event that only names ignored paths pokes nothing. Keep `poke` on config-only sources: the app's own writes inside a linked folder poke the link again.
- **Its own pokes.** Poking a link whose real location lies inside a watched source is not treated as a change, so links that sit inside each other's sources do not poke each other in a loop.
- **Lost events.** When the file system reports that it dropped events (overflow, rescan), every link in the set is poked once.
- **Grouping and latency.** Events are grouped, and each link is poked once after the sources have been quiet for about 200 ms. On macOS the file system events (FSEvents) can themselves lag by up to about a second under load, so allow for that on top of the window.
- **Reload.** `dots watch` reloads its set when `files.json` or `active` changes (after `dots apply` or `dots use`), without a restart. A source that does not exist is skipped with a warning on stderr and looked for again every few seconds, so a source that is deleted and recreated is watched again (and its link poked) without a ledger change.
- **Process.** It runs in the foreground until SIGINT or SIGTERM, then exits 0 (the signals are handled only by this command), and sleeps while nothing happens. It takes no dots lock and never writes `files.json`. It prints one line to stderr per batch (`poked 2 links`), and one per link with `-v`. On Linux, when the inotify limit is reached (`fs.inotify.max_user_watches`), it says so once, with the sysctl to raise, and keeps watching what fits. On Windows it exits with `not-implemented`: the link watcher supports macOS and Linux.
- **Service.** You normally do not start it yourself: `dots apply` runs it as a background service while any entry has `poke`.
- **`--list`.** Prints the watch set (each link, its resolved source, and whether the source exists) and exits 0. `dots watch --list --json` is one `dots/watch@1` document with `entries: [{ dst, src, exists }]`. `--json` without `--list` is a usage error (exit 64) on every platform.

## `dots ui`

A full-screen view of everything `dots status`, `todo`, `log`, `facts` and friends report, with
the same actions one key away.

```
dots ui [--no-mouse]
```

The screen is a row of drill-down columns: the views (Home, Bundles, Packages, Files, Todo,
History, Sources, Machine, Overrides, each with a count of what needs attention), the list of
the focused view, the details of the highlighted item and a preview of what is under it. Wide
terminals (140 columns or more) show four columns, 100 or more three, 60 or more two, and
narrower ones a single column with a breadcrumb. The full guide (every panel, the default keys,
mockups) is §11 of [UX.md](../UX.md).

Folders: when `packages/` or `bundles/` holds [category folders](../README.md#core-concepts), the Packages and Bundles lists show them as folder rows with an item count and a count of what needs attention. Enter opens a folder in the next column, and the breadcrumb follows (`Packages › desktop › linux`). "Needs attention" at the top still lists every package that needs attention, from all folders, each with its category. `/` on a list or folder searches every item in the folders below it and shows the matches flat, each with its category. Packages that no bundle on this machine uses (a Linux folder on a Mac) are listed dimmed in their folder under "Not used on this machine"; they count toward the folder's package count, never toward attention. Package details show the package's folder (`packages/cli/ripgrep`). A repo without folders looks as before.

Keys (all can be changed in `ui.toml` under `[keys]`, e.g. `tick = "x"`): `j`/`k` or the arrows
move, `l`/Enter opens, `h`/Backspace goes back, Tab moves between sections, `1`-`9` jump to a
view, `/` filters (`n`/`N` for the next match), `.` lists the actions of the highlighted item
with the command each one runs, `:` runs any `dots` command, `r` refreshes the focused column
and `Ctrl-r` refreshes everything (including the version checks), `?` shows every key. Actions
that change something show the command and ask first; the answer defaults to No.

Mouse: click selects, double-click opens, the wheel scrolls the column under the pointer and
right-click shows the actions. Hold Shift (Option on iTerm2) to select text while the mouse is
captured, or start with `--no-mouse` (`mouse = false` in `ui.toml`).

Commands that print progress or ask questions (`apply`, `upgrade`, `init`, `migrate`, `try`,
`use`, `override edit`) get the whole terminal while they run; press a key afterwards to come
back. With `home = "ui"` in `ui.toml`, a bare `dots` in a terminal opens this view instead of the
dashboard.

`dots ui` refuses to start (exit `64`, `usage-error`) when stdin or stdout is not a terminal,
with `--json`, with `TERM=dumb` or with `DOTS_UI=plain`; `dots status` shows the same overview as
text. With `NO_COLOR` it draws without color, using words and symbols for every state.

### `ui.toml`

Preferences live in `~/.config/dots/ui.toml`, per user and not in the repo. An unknown key or an
invalid value is reported with the file and line, and the default is used for that key only; the
other keys keep their values. Only a TOML syntax error discards the whole file.
The keys that affect the output of every command are `color`, `icons`, `theme`, `hyperlinks`,
`notify` and `pager` (see UX.md §2). These are the ones for `dots ui`:

| Key | Values | Default | Meaning |
|---|---|---|---|
| `mouse` | `true`, `false` | `true` | capture the mouse in `dots ui` (`dots ui --no-mouse` overrides it for one run) |
| `home` | `"dashboard"`, `"ui"` | `"dashboard"` | with `"ui"`, a bare `dots` on a terminal opens `dots ui`. Any argument, `--json` or a pipe still prints the text dashboard |
| `[previewer] markdown` | command | built-in renderer | renders todo bodies; markdown on stdin, `{width}` replaced by the preview width, ANSI colors kept |
| `[previewer] text` | command | built-in renderer | renders file contents |
| `[previewer] diff` | command | built-in structural diff | renders diffs (falls back to `text` when only that is set) |
| `[keys]` | action = key | see below | rebind actions |
| `[cache] installed` | duration | `15m` | how long installed versions are reused |
| `[cache] latest` | duration | `6h` | how long latest versions are reused |
| `[web] edit` | `"here"`, `"external"` | `"here"` | what the Edit button in `dots web` does: edit in the page, or open your editor |
| `[web] editor` | command | system default app for text files | the external editor for `dots web`; the file path is added as the last argument (no shell; `$EDITOR` is not used) |

A previewer that is not on `PATH`, or that fails, falls back to the built-in renderer, and the
status bar of `dots ui` says so. `[cache]` applies to the CLI too (`status`, `outdated`).

```toml
mouse = true
home = "dashboard"

[previewer]
markdown = "glow -s dark -w {width} -"        # glow renders markdown
# markdown = "bat -l md --color=always --style=plain"   # bat highlights it instead
diff = "bat -l diff --color=always --style=plain"

[keys]
tick = "x"                  # Space stays free
move_down = "j down ctrl-n" # several keys: separate them with spaces

[cache]
installed = "5m"
latest = "1d"
```

**`[keys]`.** Each entry is `action = "key"`; a value with several keys, separated by spaces,
binds all of them. A binding replaces that action's defaults and takes the key away from any
other action that had it. A key is one character (`x`, `G`, `/`), or a name: `enter`, `esc`,
`tab`, `backtab`, `space`, `backspace`, `delete`, `up`, `down`, `left`, `right`, `home`, `end`,
`pgup`, `pgdn`, `f1`-`f12`, with optional `ctrl-`, `alt-` and `shift-` prefixes (`ctrl-r`,
`shift-down`). An unknown action or an invalid key is reported in the status bar when the view
opens, and the default stays. The action names and their default keys:

| Action | Default | Action | Default |
|---|---|---|---|
| `move_down` | `j` `Down` | `tick` | `Space` |
| `move_up` | `k` `Up` | `skip` | `s` |
| `back` | `h` `Left` `Backspace` | `check` | `c` |
| `open` | `l` `Right` `Enter` | `open_link` | `o` |
| `top` | `g` `Home` | `refresh` | `r` |
| `bottom` | `G` `End` | `refresh_all` | `Ctrl-r` |
| `page_down` | `Ctrl-d` `PgDn` | `apply` | `a` |
| `page_up` | `Ctrl-u` `PgUp` | `upgrade` | `u` |
| `preview_down` | `J` `Shift-Down` | `diff` | `d` |
| `preview_up` | `K` `Shift-Up` | `edit` | `e` |
| `next_section` | `Tab` | `adopt` | `A` |
| `prev_section` | `Shift-Tab` | `pager` | `p` |
| `filter` | `/` | `command` | `:` |
| `next_match` | `n` | `menu` | `.` |
| `prev_match` | `N` | `help` | `?` |
| `quit` | `q` `Esc` | `view_1` ... `view_9` | `1` ... `9` |

## `dots edit`: open, read or write a source file by name

```
dots edit <target> [--kind package|file|bundle|override|todo|machine] [--machine]
dots edit <target> --json
dots edit <target> --write --expect <sha|none> [--json]
```

One resolver turns a target into one file, and three modes use it.

| Target | File |
|---|---|
| `ghostty` | the package's `package.toml` (or the bundle of that name) |
| `ghostty:config/macos` | that file inside the package directory |
| `desktop` | the bundle's `.toml` |
| `pkg:ghostty`, `pkg:ghostty/setting:font_size`, `<alias>:<name>` | the override file `dots override edit` uses (`--machine` for the machine scope) |
| `karabiner/permissions` | the package's `manual/permissions.md` |
| `machine` | the machine file |

A name that is both a package and a bundle (or a package and an upstream alias) fails with
`edit-ambiguous-target`; `--kind` picks one. A `<pkg>:<relpath>` that leaves the package
(`..`, an absolute path, a symlink out) is `edit-outside-target`, a directory or a missing name is
`edit-unknown-target` (with a "did you mean"). Items of a followed upstream are read-only:
`edit-followed-item` for the editor and for `--write`, with the override address to edit instead;
`--json` still reads them (`read_only: true`).

**Editor mode** (no flag): runs `$VISUAL`, else `$EDITOR`, else `vi` on the path and waits. A new
override starts from its scaffold and is removed again if it is left unchanged, so a GUI editor
must wait for the window to close (`VISUAL="code --wait"`); otherwise the scaffold is removed at
once. A failing editor is `editor-failed`.

**`--json`** opens no editor and returns `{target, kind, path, exists, read_only, language,
content, sha}`. `sha` is the SHA-256 (lowercase hex) of the bytes, `null` when the file does not
exist (then `content` is the override scaffold, or empty, and nothing is created). `language` is
`toml`, `markdown`, `json`, `yaml` or `text`. Only UTF-8 files up to 1 MiB are read:
`edit-not-text`, `edit-too-large`.

**`--write --expect <sha|none>`** reads the new content from stdin and saves it only if the file's
current sha is `<sha>` (`none`: the file must not exist). Otherwise it exits 1 with
`edit-conflict`, writes nothing, and `data.current_sha` holds the sha on disk (`null` when
missing). Missing parent folders are created for package files and overrides only. The write is
atomic (a temp file in the same folder, then a rename) and keeps the file's mode. Afterwards the
repo is linted and the result lists the diagnostics that point into the saved file:

```
$ printf 'schema = 1\nname = "ghostty"\nbogus = 1\n' | dots edit ghostty --write --expect <sha> --json
{"data": {"target": "ghostty", "kind": "package", "written": true, "created": false, "sha": "...",
 "valid": false, "diagnostics": [{"severity": "error", "code": "schema-unknown-key", "line": 3, "col": 1, ...}], ...}}
```

The exit code is 0 whatever the diagnostics say; `valid` is whether the repo still loads. A bad
`--expect` value (not `none` or 64 lowercase hex digits) is exit 64.

## Sources and `dots search`

A *source* is someone else's dots repository. A source is written as:

| Form | Meaning |
|---|---|
| `owner/repo` | a GitHub repository (cloned over https) |
| `github:owner/repo[@ref]` | the same, at a branch, tag or commit |
| `git+ssh://[user@]host/path[#ref]` | any git server over ssh |
| `git+https://host/path[#ref]` | any git server over https |
| `./dir`, `../dir`, `/abs/dir`, `~/dir` | a local git repository (its committed history; uncommitted edits are not seen) |

`#ref` on the `git+` forms is how those spell a ref; `[[upstream]] follow` carries it in `dots.toml`.
Anything else (a bare word, `a/b/c`, a plain `https://` URL) is `source-invalid`. Where a command takes
`<source>:<name>`, the name is whatever follows the last `:` that is a valid item name, so
`ofirgall/dotfiles:cli` and `github:ofirgall/dotfiles@main:cli` both work.

Remote sources are kept as bare git mirrors under `<cache>/remotes/` (`~/.cache/dots/remotes/`):

- A mirror is cloned the first time a source is read and fetched on every later read.
  If the fetch fails the cached copy is used, with a `source-cache-stale` warning.
- `--offline` never touches the network: it reads the mirror as it is, or fails with
  `source-not-cached`. A commit that is already in the mirror (a rev pinned in `dots.lock`)
  is read without fetching.
- A lock file beside each mirror keeps two dots processes from writing it at once; the second
  waits (up to two minutes, then `source-busy`).
- Reading never runs anything from the source: files are unpacked from the git object database
  (no checkout, so no hook, filter or attribute applies), and entries that would land outside
  the target directory are skipped (`source-entry-skipped`).

```
dots search <source> [<query>]
```

Lists the bundles and packages a source offers, with their descriptions. `<source>` is an address
above, or the alias of an `[[upstream]]` in your `dots.toml`. The query is optional: every word
must appear (case-insensitively) in a name or description. Bundles are listed before packages, and
name matches before description matches. The last line is the `dots add` command for the first hit.

`--json` (`dots/search@1`):

```json
{
  "source": { "input": "ofirgall/dotfiles", "url": "github:ofirgall/dotfiles", "kind": "github", "ref": null, "alias": null },
  "commit": "<40 hex>",
  "sync": "cloned | fetched | offline | stale | present",
  "query": "fast",
  "results": [
    { "kind": "package", "name": "fd", "description": "A fast find alternative",
      "address": "ofirgall/dotfiles:fd", "matched": "description" }
  ],
  "counts": { "bundles": 0, "packages": 1 }
}
```

`matched` is `name`, `description`, or `null` when there is no query. `address` is what `dots add`
takes (the alias is used when you searched by alias). A failed search has `data: {}` and the error
in `errors[]` (`source-invalid`, `source-unreachable`, `source-not-cached`, `ref-not-found`,
`source-not-dots-repo`, `git-missing`).

## `dots add`: follow or copy

```
dots add bundle|pkg <source>:<name> [--copy] [--category <path>] [--as <name>] [--exclude <pkg>]... [--dry-run] [--yes] [--accept-skills] [--commit]
dots add bundle <name>                       # turn on one of your own bundles on this machine
```

`--category <path>` (with `--copy`) writes the copy to `packages/<path>/<name>/` or `bundles/<path>/<name>.toml`. Without it the copy goes to the category `flat`. An item already in your repo keeps its location. See [categories](../README.md#core-concepts).

`<source>` is an address (above) or the alias of an `[[upstream]]` you already follow. The kind is
spelled out, so `dots add pkg` looks only at packages: a name that is a bundle there fails with
`add-wrong-kind` and the command to run instead. `add bundle <name>` with no source adds one of
your own bundles to this machine's `machine.toml` (after the same preview). `--no-deps` is only
available with `--copy`.

Agent skills in the source are a separate question, asked after the one about code (see
[Skills from a followed source](#skills-from-a-followed-source)). `--yes` never accepts a skill;
`--accept-skills` accepts the ones the run shows and answers nothing else. Without either, a
followed package is added and its skills are held, with a warning that names `dots skill accept`.
`--copy` is stricter: the copy is yours afterwards and nothing checks it, so a skill that is not
accepted stops `--copy` with `skill-not-accepted` and nothing is written.

**Follow** (the default) writes an `[[upstream]]` entry to `dots.toml` and pins the rev in
`dots.lock`. No files are copied into your repo.

```toml
# dots.toml
[[upstream]]
alias  = "ofirgall"                        # the repo owner, or the directory of a local path
url    = "github:ofirgall/dotfiles"
follow = "main"                            # only when you gave a ref
import = ["bundle:cli", "pkg:ghostty"]     # grows with every `dots add` from this source
rename = { "pkg:ghostty" = "ghostty-ofir" }  # set by --as
```

```toml
# dots.lock
[[upstream]]
alias = "ofirgall"
rev = "<40 hex>"

[[content]]
item = "ofirgall:pkg:ghostty"              # also ofirgall:bundle:cli
rev = "<40 hex>"
tree = "<git tree id of packages/ghostty at that rev>"
```

The pinned rev is unpacked once, read-only, at `~/.local/share/dots/upstreams/<alias>/<rev>/`
(from the mirror, never through git's checkout, so nothing from the source runs). Links and renders
of followed files point into it, and it keeps working offline and when the source is gone. The
imported items, and everything they need (a bundle's `include` and members, a package's
`requires`), are in your resolved set on every machine that uses this repo, so `plan`, `apply`,
`status` and `why` treat them like your own; they say where each came from. `why`, `status <pkg>`,
`plan` and `apply` carry a `followed` object (`alias`, `url`, `rev`, `name`) in `--json`.

- **Names.** A followed item is addressable as `<alias>:<name>` and by its bare name. A bare name
  that a local item or another upstream already has is `name-collision`, naming both; `--as <name>`
  (the `rename` key) moves the added item, and for an item it pulls in you add a `rename` entry by
  hand. Nothing shadows silently.
- **Customizing.** Your overrides (`overrides/packages/<name>/override.toml`) apply on top of the
  upstream's effective definition. Files of a followed package cannot be `adopt`ed into the
  checkout (`adopt-followed`): use `adopt --machine`, or take the package over with `eject`.
- **Isolation.** Each upstream resolves on its own, with its own `[[upstream]]` entries (pinned by
  the `dots.lock` committed in it, so a chain C -> B -> A is reproducible from C's lock) and its
  committed `overrides/`. Its machine profiles, machine overrides and `platform_extra` never apply.
  Upstreams that follow each other are `upstream-cycle`. The upstream's `dots.toml` (priorities,
  tags, paths, provider definitions, platforms) is the lowest layer under yours, and its
  `[settings]` values are the `upstream` scope of the settings precedence.
- **Running it twice** changes nothing; adding another item from a source you follow extends its
  entry and keeps its pin (`dots pull` moves pins).

**Copy** (`--copy`) copies the item's directories into `packages/<name>/` (a bundle: its file and
the packages it needs, from that repo) and records where they came from. A copy has no runtime
dependency on the source:

```toml
[origin]
repo = "github:ofirgall/dotfiles"
path = "packages/ghostty"
rev  = "<40 hex>"          # the merge base for later pulls
tree = "<git tree id of that path at that rev>"
```

A package that uses `//` paths cannot be copied (`add-copy-blocked`). With `--as` a copied package
is renamed (`name` is rewritten, `origin.path` keeps the source path). A name that already exists
locally is `name-collision`.

**Preview on this machine.** Before asking, `add` compares what it would bring with what is on
this machine and prints the result under "On this machine". It is read-only: it writes nothing,
installs nothing and runs no code from the source (a script package's `check`, a declarative
provider's commands and the like are not started, so such a package shows `new` with the note
"not checked"). Provider `installed()` reads are made, as in `status`. It is also shown with
`--dry-run`, which stops there.

| package verdict | meaning |
|---|---|
| `+ new` | not on this machine |
| `= adopt` | already installed outside dots (say, by brew); dots takes it over and reinstalls nothing |
| `↑ upgrade` | installed, but older than what the package asks for |
| `⚠ shadow` | another copy of its binary, owned by nobody, is already on `PATH`; the line says which copy wins and offers `--exclude <pkg>` |
| `✗ conflict` | cannot be added here (for example it replaces a package you already have) |

| file verdict | meaning |
|---|---|
| `+ new` | the destination does not exist |
| `= same` | already as the package wants it |
| `⚡ replace` | exists, is not owned by dots and differs: shown as a diff, and backed up first |
| `~ edit` | a file dots owns that the package changes |
| `✗ blocked` | cannot be written (for example a parent is a file) |

```
 On this machine

   Packages: 3 new - 1 shadow. Files: 1 new.

   +  fd       brew fd, not installed
   !  fzf      brew fzf, not installed; fzf already exists at ~/.local/bin/fzf
      -> dots add ... --exclude fzf
      -> fzf at ~/.local/bin/fzf: no owner; it comes first on PATH, so it keeps winning
```

`--exclude <pkg>` (repeatable; follow mode and `add bundle <name>`) keeps a package of the source
off this repo: it is saved as `exclude = ["fzf"]` on the `[[upstream]]` entry, so it survives
`dots pull`. A name the source does not bring in is `add-exclude-unknown`. `--copy` has no
`--exclude` (delete the package from the copy).

**Code and confirmation.** Both modes show the items to be added and the code review (see below);
`--dry-run` stops there, `--yes` accepts it. Without `--yes`, an add whose review has code to read
asks, or fails with `review-required` when there is no terminal; an add with no code asks a plain
question, or fails with `confirmation-required`. `--commit` commits `dots.toml` and `dots.lock`
(or the copied files) with `Dots-Op: add` and `Dots-Origin: <source>@<rev>` trailers.

`--json` (`dots/add@1`, see `schemas/dots-add.schema.json`): `mode` (`follow`|`copy`), `kind`,
`name`, `as`, `source` (`input`, `url`, `kind`, `ref`, `alias`, `rev`), `items` (each with `kind`,
`name`, `as`, `description`, `explicit`, `scripts`, `hooks`), `counts`, `dry_run`, `applied`,
`files`, `not_copied`, `commit`, the `review` object and the `preview` object. `preview` has
`packages[]` (`name`, `provider`, `native`, `verdict`, `have`, `want`, `managed`, `unchecked`,
`note`, `shadow` with `bin`, `path`, `owner`, `wins`), `files[]` (`package`, `dst`, `mode`,
`verdict`, `note`, `backup`, `diff` with `kind` and `lines[]`), `counts.packages` and
`counts.files` (one integer per verdict), `skipped[]` and `read_only: true`. With `mode: "enable"`
(`add bundle <name>`), `source` and `review` are empty placeholders (all-zero `rev`). A failed add has `data: {}`; its errors
include `add-wrong-kind`, `add-item-not-found`, `name-collision`, `add-copy-blocked`,
`add-option-unavailable`, `upstream-cycle`, `review-required`, `review-declined`.

## Patch layers and `dots adopt --as-patch`

A followed file is the upstream's: dots never edits its checkout. To change it anyway, keep a
**patch** in your own repo. A patch is a unified diff in
`overrides/packages/<pkg>/files/home/<path below home>.patch` (`files/root/<absolute path>.patch`
outside home), the override layer's path plus `.patch`. The same file under
`machines/<profile>/overrides/` or the machine-local `overrides/` (`~/.config/dots/overrides/`)
works the same, applied in that order after the repo's.

- A patch applies to the text of the layer before it, **exactly**: every context and removed line
  must be where the hunk says (no fuzz, no line offset). It works on `link`, `copy` and `render`
  files. A `link` or `copy` entry with a patch becomes a render of its source and the patches:
  the destination is a generated file (with the generated header where the format allows
  comments), no longer a link into the checkout.
- It is **all or nothing**. A patch that does not apply fails with `patch-does-not-apply`, naming
  the patch, the file and the first hunk that failed; nothing of that package is written by
  `apply` (its other files are left as they are), and the file on disk is never half patched.
- `dots pull` resolves the new rev first: a patch the new content breaks stops the pull
  (`pull-stopped`, naming the patch and hunk) and `dots.lock` stays as it was. Re-make the patch
  against the new text (or fix the hunk by hand) and pull again.
- **Where you see them.** `plan` and `apply` carry `patched: [{ package, dst, patches[] }]` and a
  "Patched" section; `status` items of a patched file have `patches[]` and `✎ patched (...)` in
  the detail; `why <pkg>` has `patches[]` and a `patched: <dst> by <patch>` line.

`dots adopt <dst> --as-patch [--machine]` turns an edit made to the file on disk into such a patch
instead of changing the source (which, for a followed file, plain `adopt` refuses with
`adopt-followed`). The patch is the difference between the text of the layers below it and the
edited file, so a second `--as-patch` replaces the patch with one against the source (and removes
it when the file is back to the source's text). With `--machine` it goes to this machine's
`overrides/` and does not travel with the repo. The patch is checked by rendering the file with
it before anything stays: when it would not reproduce the edited file (a template, several merged
layers or a structured format change the text), nothing is written and the error says to use
`--layer` or `--machine`. `--as-patch` cannot be combined with `--layer`. `--json` reports
`method: "patch"` with `target` the patch file. A `link` has no edit of its own to keep
(`adopt-unsupported`): write its patch by hand, with `diff -u`.

## `dots sources` and `dots pull`

`dots sources [--refresh]` lists every `[[upstream]]` (alias, source, followed ref, pinned rev, how
many commits the source is ahead, how many of the followed items changed, when the mirror was last
fetched) and every copy that carries an `[origin]` (and whether its source moved). It reads the
local mirrors and **never touches the network** unless `--refresh` asks for a fetch (`--offline`
always wins), so it is cheap enough for the TUI to run. A source it cannot read (`not-cached`,
`unreachable`, a failed fetch) is a state of that entry, not a failure of the command. For each
followed source it also says what a pull to the head would stop on (`pull_blockers`).

`dots pull [<source|item>] [--dry-run] [--to <rev>] [--yes] [--accept-skills] [--commit]` updates what you follow or
copied. The target is an alias, a source address, a copied item (`ghostty`, `pkg:ghostty`), or a
followed item (`<alias>:<name>` or its bare name); with none, every source is pulled, and a source
that cannot be reached is reported (`source-unreachable`, `source-not-cached`) while the others
carry on. Nothing from a source runs: trees come from the mirror's object database.

- **Followed** sources move to the head of the followed ref (or `--to <rev>`: any commit, a tag or
  a prefix; an older rev than the pin is fine). `dots pull` then resolves the repo against a
  *candidate* `dots.lock` and compares it with today: anything **new** that is wrong stops the
  pull with `pull-stopped` and the lock stays as it was. That covers an override whose target the
  new rev removed or renamed (`stale-override`, with the closest new address), a patch layer that
  no longer applies to the new content (`patch-does-not-apply`, naming the patch and the first
  hunk), a name collision and a repo that no longer loads. Problems that already existed before
  the pull do not block it. Then only the code that changed since this machine last accepted it
  is reviewed (see below), you confirm, and `dots.lock` is written: the `[[upstream]]` rev and
  the `[[content]]` rows. Nothing else is written, so reverting the lock commit undoes the pull.
- **Copies** get a three-way merge per file with `git merge-file`: base is the copy's `[origin]`
  rev, theirs the source's new rev, ours your local files. Files only upstream changed are
  replaced, files you changed alone are kept, files added or removed upstream are added or
  removed. A file both sides changed is merged line by line; one you changed that upstream
  deleted (or the reverse) keeps your version and counts as a conflict. Conflicts are left as the
  standard `<<<<<<< yours` / `=======` / `>>>>>>> theirs` markers and reported per file
  (`pull-merge-conflicts`, exit 1); `[origin]` moves to the new rev either way, so the next pull
  does not merge the same change twice, and nothing is committed with `--commit` while markers
  are in the files. A copy whose item left the source is kept and warned about
  (`pull-gone-upstream`); one whose base rev the source no longer has is `pull-base-missing`.
- `--dry-run` prints the same report (changes, code review, merge outcome, conflicts) and writes
  nothing. `--yes` accepts the confirmation and a `trust = "review"` code review; without a
  terminal and without `--yes` a pull with code to read fails with `review-required`, and one
  without it with `confirmation-required`. `--commit` commits the lock (or the merged copies)
  with `Dots-Op: pull` and `Dots-Origin: <source>@<rev>` trailers.

`dots sources --json` (`dots/sources@1`, `schemas/dots-sources.schema.json`): `refreshed`,
`offline`, `sources[]` (`name`, `alias`, `url`, `follow`, `rev`, `head`, `behind`, `changed`,
`state` = `ok|stale|not-cached|unreachable|error`, `detail`, `checked_at`, `imports`, `trust`,
`scripts`, `items[]` with `item`, `kind`, `name`, `change` = `same|changed|added|removed`,
`pull_blockers[]` with `code` and `message`) and `copies[]` (`kind`, `name`, `key`, `url`, `path`,
`rev`, `head`, `behind`, `moved`, `removed_upstream`, `state`, `checked_at`). `dots pull --json`
(`dots/pull@1`, `schemas/dots-pull.schema.json`): `dry_run`, `to`, `sources[]` (`name`, `mode` =
`follow|copy`, `from`, `to`, `behind`, `status` = `pulled|would-pull|would-conflict|conflicts|
up-to-date|blocked|unreachable|not-cached|error`, `items`, `blockers`, `review`), `applied`,
`files`, `commit`.

## `dots eject` and `dots uneject`

`dots eject <address> [--category <path>] [--dry-run] [--commit]` turns a followed package or bundle into a copy of
your own. A package with a held skill is refused (`skill-not-accepted`), since the copy would be
placed without anyone having read it; accept the skill first. The address is `pkg:<name>`, `bundle:<name>`, `<alias>:<name>` or a bare name. It writes
`packages/<category>/<key>/` (or `bundles/<category>/<key>.toml`; the category is `flat` unless `--category <path>` is given, and an item already in the repo keeps its place) with the source's files at the pinned rev and the
effective definition: the source's file, its committed `overrides/`, your `--as` rename and this
repo's `overrides/` of the item folded in (`platform` tables stay as tables). `[origin]` records
the source, path, rev and tree, so `dots pull <item>` merges later upstream changes into it. The
`[[upstream]]` entry gets the item in `ejected = ["pkg:<name>"]` (the source stops supplying it;
the rest of the import is untouched, so a bundle's other members stay followed), its `[[content]]`
row leaves `dots.lock`, and the folded `overrides/.../override.toml` is deleted. Profile and
machine overrides and per-file layers (`overrides/packages/<pkg>/files/...`) keep applying to the
local item. When nothing was overridden the file is copied byte for byte; otherwise it is
rewritten from the merged definition (comments are not kept, `regenerated: true`). After writing,
dots checks the item resolves to exactly what it did and rolls everything back if not
(`eject-changed-effective`). An item that reaches you through the source's own upstream cannot be
ejected (`eject-through-chain`), and one that is not followed is `eject-not-followed`.

`dots uneject <address> [--dry-run] [--commit]` follows the source again. The copy is compared with
the source at its `[origin]` rev. Every file besides `package.toml` must be unchanged: a changed,
added or removed file (a linked config you edited, say) is a free-text edit and makes `uneject`
refuse with `uneject-not-expressible`, showing each edit with its diff. Edits of the definition
(changed values, added or removed `files`, settings, providers; a dropped plain key and a rename
cannot be expressed) become one repo override at `overrides/packages/<key>/override.toml` (or
`overrides/bundles/<key>.toml`), replacing an override that was there. The copy is deleted, the
item leaves `ejected` (or, for a plain `add --copy` copy, a new `[[upstream]]` entry imports it),
and the lock pins the entry's rev (a new entry: the copy's `[origin]` rev). Nothing is written when
the result would not load (a followed member colliding with another local copy is a
`name-collision`) or would resolve differently (`uneject-changed-effective`, rolled back).
Comment-only edits of `package.toml` are dropped. The code review is not repeated: the code was
accepted when the copy was made, and the first `dots pull` of a new entry lists it all.

`--dry-run` prints the plan and writes nothing. `--commit` commits the files written with
`Dots-Op: eject|uneject`, `Dots-Package` and `Dots-Origin: <source>@<rev>` trailers.

`dots eject --json` (`dots/eject@1`) and `dots uneject --json` (`dots/uneject@1`): `action`,
`dry_run`, `applied`, `item` (`kind`, `key`, `name`, `address`), `source` (`alias`, `url`, `rev`,
`path`, `tree`; `new_entry` for uneject), `files` (everything touched), `removed`, `commit`; eject
adds `written`, `regenerated`, `folded[]` and `kept[]`; uneject adds `override` (`file`, `keys`, or
null) and `unexpressible[]` (`file`, `kind` = `changed|added|removed|mode|setting`, `detail`,
`diff`; also present, with the error, on a refusal).

## Reviewing a source's code

`dots add` and `dots pull` (v1.1) list every piece of code a source will run or install before
anything is added, and `dots search`, `dots sources` and every preview run none of it. Scripts are
**not sandboxed**: they run as you, with your permissions. The review is how you decide to trust
them; `scripts = "deny"` is how you decline.

What is listed, with its file, kind, line count and content hash:

| kind | what |
|---|---|
| `script` | a `script` provider's `check`, `version`, `latest`, `install`, `upgrade`, `uninstall` (inline, or the file of the package it names), also in `[platform.*]` tables |
| `fetch` | a script package's `fetch` download (URL and pinned hash) |
| `hook` | `[hooks] pre_install`, `post_install`, `pre_files`, `post_files` |
| `check` | the `check` command of a manual action |
| `provider` | the commands of a declarative provider the source defines (`[providers.<id>]`) |
| `build` | commands a plugin's manifest lists (`review = { manifest, commands }`) |
| `env-source` | `[env] source`: scripts your shell will source |
| `render` | an executable layer or source of a `render` file (it runs when rendered) |
| `bin` | scripts the package deploys (`bin/`, `hooks/`, `scripts/`, shell files, executables) |
| `service` | a service unit file |
| `agent-config` | the content of a followed file whose destination, on any platform, is inside an agent's config directory (`~/.claude/CLAUDE.md`, `settings.json`, hooks, commands, agents; `~/.codex`, `~/.pi/agent`, agents `dots.toml` adds) |
| `plugin` | a `claude-plugin` package: the plugin, its marketplace and where that comes from (also in `[platform.*]` tables). A change to any of them changes the item. The plugin brings code of its own that dots does not see |
| `skill` | no longer listed here: agent skills are asked about on their own, see below. The word stays so an older review record still reads |

Characters a reader cannot see in an item's text, path or label (zero-width, tags, controls;
ordinary emoji are left out) are named in a `HIDDEN CHARACTERS` warning with file, line and
count, and in `hidden[]` of the item in `--json`. The table is cut to the terminal's width, so
the review also lists every row in full, one line each.

`agent-config` and `plugin` need the ordinary confirmation below, and `scripts = "deny"` does not
drop them (they are listed, never blocked). A followed file into an agent's skills directory is a
skill (below), not `agent-config`. The files of a `render` entry are shown as the source wrote them,
before directives run.

Rows are numbered; in the prompt `v` (or `v 2`) opens that script in the pager (`ui.toml`
`pager`; inline in the Plain tier) and the question comes back. New and changed code is listed
first. Under `trust = "review"` (the default) it needs a confirmation: `y` accepts, Enter or `n`
declines (`review-declined`), and without a terminal the command fails with `review-required`
unless `--yes` is passed (read it first with `--dry-run --json`).

### What a pull shows

This machine records what you reviewed per upstream (`<state>/reviews/<alias>.json`: the rev and
a `sha256` per item). A pull lists only what is `new`, `changed` (with a unified diff from the
version you reviewed) or `removed`; unchanged code is one line. The diff needs the old revision in
the local mirror; without it the whole new text is shown. The record is per machine on purpose:
another machine that pulls the same lock has not reviewed that code and reviews all of it.

### Per-source policies

Set on the `[[upstream]]` entry in `dots.toml`:

```toml
[[upstream]]
alias   = "friend"
url     = "github:friend/dotfiles"
trust   = "review"   # review (default) | trusted: list the code, ask nothing
scripts = "deny"     # allow (default) | deny
skills  = "deny"     # ask (default) | deny: see "Skills from a followed source"
```

`scripts = "deny"` keeps off the machine: packages that use a `script` provider, a `fetch`, a
declarative provider the source defines (unless it has `review`, below), or a plugin whose manifest
lists a command; and drops hooks, manual-action checks, env sources and render-time executables.
Those items show `blocked-by-policy` in `status`. Deployed scripts (`bin`) and service units are
still reviewed, never blocked. Skills have a policy of their own, `skills`, below. A plugin provider with `review = { manifest, commands }` is
refused only when its manifest lists a command (`scripts-denied`).

### JSON

`add` and `pull` carry one `review` object per source (`data.review`; the schema is
`dots_core::commands::review_schema`):

```json
{
  "source": "github:friend/dotfiles", "rev": "<40 hex>", "previous_rev": "<40 hex>|null",
  "policy": { "trust": "review", "scripts": "allow" },
  "packages": ["plugins"], "complete": true, "needs_confirmation": true,
  "summary": { "new": 0, "changed": 1, "unchanged": 4, "removed": 0, "blocked": 0, "lines": 4 },
  "items": [
    { "key": "pkg:plugins/providers.script.install", "kind": "script", "package": "plugins",
      "used_by": [], "path": "packages/plugins/install-plugins.sh",
      "label": "providers.script.install", "origin": "file", "lines": 4,
      "sha256": "sha256:…", "change": "changed", "blocked": false,
      "previous": { "lines": 3, "sha256": "sha256:…" },
      "diff": [ { "tag": "@", "text": "@@ -2,2 +2,3 @@" }, { "tag": "-", "text": "echo one" } ],
      "text": "#!/bin/sh\n…", "truncated": false }
  ],
  "removed": [], "blocked_packages": [], "unread_plugins": []
}
```

`items` are ordered changed, new, blocked, unchanged. `text` and `diff` are present for what must
be read (new or changed, not blocked), so an agent can review without a terminal; `truncated` is
true when `text` was cut at 256 KiB. `complete` is false when a plugin manifest could not be read
(`unread_plugins`, warning `review-plugin-unreadable`): the commands of that plugin are not in the
review.

## Skills from a followed source

A skill from somebody else's repo reaches your agents only after you accepted its exact content.
Until then it is **held**: not placed, while the rest of its package installs as usual. Skills in
your own repo, and skills of a `--copy` copy, are yours and need nothing.

What is held, one item each:

- every `[[skills]]` entry and `agent-skill` table of a followed package, also when it is declared
  only in a `[platform.*]` table, behind a `when` that is false here, or for an agent you do not
  have: `friend:app/fork-msg` (`<alias>:<package>/<skill>`);
- every followed `[[files]]` entry, of any mode, whose destination on any platform is inside,
  equal to or a parent of an agent's skills directory (`~/.claude/skills`, `~/.codex/skills`,
  `~/.pi/agent/skills`, the agents `dots.toml` adds, `$CLAUDE_CONFIG_DIR/skills`):
  `friend:app/files:~/.claude/skills/x/SKILL.md`. A destination dots cannot expand counts as
  reaching.

The acceptance is a `[[skill]]` row in `dots.lock` with the SHA-256 of the content: every file of
the skill (path, executable bit, bytes) and everything the source declares about it (frontmatter,
agents, `when` and every platform table, with the source's own committed overrides). Because it
sits in the lock, it serves every machine; nothing about your home, your overrides or your patches
is in it, so adding an override does not ask again, and a commit that does not touch the skill does
not either. An override that points a skill (`src`) or a file (`src`, `layers`) at other content of
the package is the exception: that content was not accepted, so it is held until it is.

Every command that places files obeys it (`plan`, `apply`, `status`, `verify`, previews, `dots use`,
`dots try`, the watcher), also `dots apply <pkg>`. A copy that dots placed earlier and that lost its
acceptance is removed by the next `apply`; the plan shows the removal first, and accepting it again
brings it back. A held skill claims nothing, so a stranger's unaccepted `commit` does not conflict
with your own `commit`.

| reason | meaning | in `status` |
|---|---|---|
| `not-accepted` | no row in `dots.lock`, or its content could not be read | needs attention |
| `changed` | there is a row, for other content | needs attention |
| `blocked-by-policy` | `skills = "deny"` on the `[[upstream]]` | listed, no attention |

`skills = "deny"` keeps every skill of that source off the machine, whatever was accepted, and
asks nothing. The default is `skills = "ask"`; another value is `upstream-policy-invalid`.

### The question

`dots add`, `dots pull` and `dots try` ask about the skills of a source after the question about
code, in a question of its own that defaults to no. For each skill it shows:

- the source, and the agents and directories it goes to on this machine;
- the frontmatter as it will be installed (the package's and platform tables' edits and your own
  overrides applied), with the keys that `SKILL.md` itself does not have marked;
- every file with its line count and executable mark (`v 2` opens file 2 in the pager);
- what the source declares for other platforms;
- whether it would replace something already in that directory that dots does not own (that is
  backed up first);
- for a skill that renders, that it depends on more of the package than its own files;
- on a pull, a skill you accepted that changed: the diff from the accepted text, read again from
  the source at the revision you accepted it at, and only used when it hashes to the recorded
  value (else the whole text).

Text from the source is shown with every character a reader cannot see written out: controls
(`\x1b`), zero-width and joiner characters, the byte order mark, bidirectional overrides,
variation selectors and the Unicode tag block (a model reads those, a person does not). A
skill that has any gets a prominent `HIDDEN CHARACTERS` warning naming the file, the line and
how many (also for a file name, the declaration and the frontmatter); an ordinary emoji, a
leading byte order mark and a variation selector or joiner inside an emoji are not a finding.
Nothing that is being accepted is shortened: frontmatter values, lists (one item per line),
declarations and file names are printed in full, never cut to the width of the terminal. A
value of several lines keeps every line under its key behind a `| ` gutter, and a newline or tab
in a name, path or item is written `\n`, `\t`, so a source cannot start a line that looks like
a row or the prompt. A file that is not text, or larger than 256 KiB, says so. A skill that cannot be read completely, or that `skills =
"deny"` keeps off, is listed and never asked; no answer and no flag accepts it.

| command | skill not accepted |
|---|---|
| `add`, `try`, `skill accept` | held, with warning `skill-held` naming `dots skill accept <item>` |
| `pull` | a new skill is held and the pull goes on; so does one that was held before the pull and still is. A skill you accepted that the pull would change stops the pull: `skill-not-accepted`, exit 1, `dots.lock` untouched |
| `add --copy`, `pull` of a copy | any new or changed skill stops it with `skill-not-accepted`, nothing written; no `[[skill]]` row is written, a copy is yours |
| `eject` | refused with `skill-not-accepted` while one of its skills is held (also `--dry-run`); a denied one is refused naming the policy |

A pull asks nothing about a skill it does not touch and does not rewrite its row. Rows of skills
that left the source (also ones that reach you through the source's own upstream, which have no
`[[content]]` row) are removed with the pull. `dots uneject` records an acceptance for each
skill of the copy that is exactly what the copy has, and for no other.

`--yes` and `trust = "trusted"` never accept a skill. `--accept-skills` accepts exactly the
skills that run shows; with `--json` the same run lists each skill first. Read, then accept:

```
dots add pkg friend/dots:app --dry-run --json     # data.skills[]: hash, frontmatter, files with text
dots add pkg friend/dots:app --yes --accept-skills
```

The flag answers nothing else: with code to review and no `--yes` or terminal the command still
fails with `review-required`.

### `dots skill accept`

```
dots skill accept [<item>...] [--accept-skills] [--dry-run]
```

Shows held skills and, when you accept, writes their `[[skill]]` rows to `dots.lock` (one row per
item, replacing an older one). It places nothing: run `dots apply` next. `<item>` is a package
(`app`), `<package>/<skill>`, either with `<alias>:` in front, or the exact item `status` and
`plan` print (it can hold `files:~/...`). With no item, every held skill is shown. Without a
terminal it fails with `skill-not-accepted` unless `--accept-skills` is given, with or without
`--yes` (which never accepts a skill). An item that is not held is `skill-unknown`, listing the
held ones; naming a skill of a `skills = "deny"` source fails naming the policy. `--dry-run`
shows what would be asked and writes nothing.

The commands dots prints are quoted for a shell (`'friend:app/files:~/.claude/skills/x/SKILL.md'`).

### JSON

`add`, `pull` and `try` carry `data.skills[]`, and `skill accept` carries `data.skills[]` next to
`accepted[]`, `held[]` and `files`. Each skill is `{ item, kind, source, package, name, rev,
sha256, detail, agents[], frontmatter, frontmatter_outside[], files[] (path, exec, sha256, bytes,
lines, text, truncated), platforms, renders, replaces[], hidden[] (place, line, count, chars),
change (new|changed|unchanged), accepted, reason, diff }`. `hidden` is empty for a skill with
nothing invisible in it; read a skill that has any before you accept it. `sha256` is the hash that accepting records. `reason` says why it is not accepted
(`dry-run`, `no-terminal`, `declined`, `not-accepted`, `blocked-by-policy`, `unreadable`). With
`--dry-run` nothing is written, so read the skills before passing `--accept-skills`.

### What this does not stop

A script or hook you accepted in the code review runs as you and can write a skill, or edit any
file, itself. Skills from a source are checked; the code you let run is not sandboxed. The same
goes for what a Claude plugin installs once you accept it.

`plan`, `apply`, `status` and `why` list each held skill with its source, the reason and
`dots skill accept <item>`. `apply` exits 0 for held skills alone and warns `skill-held`; `status`
exits 2, like for any other thing that needs attention. In `--json`:

- `plan` and `apply`: `data.held_skills[]`;
- `status`: a files-area item (`mode` `skill`) with a `held` object;
- `why <pkg>`: `data.skills_held[]`.

Each is `{ item, kind (skill|files), source, package, name, reason, detail, sha256,
accepted_sha256, accept }`. `sha256` is the hash that accepting records and `detail` says why a
skill could not be read; both are additive fields. The executable bit is the one of the
source's git tree, the same on every OS. A skill or file that renders (directives such as
`dots:include` or `@dots(setting.x)@`, a template, `[[files.set]]`) is also tied to the rest of its
package and to the source's settings: a change of an included file or of a setting's default asks
again. A plain skill is not asked again for those.

## Integrity of followed content and author pins

`dots verify` and `dots apply` check what a source brought in:

- **Upstream content hashes.** Each followed item has a `[[content]]` row in `dots.lock`
  (`<alias>:pkg:<name>` or `<alias>:bundle:<name>`) holding its git tree (package) or blob
  (bundle) id at the pinned rev. The unpacked checkout in `<data>/upstreams/<alias>/<rev>/` is
  hashed again; a difference (a changed checkout, or a lock that does not describe that rev) is
  `integrity-mismatch` naming the item and both ids. `apply` refuses before anything runs;
  `verify` lists it (`kind: "upstream"`) and exits 2. `verify <alias|name|item>` narrows it. A
  missing checkout is unpacked again from the mirror first.
- **Rewritten history.** A pull whose new head and pinned rev are not on one line of history
  (the upstream was force-pushed) warns `upstream-history-rewritten`. The pinned content stays
  as it was; review the pull before accepting it.
- **Author pins.** An `[integrity]` table in a `package.toml`, or in an override
  (`overrides/packages/<name>/override.toml`, which lets a follower pin an upstream's file),
  pins `"<path>" = "sha256:<hex>"` (relative to the package directory) and/or
  `tree = "sha256:<hex>"`. `tree` is the SHA-256 of the `sha256sum` listing of every file in
  the package (relative paths, sorted bytewise), **without** the top-level `package.toml`.
  A mismatch refuses `apply` for a package in the resolved set, stops a `pull` that would
  change the pinned content (the lock stays; update the pin to accept it), and is listed by
  `verify` (`kind: "pin"`). The error shows the actual hash, so an author can copy it.

## `dots try <pkg> --from <source>`

`dots try <name> --from <ref>` branches the trial from a git ref of your repo, as before.
When `--from` is not a ref of your repo but a source (an `[[upstream]]` alias, `owner/repo`,
`github:...`, `git+ssh://...`, a path), `<name>` is a package of that source: the trial worktree
(`try/<name>`) gets the `[[upstream]]` entry, `import = ["pkg:<name>"]` and the lock pin,
committed on its branch, and becomes the active root. Your main repo is untouched; `dots use
main` returns. The code review and confirmation are `dots add`'s (`--yes` accepts; with no
terminal and no `--yes` the trial is not created). So is the question about skills:
`--accept-skills` accepts them in the trial, and without it they are held there (`data.skills[]`). If `add` fails, the worktree and branch are
removed again. The switch places the package's files; `dots apply` installs it. `--json` has
`trial.source` (the `add` source object), `null` for a ref trial. A name that is also a ref wins.
