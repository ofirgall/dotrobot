# Proposal

## Why

v1 targets macOS, Ubuntu/Debian and Windows. Most of the Windows code is already on `main`:
- the `winget` and `scoop` providers
- the hardlink and junction fallbacks when symlinks are refused
- `env.ps1` and the PowerShell profile
- the Developer Mode report in `doctor`
- the `elevated-untrusted-links` refusal

None of it has been checked on a real Windows machine, and CI does not build on Windows. Waiting on the PC was holding back `v1.0.0`, which macOS and Linux users can already use. This change moves the Windows work out of `implement-dots-v1` so 1.0.0 can ship, and defines what "Windows is supported" means.

## What Changes

- **Windows CI**: build, tests and clippy on `windows-latest` for every push and pull request. Tests that need a privilege CI does not have are gated, and the reason is stated.
- **Real-machine acceptance**: the provider conformance suite and the file-mode tests pass on a Windows account, both with Developer Mode off and with it on. `dots plan` and `dots apply` run clean on the author's PC.
- **Elevated shells**: verify on the PC the refusal from an elevated shell, and that `--with-sudo` works from a normal shell. Fix what the PC run finds.
- **Providers on the PC**: `scoop` (buckets, versioned installs, hold, export), `winget`, fonts (registry values) and `env.ps1`.
- `implement-dots-v1` drops task 7.5 and the PC and Air runs from 7.12 and 8.4. `v1.0.0` ships on macOS and Linux, with Windows binaries published as a preview.

## Capabilities

### New Capabilities
- `windows-support`: what it takes to call a dots release supported on Windows: CI coverage, acceptance on a real machine, and behavior in elevated shells.

### Modified Capabilities
<!-- none: the Windows behavior of providers, files, env and doctor is already specified in the existing capabilities -->

## Impact

- **Sequencing**: independent of `add-tui`. It can start any time after `v1.0.0` ships.
- **Code**: `.github/workflows/ci.yml` gains a Windows job. Fixes from the PC run land in `dots-files`, `dots-providers`, `dots-env` and `dots-cli` (the `elevation` module).
- **Release**: the README and the release notes list Windows as a preview until this change is archived.
