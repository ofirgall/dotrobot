# dots bug log

Bugs found while migrating real dotfiles repos to dots (Mac, Ubuntu, Windows). Numbering is stable; a bug is
**fixed** (with the test that proves it), **open**, **obsolete**, or not a dots bug (**dotfiles**, **not reproduced**).
Task 6.13 of `openspec/changes/implement-dots-v1/tasks.md` triaged 9-21 and fixed 40, 46 and 47.

Test locations: `crates/<crate>/tests/<file>.rs::<test>`.

## 1-8 (fixed in the v02b image)

1. [hooks] never executed. Fixed: `dots-cli/tests/migration_bugs.rs::a_post_files_hook_runs_with_the_script_environment_and_a_dry_run_does_not`.
2. provider `shim` key parsed but never creates the shim. Fixed: `migration_bugs.rs::a_provider_shim_is_created_and_status_notices_when_it_goes_missing`.
3. needs_root script check runs as `sudo -c <text>` and always fails. Fixed (see also 19).
4. dir under packages/ without package.toml is fatal for every command. Fixed: `migration_bugs.rs::a_directory_without_package_toml_only_warns`.
5. package with no providers/bin/files gets installed via every provider. Fixed.
6. uv rejects kind = "venv". Fixed.
7. apt batches run concurrently with scripts, dpkg lock races. Fixed.
8. `--home <scratch>` changes HOME for provider queries. Fixed.

## 9-21: triage (task 6.13)

Every one of 9-21 was already fixed in the code; none is open. Verdicts and proving tests:

9. Flat apt repositories (`deb url ./`) cannot be declared. **Fixed.** `dots-providers/tests/apt.rs::flat_repository_is_written_without_components`, `dots-resolve/tests/spec_sources.rs::flat_apt_repository_by_empty_components_or_flat_key`, and `apt_repo.rs` unit tests (`flat_repository_has_no_components_line`, `flat_and_components_conflict`).
10. Custom `[providers.*]` never "available" at plan time. **Fixed.** `dots-cli/tests/migration_bugs.rs::a_declarative_provider_whose_tool_comes_from_a_package_in_the_run_is_planned_after_it`.
11. `[[xdg]]` planning errors the whole plan when xdg-mime is not installed yet. **Fixed.** `dots-settings/tests/settings.rs::xdg_with_the_tool_not_installed_yet_is_deferred_for_that_entry_only`.
12. One unknown apt name fails the whole batch. **Fixed** (per-package retry). `dots-providers/tests/apt.rs::a_failed_install_batch_offers_per_package_retries`, `dots-engine/tests/engine.rs::a_batch_that_stopped_part_way_keeps_what_installed_and_retries_the_rest`.
13. apt repo key must be armored. **Fixed** (binary keys detected, stored as `.gpg`). `dots-providers/tests/apt.rs::binary_key_is_accepted_and_stored_as_a_gpg_keyring`, `key_that_is_not_armored_is_refused`.
14. Script `install = "x.sh"` semantics. **Fixed, decided and documented**: a single token naming an existing file in the package dir runs that file, anything else is shell text (ARCHITECTURE.md "File or shell text", `docs/providers.md`). `dots-providers/tests/script.rs::a_single_token_naming_a_file_in_the_package_dir_runs_as_a_file`, `anything_that_is_not_one_existing_file_stays_shell_text`.
15. Script check/version/install run without the `[env]` path dirs. **Fixed.** `migration_bugs.rs::script_commands_see_the_env_path_directories_of_active_packages`.
16. Concurrent script packages that write a shared config race. **Fixed** (`lock = "<key>"` serialization). `migration_bugs.rs::script_packages_with_the_same_lock_never_run_concurrently`.
17. uv `kind = "lib"`, `python = "system"` fails on Ubuntu 24.04 (PEP 668). **Fixed**: refused up front with a clear error, opt in with `break_system_packages = true` (uses sudo when the target is not writable). `dots-providers/tests/uv.rs::system_lib_on_externally_managed_python_is_refused`, `break_system_packages_opt_in`.
18. cargo defaults to `--locked`; old crates fail with current rustc. **Fixed**: `locked = false` opt-out and a hint on a locked compile failure. `dots-providers/tests/cargo.rs::locked_compile_failure_hints_locked_false`.
19. [FIXED v02d] `sudo -n` env_reset drops HOME and DOTS_* for needs_root scripts (documented in `docs/providers.md`).
20. Provider switch (apt -> script) leaves the old copy installed, labelled "installed outside dots". **Fixed.** `dots-engine/tests/engine.rs::a_provider_switch_installs_the_new_copy_then_removes_the_one_dots_installed`, `a_switch_keeps_an_old_copy_dots_did_not_install`; `dots-cli/tests/migrate.rs::migrate_from_removes_the_other_providers_copy_once_the_package_already_uses_the_target`.
21. Script-provider binaries in a package's `[env]` path dir show "unknown owner". **Fixed.** `dots-cli/tests/status_inventory.rs::a_binary_in_a_packages_env_path_dir_is_owned_by_that_package`.

