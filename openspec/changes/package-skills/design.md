# Design

## Context

See proposal.md for motivation and `specs/` for behaviour. What shapes the approach:

- `RepoFiles::skill_files` (`crates/dots-cli/src/agent_skill.rs`) already expands one `[providers.agent-skill]` table into file entries. Nothing in it is tied to being a provider.
- `dots-review` collects code from the source's **raw** tree; the files phase places from the **effective** package in the unpacked checkout. They are two readings of the same thing, and the gaps are where they differ: platform tables (`package_value` reads only `script` and `git`), frontmatter in `package.toml`, plain `[[files]]`.
- `ReviewRecord` is read only by `add` and `pull`. `apply` never consults it, so a lock synced to a second machine installs unreviewed content.
- Observed in a sandbox with the current release build: of four agent files from a hostile source, the review listed one, without its effective `allowed-tools`. `model = { remove = true }` and `allowed-tools = { remove = ["Bash"] }` on `Bash Read` changed nothing and reported nothing. `"__dots_delete__"` does delete a key.
- `..` in `src` is already refused (`path-escapes-package`). `name` is not checked in `agent_skill.rs`.
- `dots.lock` readers ignore unknown arrays and drop them on save.

## Goals / Non-Goals

**Goals:**
- One function decides what a skill is, what its hash is and whether it may be placed; review, apply, status and eject all call it.
- Fail closed: anything unreadable or unmatched is held.

**Non-Goals:**
- Changing the consent model of other code (`trust`, `scripts`, the per-machine record).
- Per-agent frontmatter, or adding files to a skill from an override.
- Containing code the user accepted: a script or hook can write anywhere.

## Decisions

### D1. `[[skills]]` is a keyed array, expanded by the existing code
- `Package.skills: Vec<SkillEntry>`, keyed by `name` in `merge.rs` (`keyed_array`, `entry_key`). `[skills.<name>]` in overrides and platform tables, `remove = true` and `stale-override` then come from the existing grammar.
- `skill_files` becomes a loop over skill declarations: the `[[skills]]` entries plus the `agent-skill` table, which is one entry whose name defaults to the package's and whose `src` defaults to `skill`.
- **Alternative:** letting a package choose several providers. Rejected: selection, locking and versions all assume one.
- **Alternative:** deprecating `agent-skill`. Rejected: it works for skill-only packages, and removing it buys nothing.

