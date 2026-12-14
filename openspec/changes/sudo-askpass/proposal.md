# Proposal

## Why

`dots apply --with-sudo` and `--sudo-only` get root by running `sudo -v` on the terminal (`crates/dots-engine/src/apply.rs`). Without a terminal (the web UI, a script, an agent, `--no-input`), sudo either fails, so every sudo step fails with `sudo-failed`, or it prompts on whatever controlling terminal the parent process happens to have, where nobody is looking. The web UI must be able to run sudo steps without a password ever passing through a browser, a WebSocket or dots' own output.

## What Changes

- Before asking for anything, a run that needs root checks for a cached credential (`sudo -n true`). If there is one, nothing is asked.
- With a terminal (stdin and stderr are TTYs, and neither `--no-input` nor `--events` is given), the prompt is unchanged.
- Without a terminal, dots asks through sudo's askpass mechanism (`sudo -A`), using a hidden helper mode of the `dots` binary itself. The helper shows the platform's own password dialog: the macOS system dialog with a hidden answer, or zenity, kdialog or ssh-askpass on Linux. A user's own `SUDO_ASKPASS` is used when set. The password goes from the dialog straight to sudo. It never appears in the running command's stdin, stdout, stderr, run log, journal or events.
- When no prompt is possible (no graphical session, no dialog program) or the user cancels the dialog, the sudo steps and what depends on them are skipped, not failed. The run ends with a `sudo-unavailable` or `sudo-declined` warning, and a hint to run `dots <command> --sudo-only` in a terminal.
- In non-interactive mode, dots never lets sudo prompt on the controlling terminal.
- How sudo was obtained is reported: the `apply`/`upgrade` JSON report gains `data.sudo_auth` (`method`, `authorized`), and the engine's `Observer` gets three callbacks with no-op defaults: `sudo_asking(method)`, `sudo_resolved(outcome)` (as soon as the outcome is known) and `sudo_skipped(reason, steps)` (at the end, with the full list).
- After `cli-events` is merged, `--events` emits the live `sudo` states `prompting` (with `method: askpass`), `authorized` and `denied` from those callbacks, and `skipped` from the same callback instead of from the report.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `reconcile-engine`: how a run gets root when it can't prompt on a terminal. It adds the cached-credential check, askpass, skip-and-hand-off, the password-isolation guarantee and outcome reporting. The existing "One sudo prompt" requirement is unchanged.
- `cli-surface`: the `dots` binary has a hidden askpass helper mode that is not a command, and does not appear in help or completions.

## Impact

- `dots-engine/src/apply.rs`: the sudo priming block (choose method, `sudo -n true`, `sudo -A -v` with `SUDO_ASKPASS`, the skip path when priming is impossible or declined in non-interactive mode), the `SudoOutcome` type and the two new `Observer` callbacks, and `ApplyConfig` gaining whether a terminal prompt is allowed.
- `dots-cli`: new `askpass.rs` (the helper mode: dialog selection and invocation, output only to sudo), `main.rs` (enter the helper mode before argument parsing), `reconcile.rs` (pass the interactive flag, report `sudo_auth`), `views.rs` (wording for the new warnings), and the report schema in `dots-core/src/commands.rs` (additive `sudo_auth`).
- Error/warning codes: `sudo-unavailable`, `sudo-declined`.
- Platforms: macOS and Linux. Windows has no sudo steps and is unchanged.
- Coordination: `cli-events` defines the `sudo` event shape, and this change's last task group wires the callbacks into it once `cli-events` is merged. Both touch `reconcile.rs`, `cli.rs`-adjacent lists and the shared specs, so expect small merge conflicts.
