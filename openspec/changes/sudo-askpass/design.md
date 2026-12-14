# Design

## Context

See proposal.md for motivation and `specs/reconcile-engine/spec.md` for the behavior. The current code:

- `SudoPolicy` (`apply.rs`): `Skip` (plain apply: sudo steps are `skipped-sudo`, never prompt), `With` (`--with-sudo`) and `Only` (`--sudo-only`). Only `With`/`Only` prime sudo.
- Priming: `Cmd::new("/usr/bin/sudo").arg("-v").stdin(Stdin::Inherit)`, wrapped in `obs.sudo_prompt(true/false)`. On failure `sudo_ok = false`, and every root action then fails with `sudo-failed` (`exec_action`). On success a keepalive thread runs `sudo -n -v` every 60 s, and root actions run as `sudo -n <argv>`.
- sudo reads the password from `/dev/tty` when there is a controlling terminal, even if stdin is a pipe. A `dots` child of a server started from a terminal therefore prompts in that terminal today.
- `reconcile.rs` already computes `interactive = !no_input && !json && stdin.is_tty && stderr.is_tty` for the `Prompter`. The engine does not see it for sudo.

## Goals / Non-Goals

**Goals:**
- Non-interactive runs get root through a native dialog when possible, and otherwise degrade to skip-and-hand-off.
- The password never enters dots' main process.

**Non-Goals:**
- A password field in the web page (rejected in exploration: XSS and extension exposure).
- polkit/pkexec integration, Windows elevation, changing `SudoPolicy` defaults.
- Changing the terminal flow, including what happens when the password is refused on a terminal (still `sudo-failed`).

## Decisions

### D1. Choosing the method

In `apply_observed`, when `needs_sudo`:

```
if run(sudo -n true) ok                   -> method cached,   authorized
else if cfg.sudo_interactive              -> method terminal  (today's sudo -v, unchanged)
else if askpass_available()               -> method askpass:  sudo -A -v  (stdin null)
else                                      -> no method:       skip, reason "no-prompt-available"
askpass exit non-zero                     -> skip, reason "declined"
```

- `ApplyConfig` gains `sudo_interactive: bool`, set by `reconcile.rs` from the same `interactive` value used for the `Prompter`. `--events` implies `--no-input` (cli-events), so it is covered without referencing that flag.
- `askpass_available()` is injected (a function in `Ctx` or `ApplyConfig`) so engine tests can control it. The CLI implementation:
  - `SUDO_ASKPASS` is set → available; use it.
  - macOS: the GUI session check is `launchctl managername` == `Aqua` → use dots' helper (osascript always exists).
  - Linux: `DISPLAY` or `WAYLAND_DISPLAY` set, and one of `zenity`, `kdialog`, `ssh-askpass` (also `/usr/lib/ssh/ssh-askpass`, `/usr/libexec/openssh/ssh-askpass`, `ksshaskpass`) on PATH → use dots' helper.
- Every sudo invocation in non-interactive mode uses `-n` or `-A`, never bare `-v`, so sudo never opens `/dev/tty` (the "never the controlling terminal" requirement). The askpass call runs with stdin null.

### D2. The helper mode

- `SUDO_ASKPASS` must be a path to a program with no arguments, which sudo runs with the prompt as `argv[1]`. dots sets `SUDO_ASKPASS=<current_exe>` and `DOTS_ASKPASS=1` in the environment of the `sudo -A -v` child only. sudo runs the askpass program as the invoking user with that environment, which also carries `DISPLAY`.
- `main.rs` checks `DOTS_ASKPASS=1` before any parsing, logging or config loading, and calls `askpass::run()`, which never returns to normal startup. The variable is removed from the environment of everything else dots runs.
- `askpass::run()`:
  - macOS: `osascript -e 'text returned of (display dialog "<msg>" default answer "" with hidden answer with title "dots" with icon caution)'`. Cancel makes osascript exit non-zero.
  - Linux: `zenity --password --title dots`, else `kdialog --password <msg>`, else `ssh-askpass <msg>`.
  - It pipes the dialog program's stdout straight to its own stdout (sudo's pipe), writes nothing else anywhere, and exits with the dialog's status (non-zero → sudo fails → `declined`).