## 22-45 (fixed before 6.13)

22. [FIXED v02f] `dots which` hinted a no-op `dots migrate X --to cur`; now `migrate --from <old> --to <cur>`.
23. [FIXED 1aca45f] brew batches casks in one command: one failure marks all failed. Per-item retry (`brew.rs::retry_each`, `engine.rs::a_batch_that_stopped_part_way_keeps_what_installed_and_retries_the_rest`).
24. [FIXED 1aca45f] cargo git package adopted from a different source; source/rev mismatch not detected.
25. [FIXED 1aca45f] cargo git fetch fails when gitconfig rewrites https to ssh; `CARGO_NET_GIT_FETCH_WITH_CLI=true`.
26. [FIXED 7845c66] custom provider `{source}` ignored the provider block's `source`.
27. [FIXED c791c0c] apply output only printed at the end; progress now streams with a live log.
28. [FIXED ce8a23c] brew `latest()` ran one `brew info` per cask.
29. [FIXED ba20709] apply stream summed per-package durations; partial failure read as all failing.
30. [DOTFILES] flameshot cask disabled by Homebrew 2026-09-01 (Gatekeeper); package made Linux-only in the dotfiles repo. Not a dots bug, no code.
31. [FIXED 56653b3] upgraded cargo packages planned as a downgrade to "?".
32. [FIXED a8685bd] adopt skipped `post_install`; hooks of an adopted package are pending until they run.
33. [NOT REPRODUCED] `dots plan herdr-collie-setup` took more than 5 minutes once; 33s on a8685bd. Suspected cold brew cache plus per-spec constraint queries, which bug 42 (d94d506) removed. Watch for it. No code.
34. [FIXED 9a22344] status vs plan disagreed about drift.
35. [FIXED 9a22344] status did not say an item is waiting on sudo.
36. [FIXED 9a22344] a setting whose key does not exist yet read as `unknown`.
37. [FIXED ef67500] `sudo dots apply --with-sudo` ran all of dots as root; dots now refuses (`dots-cli/src/sudo_guard.rs` unit tests).
38. [FIXED ef67500] plan's script version checks could hang on an invisible ssh prompt (`dots-cli/tests/query_timeout.rs`).
39. [FIXED b627ec0] `--with-sudo` brew cask hung 20 minutes: with_tty commands now stay in the foreground process group.
40. See below (fixed in 6.13).
41. [FIXED 8890684] one unqueryable script instance failed all script packages (`status_inventory.rs`).
42. [FIXED d94d506] plan slow: resolver built LiveOffers with no candidates; now one batch per kind.
43. [FIXED fe8e984] Packages run before files, so a dangling managed link broke package steps (Windows cutover): links whose destination is a dangling symlink are repaired before the package phase.
44. [FIXED 2657cc0] Apply's env overlay only carried packages installed in this run: the overlay is now seeded with the env of every active satisfied package.
45. [FIXED 6fdcb4c] Windows: cargo path crates (`path+file:///C:/...`) never matched their dir.

