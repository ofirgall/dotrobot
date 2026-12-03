# Design

## Context

- The design of sharing was settled in `implement-dots-v1` (archived): decision D10 "Order of trust", and the v1.1 row of D11 (milestones). The command signatures already exist in `cli-surface` and `--help`; the handlers report `not-implemented`.
- v1.0.0 ships patch layers, structured patches, overrides, `adopt`, the lock, integrity for local content and worktrees. Sharing builds on these and does not replace them.
- The TUI already reads `sources --json` and shows a placeholder while it reports `not-implemented` (`add-tui` D9).

## Goals / Non-Goals

**Goals:**
- Follow or copy someone else's bundles and packages without giving up local control: overrides, pins, review before code runs.
- Pulls never silently change what runs: changed scripts are shown first, and stale overrides stop the pull.

**Non-Goals:**
- A central registry or index. Sources are git repos and paths.
- Sandboxing scripts (rejected in v1 D10: not portable, and it gives a false sense of safety).
- Publishing or pushing to a source from dots.

## Decisions

### D1. Carry v1's design unchanged
- D10 (order of trust) applies as written: no code from a source runs during a preview, `search` or `sources`; scripts, hooks, checks and skills are shown before they first run and on every pull that changes them; `scripts = "deny"` and `integrity = "enforce"` are per-source policies.
- **Why:** it was reviewed when the specs were written. Changes found during implementation update this design, not the archived one.

### D2. Requirements that live in other capabilities stay there
- The sharing halves of integrity, file-management, overrides, worktrees, agent-skill-packages, terminal-ui and provider-contract are already in those main specs. This change implements them and verifies their v1.1 scenarios (listed in the v1 scenario audit), rather than moving them.

### D3. Sources live in their own crate, `dots-source` (task 1.1)
- `dots-source` depends only on `dots-core` and `dots-model`: it parses addresses (`Source`), keeps the mirror cache (`Store`), resolves a ref to a commit (`Resolved`) and reads the repo model at that commit (`Store::read_repo`, `Store::materialize`). `dots-cli` adds only handlers (`share.rs` opens the store and parses arguments; `search.rs`).
- **Why a crate:** `add`, `pull`, `sources`, the TUI's Sources panel and the engine (an `upstreams/<alias>/<rev>/` checkout) all need it, and none of them should pull in the others. It stays free of rendering.

### D4. Source grammar decisions
- `owner/repo` is GitHub (https). A string is a local path only when it starts with `/`, `./`, `../`, `~` or a drive letter, so `foo/bar` is never a path. A local path must be a git repository: it is mirrored like a remote and resolves to a commit, so a local source pins and pulls like any other. Uncommitted edits are not seen.
- `git+ssh://` and `git+https://` accept a trailing `#ref` (the spec grammar had no way to name a ref for them). The `follow` key of `[[upstream]]` is the stored form of a ref. `Source::canonical()` is what `[[upstream]] url` stores (`github:owner/repo`, `git+ssh://…`, an absolute path); the ref is never part of it.
- `<source>:<name>` splits at the last `:` whose right side is a valid item name, so `git+ssh://host:22/x.git` and `github:o/r` parse as sources with no name.
- `dots search` also accepts the alias of an `[[upstream]]` in the main repo's `dots.toml`.

### D5. Mirror cache rules
- One bare mirror per clone URL at `<cache>/remotes/<host>-<owner>-<repo>-<hash>.git`, shared by every ref. It is cloned into a temporary directory and renamed, and every clone and fetch holds `<key>.lock` (waits up to 2 minutes, then `source-busy`). Reads take no lock.
- The remote's default branch is followed through `refs/dots/remote-head` (fetched with `+HEAD:`), because a bare mirror's own `HEAD` does not move.
- `--offline` forbids every clone and fetch, local paths included (one rule, easy to test); no mirror means `source-not-cached`. A failed fetch with a mirror present is the warning `source-cache-stale`, not an error. A full commit id that the mirror already has is read with no fetch at all.
- Every git call runs with hooks disabled, `ext::` transports off, no prompts, and `--end-of-options` or `--` before user text.