### D2. A skill unit, computed from the source's definition
- New module in `dots-cli` (`skill_units.rs`): `units(repo) -> Vec<SkillUnit { item, kind, files, declaration, sha256, followed }>`. A unit is a `[[skills]]` entry, an `agent-skill` table, or a followed `[[files]]` entry that reaches an agent's skills directory (item `<alias>:<pkg>/files:<dst as written>`).
- **Hash:** SHA-256 of a canonical JSON document: version tag, sorted files (`path`, `exec`, `sha256`), and the declaration (base table plus each platform table's part for this skill, keys sorted). Bytes are read by the same walker that places them, so symlinks resolve to what is installed.
- **Rendering inputs:** a unit that uses directives, templates, `[[files.set]]` or an executable layer can take text from outside its files. Its hash also covers the whole package directory and every `settings` table of the source. A plain skill is not affected. Found in review: an accepted skill changed through `dots:include` and through a setting's default.
- **Overlapping units:** an entry is placed only when every unit that shares one of its destinations may be placed.
- **Executable bit:** taken from the source's git tree, not the file system, so it is the same on Windows.
- **Declaration source:** the upstream's own file at the pin, through its committed overrides and `rewrite_followed`, which is the base `eject` builds (add-sharing D13). `Follows.defs` is not usable: this machine's platform tables are already merged into it.
- The user's overrides and patches are left out: they are the user's own decisions, applied after the gate.
- **Why not the package's tree hash:** every unrelated commit to the app would ask again, and people learn to say yes.

### D3. The gate sits where file entries are produced
- `RepoFiles::resolved_files` drops the entries of a unit that is not accepted and returns them as `held`. Every caller (plan, apply, status, verify, preview, use, try) goes through it.
- A dropped entry is no longer desired, so the existing removal path takes away an installed copy, with its restore history. No second removal mechanism.
- **Alternative:** checking in `add` and `pull` only, as today. Rejected: that is the hole.

### D4. Acceptance lives in `dots.lock`, unlike the code review record
- `[[skill]] item, sha256, rev`. add-sharing D9 keeps code reviews per machine so one machine's yes does not stand for all. Skills differ on purpose (decided with the user): an unattended machine would otherwise never get them, and whoever can write your lock can already add a skill to your repo.
- `rev` is informational: it lets a pull find the accepted text in the mirror for a diff. The diff is shown only when that text hashes to the recorded value.
- An older dots drops the rows on save, which means held, not placed. Sharing is unreleased, so no released dots follows sources.
- `lock --fix` keeps neither side of a conflicting hash. Picking the newest, as for packages, would be a guess about consent.

### D5. The question is asked on the candidate repo
- `add`, `pull` and `try` already load a `Candidate` (the repo after the operation). Units come from it, not from the raw tree, so the question shows what D3 would place, chained upstreams included.
- `dots-review` stops collecting `Skill` items from the raw tree; the units replace them. `review.to_json()` keeps its shape, and a sibling `skills[]` is added. Order: code question, then skills question.
- Results: accepted writes rows with the lock in the same save; declined or unanswered holds, except for a changed skill on `pull` and for `--copy`, which stop. A pull that went on would remove a skill the user relies on; a copy has no gate afterwards.
- `uneject` records acceptances for the skills of the copy it replaces: they were already the user's own.

### D6. Agent locations come from one table
- "Skills directory" is every value of `agent_targets` (built-in and `dots.toml`), plus the same under `$CLAUDE_CONFIG_DIR`. The "agent config directory" is its parent. A destination is compared after expansion and lexical normalisation, for every platform variant of `dst`.
- Review kinds `agent-config` (content of followed files under an agent config directory) and `plugin` (the `claude-plugin` table's plugin, marketplace and source) join `CodeKind`, with `deny_scope = None`.

### D7. Frontmatter edits keep their layers
- `merge.rs` treats frontmatter edits as raw values, so a higher scope's `remove = [..]` replaces a lower one's. Instead, raw-edit paths accumulate an ordered list of edits with their provenance, under both `providers.agent-skill.frontmatter` and `skills.<name>.frontmatter`.
- `frontmatter::apply` runs them in order and returns misses (key, item, layer), reported as `stale-override`.
- `{ remove = true }` (boolean) deletes; `{ remove = [..] }` edits. `"__dots_delete__"` keeps working.
- String lists: a comma outside parentheses means comma-separated; else whitespace outside parentheses means space-separated; a single item is written back with `, `, as today.
- A miss is an error, not a warning: removing `Bash` is usually a safety decision, and patches already behave this way.

## Risks / Trade-offs

- [An accepted script or hook writes a skill itself] → Not preventable without a sandbox. The script is reviewed, and the docs say so.
- [The user types `--accept-skills` without reading] → The output still lists each skill and its frontmatter. The flag's name says what it does, and it answers nothing else.
- [Reviewer and placer drift apart again] → D2 and D3 share one function, and a test asserts that every file placed from a followed source under an agent's directory belongs to an accepted unit or a reviewed item.
- [Hash format changes later would hold every skill] → The document carries a version tag; a reader can verify old versions.
- [Hashing on every `status`] → Only followed units are hashed, from a checkout that is immutable per rev.
- [Stale frontmatter errors appear for existing overrides that silently did nothing] → Intended; the message names the line. Noted in the changelog.

## Migration Plan

- Ships in v1.2.0 together with sharing; land it before that release. Repos that want `[[skills]]` set `requires_dots = ">=1.2"`.
- Anyone already following a source from a development build sees its skills held, and removed, on the next apply until `dots skill accept`.
- Rollback: revert the change. `[[skill]]` rows are ignored by earlier code.
