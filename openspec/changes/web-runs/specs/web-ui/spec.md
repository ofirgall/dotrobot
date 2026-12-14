# Spec Delta

## ADDED Requirements

### Requirement: Plan before apply and upgrade
Apply and Upgrade, from the header or from a package or bundle, SHALL first show the plan from `dots plan --json` (apply) or `dots outdated --json` (upgrade, which has no preview of its own: the packages that would be upgraded), grouped by phase, with the steps that need sudo marked where the plan says so. Nothing SHALL run until the user confirms; cancelling SHALL run nothing.

#### Scenario: Cancel the plan
- **WHEN** the user clicks Apply, sees the plan and cancels
- **THEN** no command that changes anything runs

#### Scenario: Empty plan
- **WHEN** the plan has no steps
- **THEN** the page says everything is already applied and offers no confirm button

### Requirement: Plan changes while confirming
When the data is invalidated while a plan is shown, the page SHALL fetch the plan again, show the new one and say that it changed, before a confirmation can run it.

#### Scenario: Repo edited during confirmation
- **WHEN** a plan is shown and a `package.toml` is saved in an editor
- **THEN** the plan is refreshed and marked as changed before the user can confirm

### Requirement: Live run view
A confirmed apply, upgrade, restore or todo check SHALL open a view with its own address (`/runs/<id>`) that shows, as they happen: each provider batch and its packages, each file, setting, service and hook step with its state, the live output of the running step, and the elapsed time.

#### Scenario: Batch progress
- **WHEN** a brew batch of two packages starts and then finishes
- **THEN** the view shows the batch as running with its packages, then each package's result and duration

#### Scenario: Output follows the step
- **WHEN** the running step writes output lines
- **THEN** the view shows them under that step within a fraction of a second, and keeps them viewable after the step ends

### Requirement: Run summary
When a run ends, its view SHALL show the result's headline, counts of changed, failed and skipped steps, each failed step with its error sentence and code, and a link to the run in History when the run was journaled.

#### Scenario: Failed step
- **WHEN** one package fails to install
- **THEN** the summary lists it with the error sentence and code, and the headline says the run had failures

### Requirement: Stop a run
The run view SHALL offer Stop while a run is active. Stop SHALL interrupt the run as Ctrl-C would in a terminal, and the view SHALL show the run as interrupted (exit 130) with the steps that completed.

#### Scenario: Stop during a batch
- **WHEN** the user clicks Stop while a batch runs
- **THEN** the run ends as interrupted, and the steps that finished before are shown as done

### Requirement: Sudo steps in the web UI
The plan SHALL offer to include the steps that need sudo. When included, the run view SHALL show whether sudo was already authorized, whether the system password dialog is showing, or why it was not available. The page SHALL NOT ask for a password itself. Steps that need sudo and did not run SHALL be listed with a copyable `dots apply --sudo-only` command.

#### Scenario: Sudo not included
- **WHEN** the plan has sudo steps and the user confirms without including them
- **THEN** those steps are listed as skipped with the copyable terminal command

#### Scenario: No password field
- **WHEN** a run needs sudo
- **THEN** the page shows sudo's status and never shows a password input

### Requirement: Runs outlive the page
A run SHALL continue when its page is closed, reloaded or disconnected. Opening its address again, while it runs or after it ended during the same server session, SHALL show it from the start with everything that happened so far, then continue live.

#### Scenario: Reload during apply
- **WHEN** the page is reloaded while an apply runs
- **THEN** the run view shows all steps so far and continues to update

### Requirement: Active run indicator
While a run is active, every page SHALL show that a run is active, with its command and a link to its view, and the browser tab title SHALL show its progress. Starting another action SHALL say a run is active and link to it.

#### Scenario: Another tab
- **WHEN** an apply runs and the user opens Packages in a second tab
- **THEN** the header shows the active apply with a link to its view

### Requirement: Global apply and upgrade
The header SHALL offer Apply (the whole machine) and Upgrade (all packages with updates), each going through the plan first.

#### Scenario: Upgrade all
- **WHEN** the user clicks Upgrade in the header
- **THEN** the page lists the packages from `dots outdated --json` that the upgrade would change, and runs nothing until the user confirms `dots upgrade --all`
