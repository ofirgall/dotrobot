## MODIFIED Requirements

### Requirement: Command signatures
Each command SHALL accept exactly the positional arguments and flags in the signature table below, and nothing else. An unknown flag is a usage error (exit 64).

#### Scenario: Signature table conformance
- **WHEN** `dots <command> --help` runs for any command
- **THEN** its usage matches this table exactly

| Command | Signature |
|---|---|
| `init` | `[--from <source>] [--root <path>] [--defaults]` |
| `apply` | `[<pkg\|bundle>...] [--files-only\|--packages-only] [--yes] [--dry-run] [--allow-downgrade] [--root <path>] [--home <dir>]` |
| `plan` | `[<pkg\|bundle>...] [--files-only\|--packages-only] [--check]` |
| `status` | `[<pkg>] [--all] [--strict]` |
| `outdated` | `[<pkg>...] [--refresh]` |
| `why` | `<pkg>` |
| `which` | `<bin>` |
| `bins` | `[<pkg\|provider>] [--managed\|--unmanaged\|--unknown\|--shadowed]` |
| `doctor`, `facts` | (none) |
| `upgrade` | `[<pkg>...\|--all] [--provider <id>] [--commit]` |
| `pin` | `<pkg> [<version>\|<commit>] [--allow-downgrade] [--commit]` or `--from-build [<pkg>...] [--staged]` |
| `unpin` | `<pkg> [--commit]` |
| `remove` | `<pkg>` or `bundle\|pkg <item>`, with `[--commit]` |
| `migrate` | `<pkg> --to <provider>` |
| `add` | `bundle\|pkg <source>:<name>` or `bundle\|pkg <name>`, with `[--copy] [--as <name>] [--no-deps] [--dry-run] [--yes] [--exclude <pkg>...] [--commit]` |
| `search` | `<source> [<query>]` |
| `sources` | (none) |
| `pull` | `[<source\|item>] [--dry-run] [--to <rev>] [--commit]` |
| `eject`, `uneject` | `<address> [--commit]` |
| `todo` | `[show <id>\|done <id> [--note <text>]\|skip <id>\|check]` |
| `adopt` | `<dst> [--layer <layer>] [--as-patch] [--machine]` |
| `try` | `<name> [--from <ref>]` |
| `use` | `<name\|path\|->` |
| `roots` | (none) |
| `diff` | `<a>..<b>` |
| `log` | `[<pkg>] [--since <duration>] [--host <name>]` |
| `verify` | `[<item>]` |
| `restore` | `<run-id>` |
| `config` | `list \| get <pkg>.<key> \| set <pkg>.<key> <value> [--repo [--commit]\|--machine] \| unset <pkg>.<key> \| explain <pkg>.<key>` |
| `questions` | (none) |
| `show` | `<address> [--effective]` |
| `override` | `list \| edit <address> [--machine] \| diff <address>` |
| `skill` | `install [<name>...] [--agent <id>...] \| list` |
| `lint` | (none) |
| `lock` | `--fix` |
| `completions` | `<bash\|zsh\|fish\|pwsh>` |

#### Scenario: Mutually exclusive flags
- **WHEN** the user runs `dots apply --files-only --packages-only`
- **THEN** the exit code is 64 and the error names both flags

#### Scenario: Missing required argument
- **WHEN** the user runs `dots migrate fd` without `--to`
- **THEN** the exit code is 64 and the error shows the full signature

#### Scenario: Pin from the build
- **WHEN** the user runs `dots pin --from-build --staged`
- **THEN** the command is accepted, and `dots pin herdr-app --staged` is a usage error (exit 64) because `--staged` needs `--from-build`