## Fixed in 6.13

### 40. A timed-out cask install leaves brew thinking the cask is installed (Mac cutover)

`brew install --cask cloudflare-warp` timed out: Caskroom had the metadata and the `.pkg`, but the installer never ran
and there was no `/Applications/Cloudflare WARP.app`; the next plan had no step.

**Fixed** two ways in `dots-providers/src/brew.rs`:

- `installed()` no longer reports a cask whose declared app is missing: `app` artifacts (their resolved `target`) and the
  absolute `.app` paths in `uninstall.delete` (how a `pkg` cask names its app). A cask without an app artifact (binary
  only) is unaffected. The next plan then installs it again.
- `exec` rolls back a cask **install** that hit the timeout with `brew uninstall --cask --force <names>`, logged in the
  step's log. Formula installs and cask upgrades are never rolled back (an upgrade timeout must not remove a working app).

Tests (`dots-providers/tests/brew.rs`): `a_cask_whose_app_is_missing_is_not_installed`,
`a_pkg_cask_is_checked_through_its_uninstall_delete_paths`, `a_timed_out_cask_install_is_rolled_back`.

Open question: a cask whose app lands outside the artifacts brew reports (or a `pkg` cask with no `delete` path) is still
trusted; for those only the rollback protects. Also, if `installed()` drops a stale cask that is already half-installed from
before this fix, `brew install --cask` may answer "already installed" and do nothing; the user runs `brew uninstall --cask
--force <name>` once. A `--force` on cask installs was not added because it would overwrite apps dots did not install.

### 46. Files are written through a parent-directory symlink into a foreign location (Mac cutover)

`~/.config/ghostty` was a dotbot link into the old dotfiles layout; dots linked `config` and `config.platform` through it.

**Fixed** (most conservative option: report, never replace): `dots-files` plans a file whose destination has a symlinked
parent directory that dots does not own as a failed step with error `parent-symlink` (and `dots status` shows it as
`conflict` with a hint). Nothing is written. "Owned" means the link is a destination recorded in the files ledger or a
destination of the same plan. The manual fix is to replace the link with a real directory.

Exempt: a link that is a direct child of `$HOME` (`~/.config`, `~/Documents` are redirected on purpose, by OneDrive on
Windows, by users on Linux).

Test: `dots-files/tests/regressions.rs::a_foreign_symlinked_parent_directory_is_reported_not_written_through`.

Open question (design): should dots offer to replace the parent link with a real directory, backing up the contents, as
the bug suggested as the alternative? That is destructive to the link target's users (here the old repo), so it was left
to the user. Should the exemption for direct children of `$HOME` be configurable, or should it extend to a symlinked
`~/.config` pointing outside `$HOME`?

### 47. `dots apply --sudo-only` lists non-sudo setting changes in its confirmation, then does nothing (Mac)

**Fixed:** `Plan::sudo_scope()` (`dots-engine/src/plan.rs`) is the part of a plan `--sudo-only` runs: sudo packages, root
settings and the install hooks of sudo packages. The confirmation (and the downgrade check) uses it, so only what will run
is listed; with an empty scope there is no prompt and the report says "Nothing needs sudo." plus the count of steps a plain
`dots apply` would run.

Tests: `dots-engine/tests/engine.rs::sudo_policy::sudo_only_confirmation_lists_only_what_it_will_run`,
`sudo_only_with_nothing_that_needs_sudo_does_not_prompt`;
`dots-cli/tests/settings_services.rs::sudo_only_with_only_ordinary_settings_says_nothing_needs_sudo`.

Known leftover: the confirmation lists a sudo package that depends on an ordinary package not yet installed (it will be
skipped with "run `dots apply` first"); the end-of-run report says so.

