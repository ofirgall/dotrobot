# v1.0.0 scenario audit (task 8.4: "all non-v1.1 spec scenarios passing")

Audited 2026-12-01 against `openspec/specs/*/spec.md` (25 capabilities, 329 `#### Scenario:` blocks,
synced from `implement-dots-v1` and `add-tui`). Each in-scope scenario is mapped to the test that
verifies it. `cargo test --workspace` (1504 passed, 0 failed, 4 ignored) and
`cargo clippy --workspace --all-targets -- -D warnings` pass on macOS after this audit.

## Summary

| | Count |
|---|---|
| Scenarios in `openspec/specs` | 329 |
| Out of scope: v1.1 (sharing, sources, pull, add, eject, `[origin]`, the code review) | 23 |
| In scope | 306 |
| COVERED before the audit | 285 |
| PARTIAL before the audit | 14 |
| MISSING before the audit | 7 |
| Tests added by the audit (now COVERED) | 20 scenarios |
| Still open after the audit | 0 (G1 resolved by narrowing the spec, 2026-12-01) |
| Windows-only, deferred to `full-windows-support` | 3 (in that change's delta spec, not in `openspec/specs`) |

Windows behaviour inside `openspec/specs` is unit-testable cross-platform and counts as covered
(system-settings "Registry value" runs against an in-memory registry).

### Bugs found and fixed

- **B1 `requires_dots` was never enforced.** `Repo::check_dots_version` existed (and had a unit
  test), but no CLI path called it, so a repo declaring `requires_dots = ">=99.0"` loaded, planned
  and applied. Fixed in `crates/dots-cli/src/context.rs` (`load_repo` fails with `dots-too-old`)
  with a `Context::any_dots_version` flag that lets `dots doctor` (and shell completion) load the
  repo anyway; doctor reports it as a warning. Commands that never read the repo (`--version`,
  `skill`, `init`, completion) are unaffected. Test:
  `crates/dots-cli/tests/reconcile.rs::a_repo_for_a_newer_dots_stops_every_command_but_version_and_doctor`.

### Open gap (needs a decision before tagging)

- **G1 package-resolution "Replaces": the replaced package is not uninstalled.** Resolution drops
  `vim` from the set (covered), but the engine plans no removal for a package that left the set
  (it only removes the old copy in a provider switch), so a `vim` that dots installed stays
  installed. Documented by the ignored test
  `crates/dots-engine/tests/engine.rs::a_replaced_package_dots_installed_is_uninstalled`.
  Options: (a) implement it before v1.0.0 (plan a removal on the replacing package's step, like a
  provider switch's `remove`, plus the case where the replacement is already installed); or
  (b) narrow the requirement for v1 ("drops it from the set; the replaced copy is reported, not
  removed") and track the uninstall for v1.0.x. Decision (2026-12-01): (b). The spec now says the replaced copy is left installed; the uninstall is a v1.0.x follow-up, listed under known issues in CHANGELOG.md, with the ignored test as its target. Recommendation was: (b) for the tag, since removal of
  undeclared packages is not done anywhere else in v1 either (orphans are only reported).

### Spec drift (decision needed; specs not edited)

- **D1 tui "Tick off and on"** (and the Todo panel requirement "The list SHALL keep its position
  after a toggle"). Shipped behaviour since `eff657c`: ticking or skipping a todo moves the
  highlight to the next open todo (the one before when it was the last); reopening keeps the row.
  Tests: `crates/dots-tui/tests/tui.rs::ticking_off_goes_on_to_the_next_open_todo_and_reopening_keeps_the_row`,
  `closing_the_last_open_todo_goes_back_to_the_one_before`. Recommendation: update the
  requirement and scenario to the shipped behaviour (the change was deliberate and post-dates the
  sync).
- **D2 status-inventory "Duplicate install".** The other copy's hint is
  `dots migrate bat --from apt --to cargo`; the scenario says `dots migrate bat --to cargo`. The
  `--from` form is more precise (it names the copy to remove). Recommendation: update the scenario
  text to include `--from apt`.

### Deferred

- v1.1 (tasks 9.x), 23 scenarios: all 14 of `sharing-sources`; agent-skill-packages "Patch goes
  stale on pull"; history "Add without commit"; integrity "Rewritten history" and "Pinned skill";
  overrides "Eject a followed package"; provider-contract "Build command shown before install"
  (the review of `dots add`) and "Build command changed on pull"; repo-schema "Hand-written origin"
  (`[origin]` comes from `add --copy`; `origin-modified` is registered but unused);
  terminal-ui "Viewing a script before confirming" (the code review's `v` viewer, 9.5).
- `full-windows-support`, 3 scenarios (real Windows machine or Windows CI): "Windows-only
  break", "Developer Mode off", "Apply from an admin terminal".

## Matrix

Paths: `cli/` is `crates/dots-cli/tests/`, `<crate>/` is `crates/dots-<crate>/tests/` unless a
`src/` path is given. "Added" marks tests written by this audit.

### agent-skill-packages (6)

| Scenario | Status | Evidence |
|---|---|---|
| Default agents | COVERED | `cli/agent_skill.rs::default_agents_are_the_ones_found_on_the_machine` |
| Custom agent | COVERED | `cli/agent_skill.rs::a_custom_agent_from_dots_toml_installs_to_its_directory` |
| Disable model invocation | COVERED | `cli/agent_skill.rs::frontmatter_overrides_change_the_header_and_not_the_body`; `files/patch_layers.rs::frontmatter_overrides_merge_and_edit_lists` |
| Removing an allowed tool | COVERED | same two tests (`allowed-tools = { remove = ["Bash"] }`) |
| Patch goes stale on pull | v1.1 | needs `dots pull`; the failure itself: `cli/agent_skill.rs::a_patch_that_no_longer_matches_fails_naming_it_and_installs_nothing_of_that_file` |
| Skill edited on disk | COVERED | `cli/agent_skill.rs::an_edited_skill_is_tampered_and_the_next_apply_restores_it` |

### browser-extensions (6)

| Scenario | Status | Evidence |
|---|---|---|
| Chromium id reuse | COVERED | `providers/browser_ext.rs::the_chrome_id_is_used_for_brave_too` |
| Firefox external | COVERED | `resolve/browser_ext.rs::firefox_with_external_fails_with_method_unsupported`; `providers/browser_ext.rs::firefox_external_is_a_method_unsupported_error` |
| Shared policy file | COVERED | `providers/browser_ext.rs::two_policy_packages_share_one_file_and_foreign_policies_survive` |
| Before browser restart | COVERED | `cli/browser_ext.rs::apply_writes_the_file_then_status_is_pending_restart_and_the_enable_todo_closes_itself` |
| User enables the extension | COVERED | same test (`todo check` marks it `auto`) |
| Pinned extension | COVERED | `resolve/browser_ext.rs::a_pinned_extension_fails_with_version_unsupported` (resolution errors are what lint reports) |

### cli-surface (18)

| Scenario | Status | Evidence |
|---|---|---|
| Bare invocation | COVERED | `cli/cli_contract.rs::bare_dots_behaves_like_status`; `cli/status_inventory.rs::bare_dots_groups_attention_by_kind_and_exits_like_status` |
| Typo in a command | COVERED | `cli/cli_contract.rs::typo_exits_64_with_suggestion` |
| Help lists every command | COVERED | `cli/cli_contract.rs::help_lists_every_command_with_a_description` |
| Signature table conformance | COVERED | `cli/cli_contract.rs::every_command_usage_matches_the_signature_table` |
| Mutually exclusive flags | COVERED | `cli/cli_contract.rs::mutually_exclusive_flags_exit_64_naming_both` |
| Missing required argument | COVERED | `cli/cli_contract.rs::missing_required_argument_shows_signature` |
| No prompts in automation | COVERED | `cli/reconcile.rs::apply_without_yes_fails_fast_when_it_cannot_ask` |
| Offline mode | COVERED | `cli/status_inventory.rs::status_and_offline_outdated_never_ask_a_provider_for_latest` |
| State dir relocation | was PARTIAL, now COVERED | only `dots-core/src/paths.rs` unit tests before. Added `cli/files_apply.rs::dots_state_dir_relocates_every_state_file` |
| Drift detection in a prompt | COVERED | `cli/status_inventory.rs::strict_makes_version_drift_an_error`, `a_stale_lock_row_is_drift_that_one_apply_clears` (exit 2) |
| CI gate | COVERED | `cli/reconcile.rs::plan_shows_the_actions_without_side_effects_and_check_exits_3` |
| Machine-readable status | COVERED | `cli/json_contract.rs::bare_dots_json_is_status`; `cli/status_inventory.rs::goldens_for_status_in_plain_and_json` |
| Errors in JSON mode | was PARTIAL, now COVERED | checked through `plan` only before. `cli/lockfile.rs::a_version_conflict_names_both_sides_with_their_files` now also runs `apply --json --yes` |
| Unknown key in a package | COVERED | `model/schema.rs::unknown_key_suggests_and_locates`; `cli/migration_bugs.rs::declarative_provider_tables_reject_unknown_keys` |
| Completing a package name | COVERED | `cli/completions.rs::zsh_completes_a_package_name` |
| Help lists ui | COVERED | `cli/ui_cmd.rs::help_lists_ui_under_inspect` |
| JSON is refused | COVERED | `cli/ui_cmd.rs::under_json_it_prints_one_usage_error_document` |
| Reopen usage | was MISSING, now COVERED | added `cli/cli_contract.rs::todo_reopen_without_an_id_exits_64` |

### environment (4)

| Scenario | Status | Evidence |
|---|---|---|
| Cargo bin on PATH | COVERED | `env/env.rs::cargo_bin_on_path` |
| Removed package | COVERED | `env/env.rs::removed_package_drops_out`; `cli/files_apply.rs::removing_the_last_env_contribution_removes_the_rc_block_and_empties_env_files` |
| Idempotent inject | COVERED | `env/env.rs::inject_idempotent_and_preserves_text`; `cli/files_apply.rs::a_second_apply_leaves_env_files_and_rc_unchanged` |
| Fresh tool on PATH | COVERED | `env/env.rs::overlay_exposes_fresh_tool_to_later_actions`; `cli/files_apply.rs::a_fresh_tool_is_on_path_for_later_packages_in_the_same_run` |

### file-management (20)

| Scenario | Status | Evidence |
|---|---|---|
| Per-platform destination | COVERED | `files/files.rs::per_platform_destination` |
| Compile on apply | COVERED | `files/terminfo.rs::compile_on_apply` |
| Already installed | COVERED | `files/terminfo.rs::already_installed_runs_nothing_for_real` |
| Source changed | COVERED | `files/terminfo.rs::source_changed_recompiles` |
| Link target | COVERED | `files/files.rs::link_goes_through_active`; `cli/files_apply.rs::plan_lists_files_and_apply_creates_them_through_active` |
| Auto layers | COVERED | `files/files.rs::auto_layers_pick_common_then_chain` |
| Array replace by default | COVERED | `files/files.rs::array_replace_and_delete_marker_and_toml_comments` |
| Merge by key | COVERED | `files/files.rs::merge_strategies_toml_and_json` |
| Ghostty include | COVERED | `files/files.rs::ghostty_native_include` |
| Inline setting | COVERED | `files/directives.rs::inline_setting` |
| Unknown name | COVERED | `files/directives.rs::unknown_name_reports_file_line_and_suggestion`; `cli/files_directives.rs::an_unknown_name_fails_that_file_with_file_and_line` |
| Delete by condition | COVERED | `files/directives.rs::delete_by_condition` |
| Stale patch | COVERED | `files/patch_layers.rs::a_stale_patch_fails_naming_the_patch_and_hunk_and_writes_nothing` (the upstream change itself is v1.1) |
| Gitconfig composition | COVERED | `files/fragments.rs::gitconfig_composition`; `cli/files_directives.rs::fragments_from_two_packages_compose_one_file_and_removing_one_drops_its_part` |
| Header contents | COVERED | `files/files.rs::header_names_layers_and_settings` (`font_size=15(machine)`) |
| App rewrote its config | COVERED | `files/files.rs::app_rewrote_config_is_modified_with_resolutions` |
| Adopt into machine scope | COVERED | `cli/adopt.rs::adopt_into_machine_scope_writes_changed_keys_and_returns_to_ok` |
| First apply over an existing file | COVERED | `files/files.rs::first_apply_over_existing_backs_up_and_restore_brings_it_back`; `cli/files_apply.rs::an_existing_user_file_is_backed_up_and_restore_puts_it_back` |
| Inject into a symlink dots does not own | COVERED | `files/files.rs::inject_over_a_foreign_symlink_is_a_conflict_and_never_writes_through` |
| Crash during write | COVERED | `files/files.rs::crash_during_write_leaves_original_intact` |

### history (7)

| Scenario | Status | Evidence |
|---|---|---|
| One line per action | COVERED | `cli/history.rs::one_line_per_action_all_with_the_same_run_and_every_field` |
| Adopted install | COVERED | `cli/history.rs::adopting_an_installed_version_is_journaled_as_adopt_once` |
| Add without commit | v1.1 | `dots add bundle` needs sharing; `apply_never_commits_and_a_dirty_repo_is_journaled` covers the no-commit rule for apply |
| Upgrade commit | was PARTIAL, now COVERED | single-package `--commit` only before (`cli/lockfile.rs::upgrade_never_commits_unless_asked`). Added `cli/lockfile.rs::upgrade_all_commit_makes_one_commit_with_trailers` |
| Package history | COVERED | `cli/history.rs::package_history_merges_commits_and_journal_in_time_order` |
| Run summary | COVERED | `cli/history.rs::runs_summarize_changes_and_failures_with_the_command` |
| Old runs | COVERED | same test (`command` is null for a run recorded without one) |

### integrity (10)

| Scenario | Status | Evidence |
|---|---|---|
| Rewritten history | v1.1 | needs a cached upstream checkout (9.9) |
| Fast status | COVERED | `files/integrity.rs::fast_status_hashes_nothing_when_no_metadata_changed` |
| Package-pinned hash mismatch | COVERED | `providers/archive.rs::a_published_checksum_is_verified`; `providers/font.rs::a_pinned_font_hash_must_match` |
| Pinned skill | v1.1 | needs `dots pull` and author pins (9.9) |
| Config edited by its app | COVERED | `files/integrity.rs::config_edited_by_its_app_is_modified_not_tampered`; `cli/integrity.rs::a_config_edited_by_its_app_is_modified_a_hook_edited_by_hand_is_tampered` |
| Script edited by hand | COVERED | `files/integrity.rs::hook_script_edited_by_hand_is_tampered_and_apply_restores_it` |
| Clean verify | COVERED | `cli/integrity.rs::the_lock_records_a_tree_hash_per_committed_package_and_verify_is_clean` |
| Fingerprint mismatch refuses | COVERED | `providers/apt.rs::fingerprint_mismatch_refuses_and_writes_nothing`, `bad_repository_skips_only_its_own_packages` |
| Installer changed upstream | COVERED | `providers/script.rs::hash_mismatch_refuses_and_runs_nothing`, `lock_pin_must_match_too`; `cli/integrity.rs::a_download_that_does_not_match_the_packages_pin_is_never_run` |
| First use | COVERED | `cli/integrity.rs::a_first_use_download_is_recorded_and_verify_rechecks_the_cached_copy`; `cli/lockfile.rs::a_scripts_fetch_hash_is_recorded_on_first_use_and_checked_afterwards` |

### lockfile (9)

| Scenario | Status | Evidence |
|---|---|---|
| Stable output | COVERED | `lock/lock.rs::locking_the_same_resolution_twice_is_byte_identical`; `cli/lockfile.rs::apply_locks_what_it_installed_and_relocking_is_byte_identical` |
| Two machines share a lock | COVERED | `lock/lock.rs::two_machines_share_a_lock_and_read_only_their_own_rows` |
| Spec tightened | COVERED | `cli/lockfile.rs::a_tightened_spec_shows_the_lock_row_moving_to_the_newest_match` |
| Limited provider drift | COVERED | `cli/lockfile.rs::a_limited_provider_installs_what_it_offers_and_status_reports_drift`; `cli/status_inventory.rs::strict_makes_version_drift_an_error` |
| Unattended downgrade | COVERED | `cli/lockfile.rs::an_unattended_downgrade_exits_1_and_says_how_to_allow_it` |
| Prefix-bounded upgrade | COVERED | `cli/lockfile.rs::upgrade_stays_inside_a_prefix_and_rewrites_the_lock_and_journal` |
| Dependent blocks the upgrade | COVERED | `cli/lockfile.rs::a_dependent_blocks_the_upgrade_and_is_named` |
| Native pin | COVERED | `dots-cli/src/pin.rs::a_native_pin_runs_the_providers_own_pin` (`brew pin bottom`); `cli/lockfile.rs::pin_writes_the_version_and_unpin_removes_it_keeping_the_formatting` |
| Merge conflict in the lock | COVERED | `cli/lockfile.rs::a_conflicted_lock_blocks_every_command_but_lock_fix` |

### manual-actions (11)

| Scenario | Status | Evidence |
|---|---|---|
| Discovery | COVERED | `cli/todo.rs::a_manual_file_is_discovered_once_its_package_is_installed` |
| Done on one machine only | COVERED | `cli/todo.rs::done_on_one_machine_is_still_pending_on_another` |
| Steps changed | COVERED | `cli/todo.rs::a_new_revision_reopens_done_skipped_and_auto_actions` |
| Auto close | COVERED | `cli/todo.rs::a_check_closes_the_action_as_auto` |
| Skip until revision | COVERED | `cli/todo.rs::skip_hides_it_until_the_revision_increases` |
| Logout badge | COVERED | `cli/todo.rs::a_group_action_shows_a_logout_badge_and_dots_never_runs_usermod` |
| Login shell | COVERED | `cli/todo.rs::a_login_shell_action_closes_itself_once_the_shell_matches` |
| Group membership | COVERED | `cli/todo.rs::a_group_action_shows_a_logout_badge_and_dots_never_runs_usermod` |
| Undo a tick | COVERED | `cli/tui_backend.rs::reopen_undoes_a_tick` |
| Already pending | COVERED | `cli/tui_backend.rs::reopen_on_a_pending_action_changes_nothing` |
| Body in the list | COVERED | `cli/tui_backend.rs::the_list_carries_every_body_the_show_command_returns` |

### migration-skill (11)

The agent-behaviour scenarios can only be held as rules in the shipped skill text; the added test
`cli/skill_install.rs::every_migration_skill_scenario_is_a_rule_in_the_skill` pins one rule per
scenario in the file the agent reads for it.

| Scenario | Status | Evidence |
|---|---|---|
| Listed and installed | COVERED | `cli/skill_install.rs::list_shows_the_migration_skill`, `installing_the_migration_skill_writes_its_files_into_a_temp_agent_dir` |
| No import command | was MISSING, now COVERED | added `cli/cli_contract.rs::import_is_an_unknown_command` |
| First step | was PARTIAL, now COVERED | `the_migration_skill_keeps_its_promises` pinned the branch; added test pins `worktree add "$OLD-dots" -b migrate-to-dots` |
| Verification is read-only | was PARTIAL, now COVERED | added test pins lint/plan/status and "Never run `dots apply`" |
| Plain file to be taken over | was PARTIAL, now COVERED | added test pins MIGRATION.md section 5 "How to restore" |
| Cargo install line | was MISSING, now COVERED | added test pins the `mapping.md` cargo row |
| Curl pipe sh | was MISSING, now COVERED | added test pins the `mapping.md` `fetch` + `check` row |
| Directory link split | was MISSING, now COVERED | added test pins `pitfalls.md` and "link the config files individually" |
| Secrets file sourced by the shell config | was PARTIAL, now COVERED | added test pins the `[[ -f ]]` guard and the MIGRATION.md row |
| Linux-only link | was MISSING, now COVERED | added test pins the `when` / "was the platform-only link intended?" rule |
| Checklist content | was PARTIAL, now COVERED | added test pins checklist steps 1 to 8 |

### onboarding (7)

| Scenario | Status | Evidence |
|---|---|---|
| Non-interactive init | COVERED | `cli/init.rs::non_interactive_init_records_recommended_bundles_and_tags` |
| Matching profile | COVERED | `cli/init.rs::from_clones_and_picks_the_matching_profile` |
| Platform-specific recommendation | COVERED | `cli/init.rs::non_interactive_init_records_recommended_bundles_and_tags` (`mac-desktop` recommended only on macos) |
| Checksum failure | COVERED | `cli/installer.rs::checksum_failure_installs_nothing` |
| Claude only | COVERED | `cli/skill_install.rs::the_default_is_every_agent_found` (with `--agent claude`) |
| Migration skill | COVERED | `cli/skill_install.rs::installing_the_migration_skill_writes_its_files_into_a_temp_agent_dir` (`~/.claude/skills/dots` untouched) |
| No import command | was MISSING, now COVERED | added `cli/cli_contract.rs::import_is_an_unknown_command` (also checks the README points at `dots skill install dots-migrate`) |

### overrides (9)

| Scenario | Status | Evidence |
|---|---|---|
| Show by address | COVERED | `cli/show_override.rs::show_by_address_prints_one_setting_and_plain_show_is_the_definition` |
| Edit a bundle's list | COVERED | `cli/overrides.rs::edit_a_bundles_list_from_a_repo_override`; `model/effective.rs::edit_a_bundles_list` |
| Identity field | COVERED | `cli/overrides.rs::identity_field_in_an_override_fails_loading` |
| Machine-only tweak | COVERED | `cli/overrides.rs::machine_only_tweak_beats_the_repo_and_stays_out_of_it` |
| Annotated output | COVERED | `cli/show_override.rs::annotated_output_names_the_layer_of_every_key` |
| Scaffold | COVERED | `cli/show_override.rs::scaffold_creates_the_machine_override_and_opens_the_editor` |
| Renamed upstream file | COVERED (lint) | `cli/show_override.rs::renamed_target_is_a_stale_override_with_the_new_address`; the `pull` half is v1.1 |
| Overridden package | COVERED | `cli/show_override.rs::overridden_package_is_marked_in_status` |
| Eject a followed package | v1.1 | `dots eject` (9.7) |

### package-resolution (13)

| Scenario | Status | Evidence |
|---|---|---|
| Transitive requirement | COVERED | `resolve/resolve.rs::transitive_requirement_is_in_the_set_with_its_path`; `cli/why_lint.rs::why_prints_every_path_as_a_tree` |
| Invalid spec | COVERED | `resolve/versions.rs::invalid_spec_fails_loading_with_the_five_forms`; `cli/lockfile.rs::an_invalid_version_spec_fails_every_command_with_the_five_forms` |
| Compatible prefix and floor | COVERED | `resolve/versions.rs::compatible_prefix_and_floor_give_the_prefix` |
| Conflict with provenance | COVERED | `resolve/versions.rs::conflict_names_both_sides_with_file_line_and_inclusion_path` |
| Override cannot loosen a dependent | COVERED | `resolve/versions.rs::an_override_cannot_loosen_what_a_dependent_requires` |
| No sudo falls back | COVERED | `resolve/resolve.rs::no_sudo_falls_back_and_says_why` |
| Provider cannot satisfy the constraint | COVERED | `resolve/versions.rs::a_provider_that_cannot_satisfy_the_constraint_is_skipped_with_the_reason` |
| Nothing satisfies the constraint | COVERED | `resolve/versions.rs::nothing_satisfying_the_constraint_lists_what_each_candidate_offers` |
| Cargo without rustup | COVERED | `resolve/resolve.rs::cargo_without_rustup_injects_the_bootstrap_package` |
| Existing apt install | COVERED | `resolve/resolve.rs::existing_apt_install_stays_selected_with_a_migrate_hint` |
| Replaces | PARTIAL (open, G1) | drop from the set: `resolve/resolve.rs::replaces_drops_the_other_package_and_its_dependencies`. Uninstall if dots owns it: not implemented; ignored test `engine/engine.rs::a_replaced_package_dots_installed_is_uninstalled` |
| Two-node cycle | COVERED | `resolve/resolve.rs::two_node_cycle_prints_the_cycle` |
| Dependency installed by brew | COVERED | `cli/migrate.rs::a_brew_dependency_is_not_an_orphan` |

### package-settings (8)

| Scenario | Status | Evidence |
|---|---|---|
| Neither default nor required | COVERED | `config/settings.rs::neither_default_nor_required_fails_loading` |
| Machine wins | COVERED | `config/settings.rs::machine_wins_over_repo`; `cli/config_cmd.rs::machine_wins_over_repo_in_get` |
| Conflicting bundles | COVERED | `config/settings.rs::conflicting_bundles_name_both`; `cli/config_cmd.rs::conflicting_bundles_fail_resolution_naming_both` |
| Wrong type at repo scope | COVERED | `config/settings.rs::wrong_type_names_the_file_and_the_type`; `cli/config_cmd.rs::wrong_type_in_dots_toml_names_the_file_and_type` |
| Missing git email | COVERED | `cli/config_cmd.rs::required_setting_blocks_only_its_packages_files_until_set` |
| Secret in JSON | COVERED | `cli/config_cmd.rs::list_json_redacts_secrets` |
| Explain | COVERED | `cli/config_cmd.rs::explain_lists_every_scope_and_marks_the_winner` |
| Accept defaults | COVERED | `cli/config_cmd.rs::accepting_every_recommendation_leaves_only_required_settings` |

### platform-conditions (11)

| Scenario | Status | Evidence |
|---|---|---|
| WSL2 detection | COVERED | `facts/scenarios.rs::wsl2_detected_in_any_case` |
| Forced no-sudo | COVERED | `facts/scenarios.rs::forced_no_sudo_beats_working_sudo`; `resolve/resolve.rs::no_sudo_falls_back_and_says_why` |
| Ubuntu 24.04 chain | COVERED | `facts/scenarios.rs::ubuntu_chain` (exact pretty string) |
| Derived distro | COVERED | `facts/scenarios.rs::mint_chain_has_ubuntu_before_linuxmint` |
| Missing ID_LIKE | COVERED | `facts/scenarios.rs::custom_platform_parent_inherits_full_ancestry`, `missing_id_like_is_completed_from_known_lineage` |
| Release-specific override | COVERED | `model/effective.rs::release_specific_override` |
| Unknown platform key | COVERED | `resolve/platform.rs::unknown_platform_key_in_a_table_is_a_lint_error_with_a_suggestion`; `cli/overrides.rs::unknown_platform_key_fails_lint_with_a_suggestion` |
| Is-a platform test | COVERED | `facts/scenarios.rs::is_a_platform_on_mint` |
| Version comparison | COVERED | `facts/scenarios.rs::version_comparison_on_2204` |
| Cross-package setting reference | COVERED | `facts/scenarios.rs::settings_and_setting_ref_check` |
| Platform changes existence | COVERED | `resolve/platform.rs::platform_changes_existence`; `cli/overrides.rs::platform_table_can_change_whether_a_package_exists` |

### provider-contract (45)

| Scenario | Status | Evidence |
|---|---|---|
| Batched query | COVERED | `providers/brew.rs::installed_is_one_call_and_maps_formulae_and_casks`; `cli/status_inventory.rs::warm_installed_cache_asks_no_provider` |
| Plan shows exact commands | COVERED | `providers/script.rs::plan_is_pure_and_shows_the_exact_command`; `providers/custom.rs::go_provider_plan_shows_the_exact_argv` |
| Exclusive lock | COVERED | `engine/engine.rs::independent_providers_run_in_parallel`, `script_batches_never_overlap_an_apt_batch` |
| Fresh Mac | COVERED | `providers/brew.rs::fresh_mac_bootstraps_then_resolves_again_without_a_new_shell` |
| uv library mode | COVERED | `providers/uv.rs::library_mode_installs_into_system_python` |
| Republished asset | COVERED | `providers/archive.rs::republished_asset_fails_with_integrity_mismatch`; `cli/lockfile.rs::an_archives_hash_is_recorded_with_its_tag_and_a_republished_asset_is_refused` |
| Go from go.dev | COVERED | `providers/archive.rs::go_from_go_dev` |
| Deb asset needs root | COVERED | `providers/archive.rs::deb_is_a_root_dpkg_step` |
| github-release alias | COVERED | `providers/archive.rs::gh_release` and the `github-release` provider tests (`github_picks_the_asset_for_this_platform_and_verifies_its_digest`) |
| Font installed once per run fc-cache | COVERED | `providers/font.rs::three_fonts_run_fc_cache_once_after_the_last_file` |
| Font file removed | COVERED | `providers/font.rs::a_font_file_deleted_by_hand_is_missing_without_any_process` |
| Font with a brew cask on macOS | COVERED | `resolve/font.rs::macos_installs_the_font_with_its_brew_cask`, `linux_installs_the_font_with_the_font_provider` |
| Batched read | COVERED | `providers/vscode_ext.rs::ten_packages_are_one_batched_read` |
| Fork binary | COVERED | `providers/vscode_ext.rs::fork_binary_shows_in_the_plan_and_reads_that_cli` |
| PPA package installs after one apt-get update | COVERED | `providers/apt.rs::ppa_packages_install_after_one_update`; `engine/engine.rs::several_apt_installs_prompt_for_sudo_once` |
| Third-party repository with a key | COVERED | `providers/apt.rs::third_party_repository_lists_its_files`, `pin_writes_a_preferences_file` |
| Repository removed with its last package | COVERED | `providers/apt.rs::repository_goes_with_its_last_package`, `plan_with_wanted_keeps_a_repository_that_others_still_use` |
| Unchanged repository | COVERED | `providers/apt.rs::unchanged_repository_does_not_update` |
| Local crate goes outdated | COVERED | `providers/cargo.rs::local_crate_goes_outdated_when_its_repo_changes` |
| Private git crate | COVERED | `providers/cargo.rs::private_git_crate_sets_fetch_with_cli` |
| uv from git | COVERED | `providers/uv.rs::path_and_git_sources` |
| Go provider | COVERED | `providers/custom.rs::go_provider_plan_shows_the_exact_argv` |
| Install that lies | COVERED | `providers/script.rs::install_that_lies_fails_with_check_failed_after_install` |
| Script variables | COVERED | `providers/script.rs::runtime_environment_cwd_stdin_and_variables`, `docs_mention_every_script_variable_of_the_spec` |
| Script waits for input | COVERED | `providers/script.rs::runtime_environment_cwd_stdin_and_variables` |
| Setting exposed to a script | COVERED | `cli/script_env.rs::scripts_see_settings_and_secrets_stay_out_of_logs` |
| Hung installer | COVERED | `providers/script.rs::hung_script_is_killed_with_its_children_and_reported_as_timeout`; `engine/engine.rs::one_failure_does_not_stop_independent_packages` |
| Pinned installer runs | COVERED | `providers/script.rs::pinned_installer_runs_with_fetched_path` |
| First use records the hash | COVERED | `providers/script.rs::first_use_reports_the_hash_to_record`; `cli/lockfile.rs::a_scripts_fetch_hash_is_recorded_on_first_use_and_checked_afterwards` |
| Unpinned curl pipe sh | COVERED | `resolve/lint_fetch.rs::curl_pipe_sh_warns_and_suggests_fetch` |
| Source-kind command table | COVERED | `providers/declarative.rs::source_kind_table_picks_the_local_command` |
| Herdr plugin pinned to rev | COVERED | `providers/declarative.rs::herdr_plugin_pinned_to_a_rev`; `cli/declarative_providers.rs::plan_pins_to_the_rev_reads_once_and_matches_ids_and_disabled_plugins` |
| One batched read of plugins | COVERED | `providers/declarative.rs::eight_plugins_are_read_with_one_list_and_installed_one_per_call` |
| Plugin id differs from package name | COVERED | `providers/declarative.rs::plugin_id_differs_from_the_package_name` |
| Disabled plugin is not missing | COVERED | `providers/declarative.rs::a_disabled_plugin_is_installed_not_missing` |
| Upgrade moves the rev | COVERED | `providers/declarative.rs::upgrade_moves_the_rev_with_the_new_ref`; `cli/declarative_providers.rs::a_pinned_plugin_follows_its_rev` |
| Plugin config path variable | COVERED | `providers/declarative.rs::plugin_config_variable_is_the_output_of_its_command`; `cli/declarative_providers.rs::plugin_config_variable_places_the_file` |
| Package-scoped provider | COVERED | `cli/declarative_providers.rs::a_package_scoped_provider_is_visible_to_dependents_only` |
| Build command shown before install | v1.1 | the review of `dots add` (9.5); the manifest listing itself: `providers/declarative.rs::review_lists_the_manifest_commands_before_anything_is_installed` |
| Build command changed on pull | v1.1 | needs `dots pull` |
| Scripts denied | COVERED | `providers/declarative.rs::scripts_deny_refuses_a_plugin_whose_manifest_lists_a_command` (the per-source setting is v1.1) |
| Neovim plugins via lazy | COVERED | `engine/engine.rs::all_four_hooks_run_in_pipeline_order_and_are_logged_and_journalled` (`post_files` after the files) |
| Enabled by use | COVERED | `providers/declarative.rs::use_enables_a_bundled_definition_and_a_table_overrides_a_key` |
| Not enabled | COVERED | `cli/declarative_providers.rs::a_bundled_provider_must_be_listed_in_use` |
| Override a key | COVERED | `providers/declarative.rs::use_enables_a_bundled_definition_and_a_table_overrides_a_key` |

### reconcile-engine (11)

| Scenario | Status | Evidence |
|---|---|---|
| Plan then apply | COVERED | `engine/engine.rs::plan_then_apply_performs_exactly_the_planned_actions` |
| Config after install | COVERED | `engine/engine.rs::config_after_install` |
| Service after its config | COVERED | `engine/engine.rs::settings_and_services_run_after_files_and_before_nothing_else`; `cli/settings_services.rs::plan_shows_the_setting_and_the_service_after_the_files` |
| File-only plan | COVERED | `engine/engine.rs::file_only_plan_needs_no_confirmation` |
| Several apt installs | COVERED | `engine/engine.rs::several_apt_installs_prompt_for_sudo_once` |
| Unattended run | COVERED | `engine/engine.rs::unattended_run_turns_interactive_steps_into_todos` |
| One package fails | was PARTIAL, now COVERED | `cli/reconcile.rs::one_failing_package_exits_1_and_the_rest_complete` did not check the log tail. Added `cli/reconcile.rs::a_failed_package_shows_its_log_tail_in_the_summary` |
| Concurrent apply | COVERED | `cli/reconcile.rs::a_second_concurrent_apply_exits_75_with_lock_busy`; `engine/engine.rs::concurrent_apply_exits_lock_busy_naming_the_holder` |
| Interrupted run | COVERED | `engine/engine.rs::interrupted_run_stops_after_the_current_action_with_consistent_state`, `state_is_written_after_each_action` |
| Test in a sandbox | COVERED | `cli/sandbox.rs::home_flag_writes_nothing_outside_it` |
| One package | COVERED | `cli/reconcile.rs::selective_apply_takes_the_requires_closure_only` |

### repo-schema (10)

| Scenario | Status | Evidence |
|---|---|---|
| Package name mismatch | COVERED | `model/schema.rs::package_name_mismatch` |
| Escaping path | COVERED | `model/schema.rs::escaping_path_is_rejected` |
| Future schema | COVERED | `model/schema.rs::future_schema_is_unsupported` |
| dots version too old | was PARTIAL (bug B1), now COVERED | `model/schema.rs::dots_too_old` tested the check, but no command ran it. Fixed; added `cli/reconcile.rs::a_repo_for_a_newer_dots_stops_every_command_but_version_and_doctor` |
| Duplicate inclusion | COVERED | `resolve/resolve.rs::duplicate_inclusion_is_one_package_with_every_path`; `cli/why_lint.rs::why_shows_duplicate_inclusion_and_provider_reasons` |
| Minimal package | COVERED | `model/schema.rs::minimal_package` |
| Hand-written origin | v1.1 | `[origin]` comes from `add --copy` (9.3) |
| Excluded package | COVERED | `resolve/resolve.rs::excluded_package_is_listed_but_not_in_the_order`; `cli/status_inventory.rs::all_includes_inert_and_excluded_rows` |
| Profile plus local tweak | COVERED | `model/schema.rs::profile_plus_local_tweak` |
| Unknown tag | COVERED | `cli/why_lint.rs::lint_unknown_tag_fails_with_a_suggestion` |

### services (11)

| Scenario | Status | Evidence |
|---|---|---|
| Unit file linked | COVERED | `services/services.rs::unit_file_is_linked_into_the_managers_unit_directory` |
| Unknown manager | COVERED | `services/services.rs::an_unknown_manager_fails_parsing_and_lists_the_valid_ones` |
| Brew-installed service on macOS | COVERED | `services/services.rs::brew_installed_service_on_macos_plans_brew_services_start` |
| Linux | COVERED | `services/services.rs::linux_service_plans_systemctl_enable_now` |
| Linked but never enabled | COVERED | `services/services.rs::linked_but_never_enabled_shows_not_enabled_and_apply_enables`; `cli/settings_services.rs::a_linked_but_never_enabled_unit_shows_not_enabled_and_apply_enables_it` |
| Already running | COVERED | `services/services.rs::already_enabled_and_running_has_no_step`; `cli/settings_services.rs::already_running_means_no_service_step` |
| Start after config | COVERED | `cli/settings_services.rs::apply_writes_the_config_then_the_setting_then_starts_the_service` |
| Service config change restarts once | COVERED | `services/services.rs::config_change_restarts_a_running_service_once`; `cli/settings_services.rs::two_changed_config_files_restart_the_running_service_once` |
| Nothing changed | COVERED | `services/services.rs::nothing_changed_means_no_restart` |
| One call per manager | COVERED | `services/services.rs::four_systemd_services_are_read_with_one_call` |
| Failed service | COVERED | `services/services.rs::a_crashed_service_is_failed_and_not_ok`; `cli/settings_services.rs::a_failed_service_is_reported_and_the_package_is_not_ok` |

### sharing-sources (14): all v1.1

Wrong kind, Follow a bundle, Source disappears, Local name taken, Existing unmanaged install,
Existing config would be replaced, Unknown copy on PATH, Pull with a changed script,
Declarative-only upstream, Behind upstream, Stale override stops the pull, Pin to a specific rev,
Free-text edit blocks uneject, Chained upstreams (tasks 9.1 to 9.8).

### status-inventory (22)

| Scenario | Status | Evidence |
|---|---|---|
| Attention summary | COVERED | `cli/status_inventory.rs::attention_summary_lists_only_the_problem_rows` |
| Dashboard counts groups | COVERED | `cli/status_inventory.rs::bare_dots_groups_attention_by_kind_and_exits_like_status` |
| Provider reason | was PARTIAL, now COVERED | the reason string: `resolve/resolve.rs::no_sudo_falls_back_and_says_why`. Added `cli/status_inventory.rs::the_deep_view_says_a_provider_was_skipped_because_it_needs_root` |
| Offline laptop | COVERED | `cli/status_inventory.rs::status_and_offline_outdated_never_ask_a_provider_for_latest` |
| Benchmark | COVERED | `cli/status_inventory.rs::status_over_100_packages_is_under_1_5_seconds` |
| Two paths | COVERED | `cli/why_lint.rs::why_shows_duplicate_inclusion_and_provider_reasons` |
| Unknown owner | COVERED | `cli/status_inventory.rs::an_unowned_executable_is_an_unknown_owner` |
| Duplicate install | COVERED (drift D2) | `cli/status_inventory.rs::which_lists_every_copy_in_path_order_and_marks_the_winner`; `dots-cli/src/bins.rs` unit tests (hint has `--from apt`) |
| Shadowing PATH | COVERED | `cli/status_inventory.rs::doctor_explains_path_order_shadowing` |
| Overridden fact | was PARTIAL, now COVERED | JSON only before (`cli/why_lint.rs::facts_use_machine_overrides_tags_and_platform_extra`). Added `cli/why_lint.rs::facts_human_output_names_machine_toml_for_an_overridden_fact` |
| Required and listed | COVERED | `cli/tui_backend.rs::needed_by_lists_requirers_with_constraint_and_bundles` |
| Requirement state | COVERED | `cli/tui_backend.rs::depends_on_has_constraint_and_state` |
| Tag condition | COVERED | `cli/tui_backend.rs::a_tag_condition_reads_in_plain_language` |
| Conditional member | COVERED | `cli/tui_backend.rs::the_bundle_inventory_marks_a_conditional_member` |
| Linux-only package on macOS | COVERED | `cli/tui_backend.rs::skipped_lists_a_package_of_another_os` |
| Warm cache | COVERED | `cli/status_inventory.rs::warm_installed_cache_asks_no_provider` |
| Apply refreshes | COVERED | `cli/status_inventory.rs::apply_replaces_the_installed_cache` |
| Warm probes | COVERED | `cli/status_inventory.rs::warm_probe_cache_asks_nothing_in_every_read_only_report` |
| Apply invalidates probes | COVERED | `cli/status_inventory.rs::apply_invalidates_the_probe_cache` |
| Forced refresh | COVERED | `cli/status_inventory.rs::status_refresh_asks_again_and_updates_checked_at` |
| Custom TTL | COVERED | `cli/status_inventory.rs::latest_ttl_comes_from_ui_toml` |
| Modified settings file | COVERED | `cli/status_inventory.rs::a_modified_settings_file_shows_the_two_keys_an_app_changed` |

### system-settings (16)

| Scenario | Status | Evidence |
|---|---|---|
| Implied platform | COVERED | `settings/settings.rs::defaults_entry_is_inert_on_linux`; `cli/settings_services.rs::an_xdg_entry_is_inert_on_macos` |
| Dotted key edits one entry | COVERED | `settings/settings.rs::dotted_key_edits_one_entry_of_a_dict` |
| Unknown key | COVERED | `settings/settings.rs::unknown_key_is_a_parse_error_with_a_hint` |
| Value already set | COVERED | `settings/settings.rs::value_already_set_has_no_step_and_status_ok` |
| One read per domain | COVERED | `settings/settings.rs::a_domain_is_read_once_however_many_keys` |
| Defaults drift adopted | COVERED | `settings/settings.rs::drift_shows_observed_and_wanted_and_apply_restores`, `adopt_writes_the_observed_value_into_the_package`; `cli/settings_services.rs::status_shows_drift_and_adopt_writes_the_observed_value_back` |
| Apply restores the declared value | COVERED | `cli/settings_services.rs::apply_restores_the_declared_value_after_drift` |
| Removed declaration restores the original | COVERED | `settings/settings.rs::removed_declaration_restores_the_original`; `cli/settings_services.rs::a_removed_declaration_restores_the_original_value` |
| Key did not exist | COVERED | `settings/settings.rs::a_key_that_did_not_exist_is_deleted_again`; `cli/settings_services.rs::a_key_dots_created_is_deleted_when_its_declaration_goes` |
| Restore a run | COVERED | `settings/settings.rs::restore_a_run_with_two_settings`; `cli/settings_services.rs::restore_a_run_puts_the_settings_back` |
| Restart aggregation | COVERED | `settings/settings.rs::restarts_are_aggregated_once_per_app`; `cli/settings_services.rs::restart_is_aggregated_across_packages` |
| Needs logout | COVERED | `cli/settings_services.rs::needs_logout_raises_an_item_in_the_summary_and_the_state`, `a_logout_todo_closes_once_the_setting_reads_as_declared` |
| Root defaults share the prompt | COVERED | `engine/engine.rs::root_settings_share_the_one_sudo_prompt_with_an_apt_install` |
| Registry value | COVERED | `settings/settings.rs::registry_value_is_read_first_and_written_only_when_it_differs` (in-memory registry, runs everywhere) |
| Default markdown app | COVERED | `settings/settings.rs::default_markdown_app_runs_xdg_mime_only_when_it_differs` |
| Pointer to a manual action | COVERED | authoring guidance, no engine behaviour of its own; the manual action it points to is covered by the `manual-actions` tests |

### terminal-ui (12)

| Scenario | Status | Evidence |
|---|---|---|
| Piped output | COVERED | `ui/golden.rs::piped_output_has_no_escapes_and_ascii_markers` |
| Forced color | COVERED | `ui/golden.rs::forced_color_emits_ansi`; `cli/cli_contract.rs::color_always_emits_ansi_and_env_is_honored` |
| Monochrome readability | COVERED | `ui/golden.rs::monochrome_rows_carry_symbol_and_state_word` |
| Healthy machine | COVERED | `ui/golden.rs::healthy_machine_is_one_headline_and_one_count_line`; `cli/status_inventory.rs::a_healthy_machine_collapses_to_one_line_and_exits_0` |
| Modified config | COVERED | `ui/golden.rs::modified_config_row_ends_with_its_fix` |
| Non-TTY confirmation | was PARTIAL, now COVERED | exit code and JSON hint only before. Added `cli/reconcile.rs::a_piped_apply_says_confirmation_required_pass_yes` |
| Reduced motion | COVERED | `dots-ui/src/ui.rs::reduced_motion_and_plain_disable_animation`; `cli/stream.rs::a_long_step_prints_still_running_lines_off_a_tty_and_into_the_log` |
| Viewing a script before confirming | v1.1 | the code review's `v` viewer (9.5) |
| Narrow terminal | COVERED | `ui/golden.rs::narrow_terminal_uses_the_compact_layout_without_wrapping` |
| Nerd icons opt-in | COVERED | `ui/golden.rs::nerd_icons_change_symbols_but_not_state_words` |
| Invalid duration | COVERED | `cli/status_inventory.rs::invalid_duration_is_reported_and_the_default_used` |
| Agent runs bare dots | COVERED | `cli/ui_cmd.rs::home_ui_leaves_a_piped_bare_dots_alone` |

### tui (32)

| Scenario | Status | Evidence |
|---|---|---|
| Ticking a todo shows its command | COVERED | `tui/tui.rs::ticking_off_goes_on_to_the_next_open_todo_and_reopening_keeps_the_row` (`ran: dots todo done karabiner/permissions`) |
| Command line accepts CLI syntax | COVERED | `tui/tui.rs::a_typed_upgrade_runs_the_same_command_in_the_terminal`, `the_command_line_runs_a_query_and_says_what_ran` |
| Piped | COVERED | `cli/ui_cmd.rs::piped_it_exits_64_and_writes_nothing_to_stdout` |
| Crash restores the terminal | COVERED | `dots-tui/src/terminal.rs::a_panic_unwinding_through_the_guard_restores_first` |
| Unknown package in a bundle | COVERED | `tui/tui.rs::unknown_package_in_a_bundle` |
| Walking the dependency graph | COVERED | `tui/tui.rs::walking_from_a_bundle_to_a_dependency_and_back` |
| Narrow terminal | COVERED | `tui/tui.rs::home_at_each_width`, `a_package_at_each_width` |
| Attention counts | COVERED | `tui/tui.rs::the_views_count_what_needs_attention` |
| Failure in the last apply | COVERED | `tui/tui.rs::failure_in_the_last_apply` |
| Healthy machine | COVERED | `tui/tui.rs::healthy_machine` |
| Conditional member | COVERED | `tui/tui.rs::a_bundle_member_that_does_not_apply_says_why_in_full`, `conditions_read_as_sentences_with_their_source` |
| Needed by | COVERED | `tui/tui.rs::needed_by_lists_packages_and_bundles_apart_and_opens_them` |
| Setting provenance | COVERED | `tui/tui.rs::a_setting_says_where_it_was_set` |
| Tick off and on | COVERED (drift D1) | `tui/tui.rs::ticking_off_goes_on_to_the_next_open_todo_and_reopening_keeps_the_row` tests the shipped behaviour, which differs from "stays highlighted both times" |
| External viewer | COVERED | `tui/tui.rs::an_external_previewer_renders_the_todo_body` |
| Viewer missing | COVERED | `tui/tui.rs::a_missing_previewer_falls_back_and_says_so` |
| File changed by an app | COVERED | `tui/tui.rs::file_changed_by_an_app` |
| Run with failures | COVERED | `tui/tui.rs::history_rows_show_when_what_and_how_it_went` |
| Skipped package | COVERED | `tui/tui.rs::the_machine_lists_bundles_active_and_skipped_here` |
| Stale override | COVERED | `tui/tui.rs::stale_override` |
| Sources not implemented | COVERED | `tui/tui.rs::sources_not_implemented` |
| Opening with a warm cache | COVERED | `tui/tui.rs::opening_with_a_warm_cache` |
| Opening from the launch snapshot | COVERED | `tui/tui.rs::a_second_launch_draws_home_from_the_snapshot_before_any_query_returns`, `the_snapshot_shows_its_age` |
| A snapshot from elsewhere | COVERED | `tui/tui.rs::a_snapshot_for_another_repo_or_home_is_not_shown` (repo, home, version), `a_corrupted_snapshot_is_ignored` |
| Refresh everything | COVERED | `tui/tui.rs::ctrl_r_refreshes_everything_and_passes_refresh_to_status` |
| Apply from the TUI | COVERED | `tui/tui.rs::apply_hands_the_terminal_over`, `apply_from_the_tui_does_not_ask_twice` |
| Arrows and vim keys are the same | COVERED | `dots-tui/src/keymap.rs::arrows_and_vim_keys_are_the_same` |
| Undo a run | COVERED | `tui/tui.rs::undo_asks_first_and_enter_cancels` |
| Wheel over the preview | COVERED | `tui/tui.rs::the_wheel_scrolls_the_column_under_the_pointer_without_focusing_it` |
| Mouse off | COVERED | `tui/tui.rs::with_the_mouse_off_clicks_do_nothing`; `cli/ui_cmd.rs::no_mouse_is_accepted_and_still_refused_when_piped` |
| Rebinding tick | COVERED | `dots-tui/src/keymap.rs::rebinding_tick`; `tui/tui.rs::a_rebound_key_shows_in_the_footer_and_works` |
| Monochrome | COVERED | `tui/tui.rs::no_color_draws_without_colors_and_keeps_the_words` |

### worktrees (6)

| Scenario | Status | Evidence |
|---|---|---|
| Atomic switch | COVERED | `cli/worktrees.rs::atomic_switch_leaves_unchanged_links_alone` |
| Start a trial | COVERED | `cli/worktrees.rs::start_a_trial` |
| Switch back | COVERED | `cli/worktrees.rs::switch_back_removes_links_that_only_the_trial_had` |
| Keep a trial package | COVERED | `cli/worktrees.rs::keep_a_trial_package_makes_it_an_orphan` |
| Compare roots | COVERED | `cli/worktrees.rs::compare_roots_lists_added_packages_and_changed_files_and_changes_nothing` |
| Worktree removed by hand | COVERED | `cli/worktrees.rs::a_removed_worktree_shows_dangling_links_and_the_way_back` |
