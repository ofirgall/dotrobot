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