### 48. An inject block is written through a foreign symlink into another repo (migration trial)

`~/.zshrc` was still a GNU stow symlink into `/old-repo/zsh/.zshrc`. A package's `inject` entry for it planned as a plain
create, and `dots apply` wrote the block through the link, silently modifying a file outside dots' control.

**Fixed:** an inject destination that is a symlink dots does not own is a `conflict` (plan: action `replace`, backup
`move`; status hint "target is a symlink to <dest> not managed by dots"). "Owned" means a `link`/`render` record for the
destination in the files ledger, or a link pointing into dots' state dir (active tree, generated files). Apply reads the
link's content, moves the link to `backup/<run-id>/` (the manifest records it; `dots restore` puts the link back), and
writes a regular file holding the old content plus the block. The old repo's file is never touched.

Modes checked: `copy` and `render` already planned a symlink destination as `conflict` and replaced it (atomic rename,
never through it); `link` compares the link target; `dir`, `terminfo` and files under a symlinked parent are covered by
bug 46. Only `inject` wrote through. (Settings merges are rendered files, so they are the `render` case.)

Tests: `dots-files/tests/files.rs::inject_over_a_foreign_symlink_is_a_conflict_and_never_writes_through`,
`inject_through_a_symlink_into_dots_state_is_not_a_conflict`, `copy_and_render_over_a_foreign_symlink_do_not_write_through`.

### 49. `font` ignores fonts that are already in the font directory (v1 acceptance, Mac)

`installed()` read only the ledger, so fonts copied there by hand were "missing" and the plan installed them again.

**Fixed:** `installed()` also compares the package's local files (`src`) with the font directory by SHA-256; all present with
identical bytes counts as installed (the engine adopts it like any install outside dots; nothing is written, and `remove`
leaves files dots did not place). A file with different bytes, or a missing one, is not installed, and apply still refuses
to overwrite a file dots did not place ("is not a font dots placed"). For an archive source (`url`, `source`+`asset`) the
bytes are only known after the download, so those are compared at apply: identical files are taken over into the ledger
without being rewritten (and without an `fc-cache` run when nothing was copied). `dots-cli` registers each font package's
options with the provider so `installed()` knows what to look for.

Tests (`dots-providers/tests/font.rs`): `identical_fonts_already_in_the_font_dir_count_as_installed`,
`different_bytes_or_a_missing_file_is_not_installed_and_is_not_clobbered`,
`apply_adopts_identical_files_into_the_ledger_without_rewriting_or_fc_cache`.

Open question: a pre-existing archive-sourced font still plans an `install` (download) because `installed()` runs no network.

### 50. `archive` refuses a pre-existing install: "already exists and dots did not create it" (v1 acceptance, Mac)

**Fixed:** with no receipt, `installed()` reports `unknown` (a version nobody can read) when the target (`extract.to`, or
the default owned directory) exists and holds every declared `bins` path (or is non-empty when none are declared). The
engine then adopts it and does not install. A target that exists but is not recognisable still fails at apply, but `plan`
now says so: the action line carries `[conflict: <dir> exists and dots did not create it; ...]`. Not applied for `.deb` /
`.vsix` and when `extract.to` contains `{version}` / `{tag}` (the target is unknown without a version).

Tests (`dots-providers/tests/archive.rs`): `an_install_outside_dots_with_the_expected_bins_is_adopted_not_refused`,
`a_target_that_is_not_the_package_is_a_conflict_in_the_plan_and_in_apply`,
`a_clean_target_plans_without_a_conflict_and_a_receipt_makes_it_ours`.

Known leftover: an adopted install has no receipt, so no `~/.local/bin` links are made for it.

### 51. `browser-ext` ignores extensions the browser profile already has (v1 acceptance, Mac)

