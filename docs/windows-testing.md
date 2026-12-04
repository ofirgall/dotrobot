# Testing on Windows

CI runs the whole workspace on `windows-latest`. That runner's account is elevated and has
Developer Mode on, so it can create symlinks and follow links made by any process. Tests about
the other configurations (a normal account, Developer Mode off) cannot run there. They are marked
`#[cfg_attr(windows, ignore = "needs a non-elevated account; run on the PC with --ignored")]`
(or a similar reason) and are run by hand on a real PC.

## Run the ignored tests

From a normal (non-elevated) PowerShell in the repo:

```powershell
cargo test --workspace -- --ignored
```

Some `#[ignore]`d tests are not Windows ones (the `real_*` apt tests run in Docker; a test for a
known engine gap). Run only the Windows ones with a filter, for example
`cargo test -p dots-files --test links_windows -- --ignored`, or read the ignore reasons.

## Developer Mode off, then on

Developer Mode decides whether a normal account can create symlinks.

1. Settings > System > For developers > Developer Mode: **Off**. Run the command above, then
   `cargo test --workspace` (the link tests must fall back to hardlinks and junctions).
2. Turn Developer Mode **On** (sign out and in if Windows asks). Run both commands again (links
   are real symlinks).

`dots doctor` reports the current Developer Mode state.

## Elevated and normal shells

- **Normal shell**: the default for the commands above and for `dots plan` / `dots apply`.
- **Elevated shell** (Run as administrator): an elevated process cannot follow symlinks a normal
  one created. `plan` and `apply` must refuse with `elevated-untrusted-links` and name the links;
  `DOTS_ALLOW_ELEVATED=1` overrides. To check: apply from a normal shell, then run `dots plan` from
  an elevated one.
- `--with-sudo` from a normal shell runs the admin steps.

## Line endings

`.gitattributes` forces LF so golden files compare byte for byte. If a golden test fails on a
checkout made before that file existed, run `git rm --cached -r . && git reset --hard` (this
rewrites the working tree).

## Tests gated on Windows (CI)

- `crates/dots-cli/tests/source_integrity.rs`: `verify_checks_the_unpacked_upstream_against_the_lock`,
  `a_changed_checkout_is_an_integrity_mismatch_naming_the_item_and_both_hashes`,
  `rewritten_history_in_the_lock_is_detected`, `a_missing_checkout_is_unpacked_again_and_still_verified`.
  Windows has no exec bit on disk, so an unpacked upstream tree cannot be hashed against the
  lock; `verify` reports such a row as `unverified` (add-sharing design, "Hashing a checkout").
  Run on unix.

## Windows conventions the tests rely on

- Paths shown to users or written to `dots.toml` / `dots.lock` use `/` (`dots_core::paths::slashed`),
  including a local source address; native paths are only used to touch the disk.
- Never hand git a `\\?\` verbatim path: `dots_core::paths::canonicalize` and the `dots-source`
  git wrapper strip it. Tests canonicalize with `dots_testkit::canonical`.
- Sandboxed processes get `dots_testkit::system_path()` / `system_env()`; shell fixtures use
  `bash_on_windows` or `shell = "bash"`.
