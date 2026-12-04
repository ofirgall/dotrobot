# Design

## Context

- The Windows code paths are already merged. They are covered by unit and integration tests gated with `cfg(windows)`, which have never run, because CI only runs `ubuntu-latest` and `macos-latest`.
- `release.yml` already builds a Windows MSVC binary, and the PowerShell installer (`irm | iex`) exists.
- The author's PC is the only real Windows machine available.

## Goals / Non-Goals

**Goals:**
- Windows breakage shows up in CI, not on the PC.
- One documented acceptance run on a real machine, with Developer Mode both off and on.

**Non-Goals:**
- WSL. It is Linux, and already supported as such.
- Machine-wide (HKLM) policy beyond what the existing providers do.
- Windows on ARM.

## Decisions

### D1. A CI job first, the PC second
- The Windows job is added before the PC run, so fixes made on the PC are protected from regressions.
- GitHub's `windows-latest` runner is elevated, with Developer Mode on. Tests about a normal account or the elevated-session refusal are therefore gated in CI (`#[ignore = "needs a non-elevated account"]`) and run by hand on the PC (`cargo test -- --ignored`; see `docs/windows-testing.md`).

### D2. Release wording
- `v1.0.0` publishes the Windows binary and installer, and the README calls Windows a preview. Archiving this change removes "preview".

### D3. Windows CI findings (task 1.1)
- **No verbatim paths.** `\\?\C:\...` is never given to git or shown to users: `dots_core::paths::{canonicalize, simplify, simplify_str}` strip it, the `dots-source` git wrapper simplifies every argument and `--git-dir`, and tests canonicalize with `dots_testkit::canonical`.
- **Text for users and files is `/`-separated.** A local source address is stored as `slashed(path)` (it travels between machines); plan lines, layer labels and `--json` paths use `/`. Native separators are used only for disk access. Default dirs are joined component by component, so no `C:\x/.config`.
- **`dots-source` cannot hash an unpacked tree on Windows** (no exec bit on disk), so `verify` says `unverified`. Four tests of that are `#[ignore]`d on Windows; a fix would need the exec bits recorded at unpack time (left for later).
- Product fixes found: the TUI editor argv rejected drive-letter repo roots; brew cask `.app` paths were only accepted when they began with `/`.

## Risks / Trade-offs

- [CI runner differs from a home machine (elevated, Developer Mode on)] → The real-machine acceptance requirement covers the other configuration.
- [The PC run finds problems in code merged long ago] → Fixes are scoped to this change. Nothing is backported to 1.0.x unless it's a crash.