### D6. Reading a source without running anything
- Files are unpacked from the object database (`ls-tree` plus `cat-file --batch`), never checked out, so `.gitattributes` filters, `export-subst`, hooks and submodules cannot run, and the bytes equal the blobs the tree hash covers. Paths with `..`, an absolute path or a `.git` component are skipped, and so are symlinks that point outside the target (`source-entry-skipped`, a warning).
- `search` unpacks only what loading the model reads (`Filter::Model`: `dots.toml`, `bundles/*.toml`, `packages/*/package.toml`, `packages/*/manual/*.md`) into a temporary directory. A followed upstream's checkout uses `Filter::All`.

## Risks / Trade-offs

- [Upstream repos change shape under a follower] → Pin to a commit in the lock; stale overrides stop `pull`; `eject` gives the follower a local copy.
- [Running someone else's scripts] → Review before the first run and on every change; `scripts = "deny"`; the docs state that scripts are not sandboxed.

## Code review (task 1.5)

### D7. The review is its own crate, `dots-review`
- `dots-review` depends on `dots-core`, `dots-model`, `dots-source` and `dots-ui` (for the `v` pager and block rendering). `add` and `pull` call `review(&Input, Option<&ReviewRecord>)` then `confirm(&Review, &mut dyn ReviewIo, yes)`; `Review::blocks()` gives the report blocks and `Review::to_json()` the `review` object (`dots_core::commands::review_schema`). Nothing from the source runs: the model comes from `Store::read_repo`, every file from `Store::list_tree` and `read_file` (object database).
- **What counts as code:** `script` provider fields (inline or the package file they name, including `[platform.*]` tables), `fetch`, hooks, manual-action `check`, commands of a declarative provider the source defines, commands a plugin manifest lists (through a `PluginManifests` callback the CLI implements with the providers; without it the review is `complete = false`), `[env] source`, executable layers/sources of `render` files, deployed scripts (`bin/`, `hooks/`, `scripts/`, shell extension or executable), skill files and service unit files. Reviewing is by the selection (bundles and packages, plus `requires` inside the source), never the whole repo.
- **Why a callback for plugin manifests:** the manifest is another repo on the network; dots-providers already reads it (`CustomDef::review`), and the review crate stays free of providers and network.

### D8. Policies on `[[upstream]]`
- Fields already existed in the model (`Upstream.trust`, `Upstream.scripts`). Values: `trust = "review" | "trusted"` (default `review`), `scripts = "allow" | "deny"` (default `allow`); anything else is `upstream-policy-invalid` (`Policy::from_upstream`).
- `trusted` still lists the code (in `--json` and the report) but asks nothing. `--yes` accepts a `review` policy; with no terminal and no `--yes` the command fails with `review-required`.
- **`scripts = "deny"` scope:** package-wide (the package is not installed, `blocked-by-policy`): `script`, `fetch`, `provider` (source-defined declarative provider), `build` (plugin manifest command). Item-only (the code is dropped): hooks, manual checks, env sources, render-time executables. Not blocked, always reviewed: skills, deployed `bin` scripts, service units. A declarative provider with `review = { manifest, commands }` is refused only when its manifest lists commands (v1 rule, `scripts-denied` at run time). Blocked items need no confirmation and are not recorded as reviewed.

### D9. What was reviewed is recorded per machine
- `ReviewRecord` (`<state>/reviews/<alias>.json`, `Dirs::review_record`): the canonical source, the rev, and per item key the package, kind, path, line count and `sha256`. It is written only after the add or pull went through (`Review::accepted_record(...).save`), replacing the entries of the packages reviewed and keeping the others.
- **Why per machine, not in `dots.lock`:** the lock travels. A second machine pulling the same lock has not reviewed the code and must see it all; a record in the repo would let one machine's confirmation stand for all.
- A pull compares hashes by item key: `changed` items carry a unified diff built from the reviewed rev's text, which is re-read from the mirror and used only when its hash equals the recorded one (otherwise the whole text is shown). Code gone from the source is `removed`. An unchanged pull has nothing to confirm.

### D10. How a followed upstream joins the resolved set (tasks 1.2, 1.3)
- **Composition, not a second resolver.** `Repo::follow` (dots-model) folds each upstream's imported items into the repo under their bare names, before overrides; the resolver, settings, status, plan and apply then see ordinary packages and bundles. Each carries `followed` (alias, url, rev, name in the upstream), and `package.dir` points into `<data>/upstreams/<alias>/<rev>/`, so links and renders use the pinned checkout. `dots-cli/src/upstream.rs` produces the layers (pins from `dots.lock`, checkouts built from the mirror through a temporary directory and a rename).
- **What is imported.** The named items plus their closure inside the upstream (bundle `include` and members, package `requires`). `rename` (`--as`) maps an item to another bare name and rewrites the references inside the closure. Collisions (local item, or another upstream) are `name-collision`, checked for every closure member.
- **Selection.** Explicit imports are roots of the resolved set on every machine that uses the repo (a bundle in `machine.toml` is per machine, but `import` is committed). Each upstream with imports gets a synthetic bundle `upstream:<alias>` that includes the imported bundles and lists the imported packages; the CLI adds it to the machine's bundles, so `why` shows `machine -> upstream:<alias> -> ...`. Alternative rejected: writing the bundle into `machine.toml` (a side effect on a machine file, and the spec's follow scenario names only `dots.toml` and `dots.lock`).
- **Layering.** The upstream resolves on its own (`Repo::follow` of its own upstreams, then `effective` with only its committed `overrides/`, facts-only platform chain). Its effective object is the *definition* of the followed item (`Follows.defs`), so your overrides merge on top of its committed overrides rather than the raw file. Its `dots.toml` is the lowest layer under yours; its `[settings]` feed the `upstream` settings scope.
- **Chains.** An upstream's own upstreams are pinned by the `dots.lock` committed in it (a missing pin is `upstream-not-locked`); a cycle is `upstream-cycle`. Items an upstream holds only through its own upstream cannot be reviewed from the direct source's tree (`missing` in the review) and have no `[[content]]` row; their provenance is the direct upstream.
- **Lock.** `[[upstream]] alias, rev` plus one `[[content]]` row per followed item, `item = "<alias>:pkg:<name>"` or `"<alias>:bundle:<name>"`, `tree` = git tree (package) or blob (bundle) id at the rev. Integrity checks of followed content are task 2.4; `source_rows` and `check_sources` skip followed packages.
- **Scope of `add`.** `--exclude` and `add bundle <name>` came with the real-machine preview (D11), and `--no-deps` is copy-only (a follow cannot persist "without requires" in the `[[upstream]]` schema); all three fail with `add-option-unavailable` or `not-implemented`. An existing alias keeps its pin on a second `add`. `add` writes nothing until the review and the confirmation pass; unpacking the checkout is a cache fill and also happens on `--dry-run`.
- **Copy.** Takes the source's own files at the rev (an item an upstream imports from another upstream is not copied: `not_copied`). Bundles gain an `origin` key (schema addition) so a bundle copy has a merge base. `--no-deps` copies only bundle members. Copies run the same review and write no `[[upstream]]` or lock row.
- **Policy at resolution.** `scripts = "deny"` is applied in `load_repo`: the review of the pinned rev names the blocked packages, which get `Package.blocked` and the resolver state `blocked-by-policy` (not expanded, shown by `why`, `status`, `plan --targets`). It needs the mirror to hold the pinned commit; otherwise a warning says the policy could not be checked.
- **Provenance.** `why`, `status <pkg>`, `plan` and `apply` show `followed` (text line and `--json` object). `adopt` of a followed package's file is `adopt-followed` unless `--machine`.

