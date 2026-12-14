# Spec Delta

## ADDED Requirements

### Requirement: Cached sudo credential first
When a run needs root, dots SHALL first check non-interactively whether sudo is already authorized for this user (`sudo -n true`). If it is, dots SHALL ask for nothing and report the method `cached`.

#### Scenario: Recently authenticated
- **WHEN** the user ran `sudo true` a minute ago and `dots apply --with-sudo --no-input --yes` runs
- **THEN** no prompt or dialog appears, the sudo steps run, and the report's `sudo_auth.method` is `cached`

### Requirement: Terminal prompt when interactive
When stdin and stderr are terminals and `--no-input` is not given (`--events` implies `--no-input`), dots SHALL ask for the sudo password on the terminal as before, and report the method `terminal`.

#### Scenario: Terminal run unchanged
- **WHEN** `dots apply --with-sudo` runs in a terminal without a cached credential
- **THEN** sudo asks for the password on the terminal once

### Requirement: Askpass when not interactive
When a run that needs root cannot prompt on a terminal, dots SHALL ask through sudo's askpass mechanism if a graphical session and a password dialog are available. It SHALL use the user's own `SUDO_ASKPASS` when set, otherwise dots' own helper, which shows the platform's password dialog (macOS system dialog; zenity, kdialog or ssh-askpass on Linux). It SHALL report the method `askpass`.

#### Scenario: Web-started apply on a Mac
- **WHEN** `dots apply --with-sudo --no-input --yes` runs without a terminal on a Mac with a logged-in desktop and no cached credential
- **THEN** a system password dialog appears once, and after it is answered the sudo steps run

#### Scenario: User's askpass program
- **WHEN** `SUDO_ASKPASS` is set to the user's own program and the run cannot prompt on a terminal
- **THEN** sudo is run with that program, not dots' helper

### Requirement: Never the controlling terminal when not interactive
When the run is not interactive, dots SHALL NOT let sudo prompt on a controlling terminal, even if the process has one.

#### Scenario: Started from a background server
- **WHEN** a server started from a terminal runs `dots apply --with-sudo --no-input --yes`
- **THEN** no password prompt appears in that terminal

### Requirement: Skip and hand off when sudo is not possible
When a non-interactive run cannot get root (no graphical session or dialog program, or the dialog is cancelled or the password is refused), its sudo steps and their dependents SHALL be reported as `skipped-sudo`, not as failures. The run SHALL warn with `sudo-unavailable` or `sudo-declined`, with the hint to run `dots <command> --sudo-only` in a terminal. Skipping SHALL NOT by itself make the exit code non-zero.

#### Scenario: Headless box
- **WHEN** `dots apply --with-sudo --no-input --yes` runs over SSH without a display and without a cached credential
- **THEN** ordinary steps run, the sudo steps are `skipped-sudo`, the warning is `sudo-unavailable` with hint `dots apply --sudo-only`, and the exit code is 0 when nothing else failed

#### Scenario: Dialog cancelled
- **WHEN** the user cancels the password dialog
- **THEN** the sudo steps are `skipped-sudo` and the warning is `sudo-declined`

### Requirement: The password stays out of dots
A password given to the askpass dialog SHALL go only to sudo. It SHALL NOT appear in the running command's stdin, stdout, stderr, environment, run log, journal, events or reports.

#### Scenario: Logs after an askpass run
- **WHEN** an apply authenticated through the dialog has finished
- **THEN** the password appears in none of the run log, the journal, the events or the report

### Requirement: Sudo outcome is reported
The `apply` and `upgrade` reports SHALL carry `data.sudo_auth` with `method` (`cached`, `terminal`, `askpass` or null) and `authorized`, or null when the run did not need root. The run SHALL report the method before asking, and the outcome, including the skipped sudo steps and the reason, to its progress observers.

#### Scenario: JSON after an askpass run
- **WHEN** `dots apply --with-sudo --json --yes --no-input` authenticated through the dialog
- **THEN** `data.sudo_auth` is `{"method": "askpass", "authorized": true}`
