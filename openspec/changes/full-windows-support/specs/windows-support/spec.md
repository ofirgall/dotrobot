# Spec Delta

## Purpose

Defines when a dots release counts as supported on Windows: the CI coverage it needs, the checks on a real Windows machine, and how dots behaves in an elevated shell.

## ADDED Requirements

### Requirement: Windows in CI
CI SHALL build dots, run the workspace tests and run clippy with warnings denied on `windows-latest`, for every push and pull request, alongside macOS and Linux. A test that cannot run on a CI runner (for example, one needing an account without the symlink privilege) SHALL be gated with a stated reason, not deleted.

#### Scenario: Windows-only break
- **WHEN** a change breaks the Windows build or a Windows test
- **THEN** the pull request's CI fails on the Windows job

### Requirement: Real-machine acceptance
Before Windows is listed as supported, the provider conformance suite and the file-mode tests SHALL pass on a real Windows account, once with Developer Mode off and once with it on. `dots plan` and `dots apply` SHALL run clean on that machine with a real repo.

#### Scenario: Developer Mode off
- **WHEN** the file-mode tests run on an account without Developer Mode
- **THEN** files are linked as hardlinks and directories as junctions, the ledger records each mode, and `dots status` reports them `ok`

### Requirement: Elevated shells
`dots plan` and `dots apply` run from an elevated shell SHALL refuse with `elevated-untrusted-links` when the machine has symlinks made by a normal shell that the elevated process cannot follow. The refusal SHALL name the links and say to run from a normal shell with `--with-sudo` for the admin steps. From a normal shell, `--with-sudo` SHALL run the admin steps.

#### Scenario: Apply from an admin terminal
- **WHEN** `dots apply` runs from an elevated PowerShell on a machine where dots made symlinks from a normal shell
- **THEN** it exits with `elevated-untrusted-links`, names the links, and changes nothing