## Sources and pull (task 2.1)

### D12. `sources` reads the mirrors; `pull` checks a candidate lock
- **`sources` never fetches without `--refresh`.** It opens the store offline, so the TUI can call it on every frame of the Sources panel and Home. `--refresh` fetches each source (`--offline` still wins); a source that cannot be read is `state` = `not-cached | unreachable | error | stale` on its entry, not an error of the command. "Behind" is the commit count between the pin and the followed ref's head; "changed" compares the lock's `[[content]]` git tree ids with the head's trees; `checked_at` is the mirror's `FETCH_HEAD` mtime (`Store::checked_at`). The JSON is additive over the shape the TUI was written against (`sources[].name|url|behind`).
- **A pull is decided on a candidate lock.** The repo is loaded twice, with today's lock and with the lock moved to the new rev (`load_repo_with`), and only problems that are **new** stop the pull (`pull-stopped`, lock untouched): the load errors, stale keyed overrides (`Items::lint`), `patch-does-not-apply` for patch layers on followed content (the files phase renders the followed packages with an empty resolution, `RepoFiles::render_failures`), name collisions. A repo that was already broken does not block every pull. `sources` shows the same blockers ahead of time (`pull_blockers`).
- **Only `dots.lock` is written for a followed pull** (the `[[upstream]]` rev, and the `[[content]]` rows of that alias are replaced), plus the per-machine review record after the confirmation. `--to` takes anything the mirror resolves, including an older rev. The checkout of the new rev is unpacked during the check (a cache fill, also on `--dry-run`).
- **Review on a pull** reuses D7-D9: the record of what this machine accepted is the base, so only changed code is listed and asked about. For a copy the code at the origin rev counts as reviewed (there is no record for a copy), so a pull shows what changed upstream since the copy was made.
- **Copies merge in memory per file** (`git merge-file`, labels `yours`/`base`/`theirs`; no repository is touched). Binary files and changed-vs-deleted are conflicts that keep the local file. `[origin]` always moves to the new rev, also with conflicts: the markers are the unfinished work, and re-merging the same change twice would be worse. With conflicts the exit is 1 (`pull-merge-conflicts`) and `--commit` holds back the commit. A copy renamed with `--as` keeps its `name` through the merge.
- **`pull` takes one target** (`<source|item>`, as `--help` already said); several aliases are several runs. Unknown target is `pull-target-unknown` listing what exists.
- **Not done here:** the "stale override" check is the model's keyed/whole-object lint; a followed package's setting removed upstream that a *machine* override targets is only found where machine overrides are loaded (same loader, so it is covered when the machine has them).

