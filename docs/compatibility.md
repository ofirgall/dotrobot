# Compatibility policy

Three things are public contract from v1.0.0 on, and a test freezes each:

| Contract | Version carried by | Snapshot (`crates/dots-cli/tests/compat/`) |
|---|---|---|
| `--json` report shapes (`dots/<command>@<n>`) | `dots_core::report::SCHEMA_VERSION` | `json-output.json` (declared JSON Schemas), `json-output-actual.json` (real runs) |
| Exit codes (`dots_core::ExitCode`) | `dots_core::exit::EXIT_CODES_VERSION` | `exit-codes.json` |
| On-disk formats with `schema = 1` | the file's own `schema` number | `file-formats.json` (key tables and samples built from the real types), `file-formats-actual.json` (files a real `apply` wrote) |

The on-disk formats are: `dots.toml`, bundles, packages (with every provider table) and
`machine.toml` (all `dots_model::SUPPORTED_SCHEMA`); `dots.lock` (`dots_lock::SCHEMA`);
`<state>/state.json` (`STATE_SCHEMA`), `files.json` (`dots_files::LEDGER_SCHEMA`),
`settings.json` (`dots_settings::LEDGER_SCHEMA`), `journal.jsonl` (see below) and the
latest-version cache `<cache>/latest/<provider>.json`.

## What counts as breaking

Compared with the snapshot of the same version:

- breaking: a path removed, a type changed, a value removed from an enum, const or exit code
  (so renumbering a code is a removal plus an addition), a field that was always present now
  optional;
- additive: a new path, a new enum value, a new exit code, an optional field now always
  present.

Additive changes need **no version bump**. They still fail the test until the snapshot records
them, so the baseline never lags. Real-run shapes (`*-actual.json`) tolerate additions and
ignore `null` (an unset optional proves nothing about the type).

## When the test fails

- Breaking change: bump the version of what changed (the schema number, `SCHEMA_VERSION`, or
  `EXIT_CODES_VERSION`), keep a reader for the old format where one exists, and regenerate the
  snapshot. Otherwise make the change additive.
- Additive change: regenerate the snapshot.

Regenerate with:

```
DOTS_UPDATE_COMPAT=1 cargo test -p dots-cli --test compat
```

The update refuses to record a breaking change under an unchanged version, so the escape hatch
cannot be used to skip the bump. A snapshot recorded at a different version than the code is
replaced on update; review that diff, it is the record of the break.

## Notes on specific formats

- JSON output: `schema` is `dots/<command>@<n>`; consumers should ignore unknown keys.
  Today every command shares one `SCHEMA_VERSION`. Commands whose `data` is still an open
  object in the declared schema (stubs for v1.1 features) are frozen only at the envelope
  level (`schema`, `ok`, `data`, `warnings`, `errors`).
- `dots.lock` holds `[[pkg]]`, `[[upstream]]`, `[[content]]` and `[[skill]]` rows. A `[[skill]]`
  row (`item`, `sha256`, `rev`) is an acceptance of a followed skill; the hash is the SHA-256 of a
  canonical JSON document that starts with a version tag (`dots-skill-v1`). A change of that
  document bumps the tag, and a reader keeps verifying the old one. An older dots drops the rows
  when it saves, which holds the skills (nothing is placed). New `--json` fields, all additive:
  `held_skills` (`plan`, `apply`), `held` on `status` items, `skills_held` (`why`).
- TOML files: the loader rejects unknown keys, so a new key is additive for the schema but old
  dots refuses a repo that uses it. Use `requires_dots` in `dots.toml` when a repo starts
  using a new key.
- Bump the minor version on main when a change adds a repo-visible key or provider, so
  `requires_dots` can gate it. An unreleased feature never shares a version with builds that
  lack it: a build from before the feature would pass `requires_dots = ">=<version>"` and then
  fail on the new key, or skip the new provider. (A provider id this build does not know is
  the `provider-unknown` error, and an unknown key under a provider table hints at upgrading,
  but only the version bump makes the failure say "upgrade dots" up front.)
- State files are JSON read with serde and ignore unknown fields. New fields must have a
  `serde(default)` so older files load.
- `journal.jsonl` lines carry no `schema` field. Their version is the constant
  `JOURNAL_FORMAT_VERSION` in `tests/compat.rs`.
- The shapes of maps with arbitrary keys (owned files, package names) are recorded under `*`.