**Fixed:** `installed()` also asks the profiles (the package's `profiles`, else every profile, per the spec) of every
browser the package targets on this machine: an entry in `Preferences` / `Secure Preferences`, or an `Extensions/<id>/`
directory, counts as installed (version from the manifest or the directory name). It must be present in every target
browser. A directory without a preferences entry is on disk but not `enabled`, so the "Enable <name>" manual action stays
open. `method = "policy"` and `managed` packages are never satisfied by a hand install (the policy document is the point).

Tests (`dots-providers/tests/browser_ext.rs`): `an_extension_the_profile_already_lists_counts_as_installed`,
`an_extension_in_secure_preferences_or_the_extensions_dir_counts_too`,
`an_extension_missing_from_a_target_browser_or_a_profile_is_not_installed`,
`a_policy_package_is_not_satisfied_by_a_hand_install`.

### 52. `[providers.archive] version` is accepted but never read (v1 acceptance)

**Fixed:** `archive_config` passes it to `ArchiveConfig::version`: the release to install when the package itself names no
version (the package's own `version` still wins). `latest()` reports it without a lookup, so changing it shows as an
upgrade. Tests: `dots-providers/tests/archive.rs::the_version_key_is_what_gets_installed_and_what_latest_reports`.

### 53. `font` ignores the wanted version; a url bump does not re-install (v1 acceptance)

The archive download always resolved the latest release, `[providers.font]` had no `version`, and the ledger version was a
content hash.

**Fixed:** `[providers.font]` accepts `version` (the release; falls back to the package's `version`) and passes it through
to the archive download, so a `{version}` url and a GitHub tag lookup use it. The ledger records the version and a
fingerprint of the source (`url`, `source`, `asset`, `sha256`, `version`); `stale_reason` ("font source changed") makes a
changed one show as an upgrade. A ledger written before the fingerprint existed is never stale.

Tests (`dots-providers/tests/font.rs`):
`a_changed_url_or_version_makes_an_installed_font_stale_and_the_version_reaches_the_download`,
`downloads::the_version_key_selects_the_release_to_download`.

### 54. Provider subprocesses do not see the `[env] vars` of active packages (v1 acceptance)

`NPM_CONFIG_PREFIX` set by an `npm-prefix` package reached shells through env.sh but not `installed()`, `latest()` or the
other planning queries: `with_env_path` only added `PATH`, and skipped a package that contributed only variables.

**Fixed (general):** `with_env_path` folds every active package's `[env]` (path and vars, in package order, later packages
winning) into the provider context's environment. The package value overrides the same variable in the real environment,
as env.sh's `export` does in a shell; the apply phase already did the same for steps and hooks.

Tests: `dots-cli/tests/provider_env.rs` (`a_vars_only_package_reaches_the_installed_query`,
`the_package_value_wins_over_the_real_environment_like_env_sh_does`, `installs_see_the_variable_too`).
### 55. `dots lint` and `dots plan` accept a `[[files]]` entry whose `src` is not in the package (real migration)

**Fixed.** New error `file-source-missing`. `dots lint` (`dots_files::lint_sources`) reports every plain `src` and
`layers` path that does not exist (`dir` entries and `auto` layers list no source; a `render` entry with a plain `src`
may live in its `<src>.<platform>` siblings alone). `resolve_entry` fails the entry the same way, so `plan` and `apply`
show a failed file step with the message instead of a link to nothing. When the nearest existing ancestor of the source is
an empty directory or a path listed in `.gitmodules`, the message says "src missing; submodule not checked out?".
`status` keeps showing an installed link whose source was deleted as `dangling` (doctor's error); any other such entry is
`failed`. The spec is silent on a missing source; this follows the schema rule that lint rejects what apply cannot do.

Tests: `dots-files/tests/files.rs::a_missing_source_is_an_error_and_a_missing_submodule_says_so`,
`dots-cli/tests/migration_bugs.rs::lint_and_plan_reject_a_missing_source`. The `warny` lint fixture got the source file it
named.

### 56. A declarative or bundled provider table accepts unknown keys silently (real migration)

**Fixed.** `[providers.gh-ext] repo = "dlvhdr/gh-dash"` was accepted and ignored (the install then ran with `{source}`
falling back to the package name). `dots_cli::providers::declared_table_errors`, run when the repo loads, now reports
`schema-unknown-key` with the file and line for: a package's block of a declarative or bundled provider (valid keys: `name`,
`id`, `bin`, `bins`, `shim`, `when`, `requires_sudo`, `source`, `version`) and a `[providers.<id>]` table in `dots.toml`
(valid keys: the definition keys, `available` ... `lock`). The hint lists the valid keys and, for `repo`, `url`, `package`
or `ext`, says that `source` names what to install (gh-ext reads `{source}`, e.g. `owner/gh-name`; `name` is the native
name). Tables of ids that are neither declared nor bundled are still skipped (they surface as unknown providers).

Test: `dots-cli/tests/migration_bugs.rs::declarative_provider_tables_reject_unknown_keys`.

### 57. cargo packages from `--git` or `--path` show `0.9.5 -> latest` as an upgrade on every plan (real migration)

**Fixed.** A git source has no registry to ask for a "latest", yet the name-keyed latest cache and the offer sources
answered for it (a crates.io namesake, or an entry from before the package moved to git). `dots_engine::latest_unknowable`
(git source without `path`) now makes `status`, `outdated` and both offer sources (`CachedOffers`, `LiveOffers`) ignore any
latest for such a spec. A git source goes stale only through `stale_reason` (the pinned `rev` or url moved, provider-contract
"Cargo and uv path and git sources"); a `path` source keeps its working-tree version (crate version plus repo rev), which
the spec says makes it outdated when the directory changes.

Tests: `dots-engine/src/plan.rs::latest_tests::only_git_sources_have_no_latest`,
`dots-cli/src/providers.rs::git_offer_tests::a_git_spec_is_offered_nothing_from_the_cache`.

Not reproduced end to end: the report gave no repo, so the exact trigger (cache namesake vs. a `stale_reason` mismatch,
which prints a note) was inferred from the code, not observed.

### 58. `AppleSymbolicHotKeys.<n>` dict values report a change although they match (real migration)

**Fixed, cause inferred.** The comparison kept the number kind at every depth, so a dict that a plist stores with `<real>`
where the declaration has an integer (`parameters = [65535, ...]`, written back by System Settings as `65535.0`) was a
change on every plan, while `defaults read` shows both alike. `dots_settings::same` still keeps the kind for a top-level
scalar (`-int` and `-float` are different declarations; the existing test stays), but inside a dict or array numbers now
compare by value (`same_nested`), including the dotted-key subset check. Booleans, strings, array order and missing or
extra keys are still compared exactly. The spec (system-settings) only says "only values that differ become steps" and that
a value's type comes from the TOML, so this is a reading of "differ" for nested values, not a spec text.

Test: `dots-settings/tests/settings.rs::a_nested_hotkey_dict_from_a_real_plist_matches_its_declaration` (real
`defaults export` XML for entry 164, the all-integer form, the `<real>` form, and a real difference). The all-integer form
already matched before the fix, so the `<real>` case is the one that was failing; I could not reproduce the reporter's
exact plist.

### 59. With `--home <scratch>` uv venvs are still put under the real `~/.local/share/dots/venvs` (real migration)

**Fixed.** `--home` deliberately leaves the provider `Ctx::home` at the real HOME (tools such as brew, cargo and uv live
there), and the uv provider derived its venv root from that home. `Ctx` now has `data_dir` (set from `Dirs::data`, so from
`--home` or the `DOTS_DATA_DIR` / `XDG_DATA_HOME` overrides) and `Ctx::data()`; uv venvs and the font provider's archive
fetches use it. Audit of the rest: the plan, ledgers, backups, journal and `state.json` use `Dirs::state`, downloads and the
latest cache use `Dirs::cache`, archive installs and git upstreams use `Dirs::data`, shims, hooks and files use `Dirs::home`;
all of those already derived from the effective home or the env overrides.

Left on the provider home on purpose, because they belong to the tool and not to dots: cargo's `CARGO_HOME` (and the
`dots-path-revs.json` next to `.crates2.json`), uv's own tool directory and the sidecar `dots-path-revs.json` beside it, and
the font provider's per-user font directory (`~/.local/share/fonts/dots/<pkg>`, `~/Library/Fonts`), which is where the
desktop reads fonts, like files written to `--home`. Say if `--home` should sandbox the font directory too.

Tests: `dots-providers/tests/uv.rs::venvs_live_under_the_effective_data_dir_not_the_provider_home`,
`dots-cli/src/providers.rs::home_tests::sandboxed_home_does_not_change_the_providers_home` (now also checks data and state).

### 60. `[facts]` overrides in machine.toml: only `gui` takes effect, `os`, `distro` and `arch` are ignored (real migration)

**Not a bug in the override; fixed the silence.** The platform-conditions spec says `[facts]` SHALL be able to override `sudo`,
`gui` and `wsl`, and nothing else; `os`, `distro` and `arch` stay detected (overriding them would make `apply` run another
platform's commands on this machine). What was wrong is that the other keys were accepted without a word. Loading the machine
config now warns `facts-override-ignored` for `os`, `distro`, `arch`, any unknown fact, and a `sudo`/`gui`/`wsl` that is not a
boolean; the warning shows in `lint`, `plan`, `status` and the rest. Planning another profile is what `machines/<name>.toml`
profiles are for. `dots facts` prints the detected values and sources, unchanged.

Test: `dots-cli/tests/migration_bugs.rs::ignored_fact_overrides_warn`.

### 61. `dots plan <pkg>` for a package the profile does not reach prints "Nothing to do" (real migration)

**Fixed for `plan`.** The cli-surface and reconcile-engine specs say nothing about it. When a named package exists in the repo
but is not active here, `plan` now replaces the "machine already matches the repo" headline with `` `<pkg>` is not in this
machine's profile, so there is nothing to do for it `` and adds a `target-not-active` warning (stderr and JSON `warnings`)
that says how to include it (add a bundle that lists it to `bundles` in machine.toml, or `dots why <pkg>`). The same
warning covers a package that is inert here (its `when` is false, with the condition), excluded, or replaced. A plan that
has other work for the same targets is shown as before, with the warning added. Not changed: `dots apply <pkg>` still ends
with its generic "nothing to do" wording.

Test: `dots-cli/tests/migration_bugs.rs::plan_for_a_package_outside_the_profile_says_so`.

### 62. `dots show zsh` fails ("not an address") while `dots why pkg:zsh` fails with unknown-package (real migration)

**Fixed.** The cli-surface spec lists `show` and `override` as taking an `<address>` and `why` as taking a package; it does
not say a bare name is allowed, so this follows the safest reading of "accept both where unambiguous".
`show::parse_in` (used by `show` and both `override` forms) resolves a bare head to `pkg:<name>` when it names a package and
to `bundle:<name>` when it only names a bundle, including with a part (`zsh/file:...`). A name that is both a package and a
bundle is an `address-invalid` error naming the two spellings. `dots why` strips a leading `pkg:`. Unknown bare names still
fail as before. Not changed: `plan` and `apply` already took `pkg:<name>`, `bundle:<name>` and bare names.

Test: `dots-cli/tests/migration_bugs.rs::show_and_why_accept_bare_and_prefixed_package_names`.

### 63. Status hints such as `dots apply <pkg>` do not carry `--home` / `--machine-config` (real migration)

**Not changed (open).** The spec does not say hints repeat the global flags, and doing it is not cheap: every hint is a
literal `dots ...` string in `status.rs`, `doctor.rs`, `outdated.rs`, `todo.rs` and the plan views, and the README and status
goldens (and about ten CLI tests) run under `--home` and assert the plain `dots apply <pkg>` form. A prototype that rewrote
the hints of `status` (`dots --home <dir> --machine-config <file> apply x`) worked but broke those goldens, so it was
reverted. If wanted: carry the flags in one place (the report's hint rendering), and keep the README examples generated
without `--home` so they stay plain. Until then, copy a hint together with the flags you passed.

### 64. `npm` is "unavailable" on Linux when node comes from tj/n in a user prefix (v1 acceptance, docker)

The author's `node` package installs Node with `n` into `~/.local/n` (no sudo). The npm provider resolves npm only from
known locations (never `PATH`), and `~/.local/n/bin` was not one, so every npm package failed with "npm not found in its
known locations" even after `node` installed in the same run.

**Fixed:** `~/.local/n/bin/npm`, `~/n/bin/npm` and `$N_PREFIX/bin/npm` are known locations.
Test: `dots-providers` `npm::tests::npm_from_n_user_prefix_is_found`.

### 65. A command timeout does not kill the command's process tree on Debian and Ubuntu (first CI run)

The runner killed a timed-out command's process group with `sh -c "kill -KILL -- -<pid>"`. On Debian and Ubuntu `/bin/sh` is
dash, whose `kill` builtin rejects `--` after a signal name ("Illegal number: -"), so nothing was killed: a hung script's
background child kept the output pipes open and the timeout took as long as the child (30 s for `sleep 30 &`), turning
`timeout` and the query timeouts into no-ops there. macOS `/bin/sh` accepts the form, so it only showed on the Linux runner.

**Fixed:** the group is killed with the `kill(2)` syscall (`rustix::process::kill_process_group`), no shell involved.
Tests (failed on Linux before): `dots-providers` `runner::tests::a_timeout_still_kills_a_detached_tree`, `script`
`hung_script_is_killed_with_its_children_and_reported_as_timeout`, `a_hung_version_is_unknown_with_a_warning_not_an_error`,
`dots-cli` `query_timeout` `a_hung_version_is_a_warning_and_the_plan_succeeds`.

### 66. Resolution ignores `HOMEBREW_PREFIX` while listing honors it (first CI run, Linux)

A brew in a custom prefix, named only by `HOMEBREW_PREFIX`, was found when reading what is installed but not when resolving
which provider can install a package: resolution asks `availability(facts)`, which has no execution context and looked only
at the built-in candidate paths. Result: "no provider can satisfy `jq`" (brew "needs bootstrap") next to a working brew
listing. It hid on machines that also have brew in a standard path.

**Fixed:** `BrewProvider::availability` reads `HOMEBREW_PREFIX` from the process environment, like `availability_in`.
Test: `dots-cli` `migrate` `a_brew_dependency_is_not_an_orphan` (failed on Linux, which has no standard brew).

### 67. `browser-ext` writes into a browser that is not installed, and keeps writes for a dropped browser (real migration, Mac)

1Password creates `~/Library/Application Support/Microsoft Edge/NativeMessagingHosts` on a Mac without Edge. `present()`
took any user data directory as an installed browser, so every Chrome extension was also written to Edge and stayed
`pending-restart` (`restart edge`) forever. Narrowing the package with `browsers = ["chrome"]` did not help: `stale_reason`
only reported browsers missing a write, never writes for a browser no longer targeted, so the plan said "Nothing to do"
and the Edge files stayed (install already removes dropped writes, it just never ran).

**Fixed:** a browser is present when its application exists or its user data directory holds profile data the browser
writes (`Local State` or a `Default`/`Profile N` directory for Chromium, `profiles.ini` for Firefox). `stale_reason`
reports "still set up for <browser>" for a write no target wants, so apply reinstalls and removes it.
Tests: `dots-providers` `browser_ext` `an_empty_user_data_dir_is_not_an_installed_browser`,
`a_browser_dropped_from_the_list_makes_the_install_stale_and_reinstall_removes_its_file`.