## Real-machine preview (task 1.4)

### D11. The preview resolves the repo as the add would leave it, and runs nothing
- `preview.rs` loads a `Candidate` (the repo after the add, in memory) with the real providers, and compares the active set with the machine: one verdict per package (`new`, `adopt`, `upgrade`, `shadow`, `conflict`) and per file (`new`, `same`, `replace`, `edit`, `blocked`), headline counts of each, and `data.preview` in `--json`. Follow, copy and `add bundle <name>` all use it; `--dry-run` stops after it.
- **Read-only (D10).** Provider `installed()` reads go through the same caches `status` uses; every command goes through a `NoCode` runner that refuses shell invocations, so a script package's `check` and a declarative provider's commands are never started. Such a package is `new` with `unchecked = true` ("not checked"). No network: version offers are not asked, a range is compared to the installed version only.
- **Shadow** is decided from the package's binaries (`bins`/`which`): a copy on `PATH` that no provider owns. The line says which copy wins by `PATH` order (`existing`, `new`, `unknown`) and offers `--exclude <pkg>`.
- **`replace`** shows a structural diff (or text) and names the backup location; the confirmation question also offers `d` to see all diffs.
- **`--exclude` persists.** Schema addition: `exclude = [..]` on `[[upstream]]` (package names in the upstream, or `pkg:<name>`). `Repo::follow` turns them into excluded keys (after `rename`), so they hold across `pull`. A name the source does not bring in is `add-exclude-unknown`; with `--copy` it is `add-option-unavailable`. For `add bundle <name>` (own bundle) it is the machine's own `exclude`.
- **`add bundle <name>`** (no source) adds a local bundle to `machine.toml`, previews only the packages that become newly active, and has `mode = "enable"`.
- **JSON compat.** `preview` is a new key. `source` and `review` stay required objects for `mode = "enable"` (empty values, all-zero rev) because making them nullable or optional is a breaking change under the compat snapshot; the baseline was updated additively (`DOTS_UPDATE_COMPAT=1`).

