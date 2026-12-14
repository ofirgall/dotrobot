# Tasks

## 1. Engine: method choice and skip path

- [x] 1.1 Add `SudoMethod`, `SudoOutcome`, and `Observer::sudo_asking`/`sudo_resolved` with no-op defaults in `dots-engine/src/apply.rs`. Verify that the workspace builds and that existing `Observer` impls compile unchanged
- [x] 1.2 Add `sudo_interactive` and an injected `askpass_available` to `ApplyConfig`/`Ctx`, and set them from `reconcile.rs`'s `interactive` value. Verify with `cargo test -p dots-engine`
- [x] 1.3 Implement the method choice (cached via `sudo -n true`, terminal unchanged, askpass via `sudo -A -v` with stdin null, none), never using bare `-v` in non-interactive mode. Verify with engine tests using the fake runner that assert the exact sudo argv for each branch
- [x] 1.4 Skip path: with no credential in non-interactive mode, mark sudo batches and their dependents `skipped-sudo` (each step's reason keeps saying why it needs sudo), carry the run-level reason `no-prompt-available` or `declined` in `SudoOutcome.reason` (and later the warning), and leave the exit code alone. Verify with engine tests: a headless run completes ordinary steps and exits 0, and a declined run reports `declined`
- [x] 1.5 Call `sudo_asking` before prompting and `sudo_resolved` once per run that has sudo steps (including `not-requested` under `SudoPolicy::Skip`). Verify with an engine test whose observer records the calls

## 2. Askpass helper

- [x] 2.1 `dots-cli/src/askpass.rs`: the dialog selection (macOS osascript hidden answer; Linux zenity, kdialog, ssh-askpass and their known paths), piping only the dialog's stdout to stdout and propagating its exit status. Verify with unit tests that run fake dialog programs on PATH (an answer is passed through; cancel exits non-zero with empty stdout)
- [x] 2.2 Enter helper mode in `main.rs` on `DOTS_ASKPASS=1` before parsing, logging or config loading, and remove `DOTS_ASKPASS`/`DOTS_ASKPASS_MESSAGE` from the environment of every other child. Verify with a process test (fake `osascript`/`zenity`) that the helper prints only the answer, and that `dots --help` and the completions don't mention it
- [ ] 2.3 CLI `askpass_available()` (user `SUDO_ASKPASS`; macOS Aqua session; Linux display plus a dialog program) and the `sudo -A -v` env (`SUDO_ASKPASS=<current_exe>`, `DOTS_ASKPASS=1`, `DOTS_ASKPASS_MESSAGE`). Verify manually on macOS and on a Linux desktop that sudo passes the environment to the helper; if it doesn't, implement the `argv[0]` symlink fallback from design D2 and verify that instead — implemented; manual check that real sudo passes DOTS_ASKPASS to the helper is pending (needs real sudo and a desktop)
- [ ] 2.4 Password isolation check: after a manual askpass-authenticated `dots apply --with-sudo --no-input --yes --json`, grep the run log, the journal, the JSON output and stderr for the test password, and verify it's absent. Record the result in the PR — automated equivalent: askpass_password_never_reaches_dots_output_logs_or_state (crates/dots-cli/tests/lockfile.rs); manual run with real sudo pending

## 3. Reporting and wording

- [x] 3.1 Add `data.sudo_auth` (`method`, `authorized`, or null) to the `apply`/`upgrade` reports and to the schema in `dots-core/src/commands.rs`, and update the compat baseline. Verify that the schema-sync and `json_contract` tests pass
- [x] 3.2 `sudo-unavailable` and `sudo-declined` warnings with fix hints (`dots <command> --sudo-only` in a terminal) in the diagnostics catalog and `views.rs`. Verify with a CLI test on a fixture plan with apt steps, run with `--with-sudo --no-input` and no display (fake `sudo` that fails `-n`)
- [x] 3.3 Check that terminal runs are unchanged (`sudo -v` on a TTY, refusal still `sudo-failed`), and verify with the existing apply sudo tests passing unmodified — passing, but not literally unmodified: ca0d3cd had to script `sudo -n true` to fail and set `sudo_interactive: true` in those engine tests
- [x] 3.4 Document the non-interactive sudo behavior (cached, then askpass, then hand-off; `SUDO_ASKPASS` respected) in the README, and add a changelog entry for the `--with-sudo --no-input` exit-code change. Verify the documented hand-off command matches the warning text
- [ ] 3.5 Manually try Touch ID (`pam_tid` enabled) with `sudo -A` and no TTY on macOS, and note the result in design.md's Open Questions — not verified: requires real sudo with pam_tid on a Mac

## 4. After cli-events is merged: sudo states in the event stream

- [x] 4.1 Rebase on `cli-events` (done as a merge of `feat/web-ui`, which contains the merged cli-events), then implement `sudo_asking` → `sudo` `prompting` with `method`, `sudo_resolved` → `authorized`/`denied` (at prime time) and the added `sudo_skipped` → `skipped` (end of run) in `EventStream`. Verify with an events test that `--with-sudo --events --yes` with a cached fake sudo emits no `prompting` and one `authorized` with `method: cached`, and that the stream validates against `schemas/dots-events.schema.json`
- [x] 4.2 Remove cli-events' report-derived `skipped` emission so exactly one `skipped` event is emitted. Verify with the existing cli-events skipped-sudo test, which must still pass with exactly one `sudo` `skipped` line
- [x] 4.3 Verify that the askpass flow emits `prompting` with `method: askpass` before the dialog and `authorized` after, using a fake helper in an events process test