- The message names what needs root ("dots needs your password to run 3 steps as root: apt install …"). It's passed in `DOTS_ASKPASS_MESSAGE`, built from `plan.sudo_items()`.
- Fallback, if testing shows some sudo build strips the environment before running askpass: a symlink `<state>/bin/dots-askpass` → `current_exe`, with the mode selected by the `argv[0]` file name. This is decided during task 2.3's verification.
- Alternative: write a shell wrapper script to the state dir. Rejected because it's an extra file that a same-user process could edit to capture the password. The env-var approach executes only the signed dots binary.

### D3. Skipping instead of failing

When non-interactive priming yields no credential, the engine treats the run as `SudoPolicy::Skip` for sudo batches: it marks them `StepStatus::SkippedSudo { reason }` with the same transitive handling already used for `Skip`. The existing end-of-run views then print the hand-off (`views.rs` already words `dots <cmd> --sudo-only`). New warnings, with fix hints:
- `sudo-unavailable` ("no way to ask for the sudo password without a terminal").
- `sudo-declined` ("the sudo password dialog was cancelled or the password was refused").

Exit status is unaffected by skipping, matching plain `apply`.

### D4. Reporting

- `pub enum SudoMethod { Cached, Terminal, Askpass }` and `pub struct SudoOutcome { method: Option<SudoMethod>, authorized: bool, reason: Option<&'static str> }`.
- `Observer::sudo_asking(&self, _m: SudoMethod) {}` is called before the terminal or askpass prompt. `Observer::sudo_resolved(&self, _o: &SudoOutcome) {}` is called once whenever the plan has sudo steps, including under `SudoPolicy::Skip` (reason `not-requested`, method `None`), right after the decision and before any step runs, so a refusal (`declined`) is known at once. `Observer::sudo_skipped(&self, _reason: &'static str, _steps: &[SudoItem]) {}` is called at the end of the run, once the list is complete, when steps were left alone; its reason is the outcome's, or `dependency-not-applied` when root was granted but a `--sudo-only` step's ordinary dependency is missing. (Implementation note: a single callback carrying the skipped list could only fire at the end, which would leave a UI showing "answer the dialog" after it was cancelled; hence the split.) `sudo_prompt(begin)` stays as it is for `LiveProgress`'s suspend/resume (terminal only).
- `ApplyReport` gains `sudo_auth: Option<SudoOutcome>`, serialized as `data.sudo_auth = {method, authorized}` (null when no root was needed). Its schema in `dots-core/src/commands.rs` is additive, and the compat baseline is updated.

### D5. Wiring into `--events` (after `cli-events` merges)

`EventStream` implements the three callbacks:
- `sudo_asking(m)` → `{"event":"sudo","state":"prompting","method":m}`. This replaces the terminal-only mapping of `sudo_prompt(true)`.
- `sudo_resolved(o)` → `authorized` (with method) or `denied` (method, plus `reason: "declined"` for askpass); nothing when nothing was tried (method null).
- `sudo_skipped(reason, steps)` → `skipped` (steps, reason, hint), just before `result`.

It also removes cli-events' report-derived `skipped` emission so there is exactly one `skipped` event. The event shape is defined by `cli-events` and is not changed here.

## Risks / Trade-offs

- [An askpass dialog pops up when the user is not at the desktop (web UI opened over an SSH tunnel to a Mac with someone else's session)] → The `sudo` `prompting` event with `method: askpass` lets the UI say "answer the dialog on <host>". sudo's own `passwd_timeout` ends the wait, which then gives `declined`, then skip.
- [Touch ID for sudo (`pam_tid`) without a TTY is untested] → Open question. If it works, the method is still `askpass` or `cached`; nothing in the specs depends on it.
- [Some distros' sudo is built without askpass support, or with `env_reset` affecting askpass] → Detected in task 2.3's verification; the symlink `argv[0]` fallback (D2) needs no environment.
- [`sudo -n true` succeeds only through `NOPASSWD` for `true`, not for the actual commands] → The actions run with `sudo -n` and fail as `sudo-failed` with the tool's message, the same as today when a credential lapses.
- [Behavior change: `--with-sudo --no-input` without a terminal used to fail the sudo steps (exit 1) and now skips them (exit 0 with a warning)] → This is the point of the change. It's documented in the changelog, and the warning code makes it detectable by scripts.

## Migration Plan

Behavior changes only for non-interactive runs that need root. Terminal runs are unchanged. There's no data migration.

## Open Questions

- Does `pam_tid` (Touch ID for sudo) offer a fingerprint when sudo is run with `-A` and no TTY? This is a verification task only, and the answer changes no spec.
- Task 3.5 (the Touch ID check) remains unverified: it needs real sudo with `pam_tid` on a Mac, which could not be run here.