## Eject and uneject (task 2.2)

### D13. Eject writes a copy and marks the item `ejected`; uneject expresses edits as one override
- **Why not `exclude`.** `exclude` keeps a package off the machine but the item still claims its key, so a local copy collides. Schema addition on `[[upstream]]`: `ejected = ["pkg:<name>", "bundle:<name>"]` (names in the upstream). `Repo::follow` skips an ejected item **when a local item with its key exists** (otherwise it is followed as before, so deleting the copy heals itself), keeps it selected (an explicit root stays in `upstream:<alias>`), and records it in `Follows.ejected`. The import list and the closure are untouched: the ejected item's `requires` and a bundle's other members stay followed.
- **What is written.** The base is the upstream's own file at the pin (not `Follows.defs`, which has the machine's top-level `platform` tables merged and removed), through the committed `overrides/` of the source and the `--as` renames (`rewrite_followed`), then this repo's repo-scope overrides (`EffectiveInfo::fold_onto`, no platform chain, so platform tables stay tables). Equal to the source's file: copied byte for byte; else regenerated by `to_toml` (comments lost). `[origin]` gets the pinned rev and the `[[content]]` tree. Repo overrides are removed; profile/machine overrides and per-file layers (`overrides/packages/<pkg>/files/...`, keyed by package key) keep applying, so file layers are not folded.
- **Safety net.** After writing, the repo is reloaded and the item's effective object (without `platform`, `schema`, `origin`, `name`) must equal the one before; otherwise snapshots of `dots.toml`, `dots.lock`, the override files and the new item are restored (`eject-changed-effective`). Same for uneject (`uneject-changed-effective`).
- **Uneject.** Base = source at `[origin]` rev (materialized from the mirror) through the same steps. Target = the copy's definition with its repo overrides folded. `dots_model::express` builds the partial copy that gives the target (scalars set, tables recursed, plain lists replaced, keyed lists/tables by key with `remove = true`) and simulates the merge to prove it; a dropped plain key, a rename and an order change are listed as inexpressible. Any change of another file of the package (free text, including an executable bit) is inexpressible too, shown with a diff. One override file replaces the old one. A plain `add --copy` copy gets a new `[[upstream]]` entry (alias by `default_alias`, made unique) with `import`. The pin of an existing entry is kept (a copy behind or ahead of it is caught by the equality check); a new entry pins the `[origin]` rev. A candidate load (`Candidate.without`) detects collisions before anything is written. No code review is repeated.
- **Limits.** Chained items are refused (`eject-through-chain`); the members of a bundle copy must be unejected one by one.
- **Shared helpers added** (for the parallel tasks): `dots_model::{EffectiveInfo::folded/fold_onto, merge_override, express, to_toml, rewrite_followed}`, `Candidate.without`, and visibility only in `add.rs` (`copy_dir`, `write_origin`, `edit_manifest`, `ManifestEdit`, `Origin`) and `pull.rs` (`Files`, `read_item`, `read_local`, `read_dir_files`).

## Patch layers on upstream content (task 2.3)

