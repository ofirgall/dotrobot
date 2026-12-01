# Tasks

## 1. CI

- [ ] 1.1 Add a `windows-latest` job to `.github/workflows/ci.yml` (build, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`). Gate the tests that need a non-elevated account or Developer Mode off with an `#[ignore = "…"]` reason. Fix what fails. Verify with the windows-only-break scenario (a deliberate break fails the job).

## 2. On the PC

- [ ] 2.1 Run the provider conformance suite and the file-mode tests (`links_windows`, including the ignored ones) on the PC, with Developer Mode off and then on. Fix what fails. Verify with the developer-mode-off scenario.
- [ ] 2.2 Check elevated shells: `plan`/`apply` from an elevated PowerShell refuse with `elevated-untrusted-links` and name the links; `--with-sudo` from a normal shell runs the admin steps. Verify with the apply-from-an-admin-terminal scenario.
- [ ] 2.3 Check the providers and environment on the PC: `scoop` (buckets, versioned install, hold, export), `winget`, fonts (registry values), `env.ps1` and the PowerShell profile on a fresh profile, and `doctor`'s Developer Mode report.
- [ ] 2.4 Acceptance run (moved from `implement-dots-v1` 7.12): a clean `dots plan` and `dots apply` on the PC with the author's dotfiles, plus `cargo clippy` clean there (moved from 8.4).

## 3. Release

- [ ] 3.1 Drop "preview" from Windows in the README and the release notes, and cut a release.
