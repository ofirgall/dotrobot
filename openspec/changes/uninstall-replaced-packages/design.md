# Design

## Context

Resolution already records each dropped package (`Resolution::replaced`, with the replacing package). A provider switch already knows how to remove a copy dots installed (`plan_switch`, `apply_switch`): ownership from `state.json`, removal with the provider that installed it, a check that the removal takes nothing else along, a todo when it fails. See proposal.md for the motivation.

## Decisions

- **Plan-level list, not a field on the replacing package's step.** `Plan::replaced` holds one entry per dropped package that is on the machine. A step field would miss the common re-run where `neovim` is already installed and has no step. The entry reuses the switch's removal data.
- **Install first, then remove.** The removal runs after the replacement's step succeeded (or when it needs no step because it is already installed). If the install fails, is skipped (sudo) or never runs, the old copy stays: the user is never left without the tool. The cost is a window where both are installed, which `binary-collision` does not see because the dropped package is already out of the set.
- **Ownership is the ledger.** Only a copy `state.json` says dots installed is removed, with the provider and native name recorded there, even if the replaced package declares another provider now. A copy found under a declared provider with no record (or only a lock row) is kept and reported. Another active package that wants the same native package keeps it too.
- **Confirmation like other removals.** A plan with a removal needs confirmation (`--yes` accepts it); it is not an owned-file refresh. `--dry-run` lists it and changes nothing.
- **Bookkeeping.** On removal the package leaves `state.json`, its lock rows are dropped, the provider's installed cache is refreshed, and the journal gets `op: remove` with `reason: "replaced by <pkg>"`. A failed removal leaves the record and a todo, and the next run plans it again.
- **Scope.** Only when the replacing package is in the run's scope (`dots apply neovim` handles it, `dots apply fzf` does not) and is not unplanned.

## Risks / Trade-offs

- The removal can fail or be skipped (root needed without `--with-sudo`) → the old copy stays, a todo says so, and a re-run retries.
- The removal uses `uninstall` of the provider; a script provider without `uninstall` keeps the copy and says so.
