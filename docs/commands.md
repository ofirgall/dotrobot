# Commands

Short reference for the commands implemented so far. Every command accepts the global flags
(`--json`, `--color`, `--quiet`, `--home`, `--machine-config`, ...); with `--json` stdout holds
exactly one document, described by `schemas/dots-<command>.schema.json`. Error codes are in
[errors.md](errors.md).

The repo is found from `root` in `machine.toml` (default `~/dotfiles`).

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

### Cached data, `checked_at` and `--refresh`

`status` and `outdated` do not ask the providers every time:

| Data | Cache | Default TTL | `ui.toml` |
|---|---|---|---|
| Installed versions | `~/.cache/dots/installed/<provider>.json` | 15 minutes | `[cache] installed` |
| Latest versions | `~/.cache/dots/latest/<provider>.json` | 6 hours | `[cache] latest` |

- Durations are a number and a unit: `30s`, `15m`, `6h`, `1d`. An invalid value is reported with the file and line, and the defaults are used.
- `status` (summary, `--all`, `<pkg>`) and the bare `dots` screen use fresh installed answers and never fetch latest versions. `outdated` fetches the latest versions whose cache is older than the TTL.
- `plan` and `apply` always read the live state. `apply` and `upgrade` replace the installed cache of the providers they ran, so the next `status` shows the change even within the TTL.
- `--json` of both commands has `checked_at: { "installed": <RFC 3339 UTC or null>, "latest": <RFC 3339 UTC or null> }`: the oldest fetch time among the cached answers the report used.
- `dots status --refresh` and `dots outdated --refresh` ignore both TTLs, ask the providers again and rewrite the caches (`--offline` skips the latest-version fetch).

## `dots apply`, `dots upgrade` and sudo steps

`dots apply` has three modes for the steps that need root (see "Sudo steps" in `providers.md`):

| Command | Sudo steps | Password |
|---|---|---|
| `dots apply` | skipped, with everything that depends on them; listed in a warning at the end | never asked |
| `dots apply --with-sudo` | run, with everything else | asked once at the start (if it fails, root steps fail with `sudo-failed`) |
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

`--json` (`dots/apply@1`, and `dots/upgrade@1` for `dots upgrade`) carries `sudo: { mode: "skip"|"with"|"only", skipped: [{ name, kind, provider, reason }], not_applied_ordinary }`; skipped package steps appear in `results` with status `skipped-sudo` (or `skipped-due-to-dep`, `not-selected` for `--sudo-only`). `dots plan --json` marks each step with `sudo` (the reason, or null) and counts them in `summary.sudo_steps`; the plan's "Heads up" says that N steps need sudo and a plain apply skips them.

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

## `dots ui`

A full-screen view of everything `dots status`, `todo`, `log`, `facts` and friends report, with
the same actions one key away.

```
dots ui [--no-mouse]
```

The screen is a row of drill-down columns: the views (Home, Bundles, Packages, Files, Todo,
History, Sources, Machine, Overrides, each with a count of what needs attention), the list of
the focused view, the details of the highlighted item and a preview of what is under it. Wide
terminals show four columns, narrower ones three, two or one (with a breadcrumb).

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