### D14. Patches are override-scope layers; `adopt --as-patch` writes them
- **What already existed.** The files engine applied `*.patch` layers exactly (no fuzz, no offset, result is a new string so never partial), skills had `overrides/packages/<pkg>/<path>.patch`, and `pull` already stopped on a new `patch-does-not-apply` (`RepoFiles::render_failures`). Missing: patches over ordinary `[[files]]`, per-package atomicity at apply, provenance, `adopt --as-patch`.
- **Location.** `overrides/packages/<pkg>/files/home/<rel>.patch` (`files/root/...` outside home): the override layer's path from `override_layer_rel` plus `.patch` (`override_patch_rel`), in the repo, machine-profile and machine-local override scopes, each scope's patch after its layer (`RepoFiles::extra_layers`). A patch applies to the layer before it (the last layer of the file, not the merge of all: single-source files are the case this serves).
- **Link and copy entries.** With a patch over them they resolve as a render of `[source, patches...]` (`promote_to_render`), so followed `link` files can be patched; the destination becomes a generated file. Other modes ignore patches.
- **All or nothing per package.** Plan-time `patch-does-not-apply` steps keep only the failed steps of their package (`hold_back_patch_failures`), so no other file of it is written or removed. The engine reports it as itself: `FileStepResult.error` (new, optional) replaces the generic `write-failed`.
- **`adopt --as-patch`** (`dots_files::adopt_as_patch`): diff (`patch::make`, 3 lines of context) between the text of the layers below the patch and the edited file; an existing patch is replaced by one against the unpatched text and removed when the diff is empty. Written, then verified by rendering with it; rolled back and `adopt-unsupported` when it does not reproduce the edit. Repo scope by default, `--machine` for this machine; `--layer` conflicts (usage). Works for `copy` and `render` files, followed or not; `link` is `adopt-unsupported` (the edit would land in the checkout; 2.4's content hashes are what notice that).
- **Provenance.** `plan`/`apply` data `patched[]`, `status` file items `patches[]`, `why` `patches[]` (`patches.rs`); schemas additive. `adopt` schema gained `method` values `patch` and the already emitted `none`.
- **Left.** Link-mode followed files cannot be adopted as patches (hand-written patches work). Patches over a multi-layer merge apply to the last layer's text only. A patch file with no matching entry is not linted.

## Integrity, author pins and trial from a source (task 2.4)

### D15. Hashes of followed content, author pins, `try --from <source>`
- **Hashing a checkout without git objects.** `Git::tree_id_of_dir` and `blob_id_of_file` (dots-source) compute the git tree/blob id of unpacked files (`hash-object --no-filters`, a throwaway index, `write-tree --missing-ok`), so the checkout is compared with the `[[content]]` ids already in the lock, with no lock format change. Not available where the exec bit is not on disk (non-unix): such a row is `unverified`.
- **Where it runs.** `verify` (kind `upstream`, `pin`; additive enum values), `apply` and `apply --dry-run` (refuse before running, all rows of the lock), `pull` (the candidate's new rows against the unpacked new checkout; author pins through `pull::problems`, so only *new* failures stop it, as `pull-stopped` + `integrity-mismatch`). No new error for hashes: `integrity-mismatch`.
- **"Rewritten history".** A commit id cannot change content, so a hash mismatch means a tampered checkout or lock. A force-push shows as the pinned rev and the new head not being ancestors of each other: warning `upstream-history-rewritten` on pull (the pinned content is still in the mirror and unpacked).
- **Author pins** are the spec's `[integrity]` table (the spec has no other meaning of "pin"): files by relative path, `tree` = sha256 of the `sha256sum` listing without top-level `package.toml` (it may hold the pin). Checked against `package.dir`, so for a followed package it is the pinned checkout (patch layers are not applied), and a follower's override can pin an upstream's file. `apply` refuses only for packages in the resolved set; `verify` checks all. A pin that is not a sha256 or points outside the package is a mismatch.
- **`try <name> --from <source>`**: `--from` is a source when it is not a git ref of the main repo and parses as a source or alias (ref wins). The trial worktree is created from HEAD, then `add pkg <source>:<name> --commit` runs against the worktree root (`add::Args.root`), so the review, policies and confirmation are add's; any failure removes the worktree (and the branch if new). Only packages; the switch places files, `apply` installs. `--yes` added to `try`.
- **Left:** `uneject`/`eject` of followed content interplay with pins; bundle trials.
