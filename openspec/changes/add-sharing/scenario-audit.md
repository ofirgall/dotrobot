# v1.1 sharing scenario audit (task 3.1: "verify every scenario marked v1.1")

Audited 2026-12-03 against the 14 scenarios of `specs/sharing-sources/spec.md` and the 9 scenarios
the v1 audit (`openspec/changes/archive/2026-12-01-implement-dots-v1/scenario-audit.md`) deferred
to v1.1. Every test is a CLI or crate test with `--home` sandboxes and local git fixtures
(`dots-testkit::GitRepo`); no network.

## Summary

| | Count |
|---|---|
| Scenarios audited | 23 (14 in `sharing-sources`, 9 deferred by the v1 audit) |
| COVERED by tests written with tasks 1.1 to 2.4 | 21 |
| MISSING before the audit, test added (now COVERED) | 1 (Add without commit) |
| MISSING before the audit, test and fix added, PARTIAL (see N1) | 1 (Hand-written origin) |
| Not satisfiable as written | 0 |
| Bugs found | 2 (B1 lint never reported `origin-modified`; B2 the TUI called a stale source "up to date") |

### Bugs found and fixed

- **B1 `origin-modified` was registered but nothing reported it.** `dots lint` accepted any
  `[origin]` table, even `rev = "main"` or a missing `tree`. `dots-resolve` lint now reports
  `origin-modified` (naming `pkg:<name>` or `bundle:<name>` and the file) for an `[origin]` that is
  incomplete or whose `rev` or `tree` is not a git object id.
- **B2 TUI Sources panel hid a stale source.** Real `sources --json` reports `state: "stale"`
  (the fetch failed, the numbers come from the copy cached earlier) with `behind: 0`, and the
  panel rendered it as "up to date". It now says "cached only" (and "cached" after a behind count).
  Found by feeding the panel real command output (below).

### Notes on scenarios that are only partly satisfiable

- **N1 Hand-written origin.** The spec says an edited `[origin]` is an identity field and lint
  reports `origin-modified`. dots keeps no second record of what it wrote (a copy has no lock row,
  by design D3), so a well-formed edit that stays self-consistent (a different but valid hex `rev`)
  cannot be told from a pull. What lint detects is an origin that dots could not have written:
  missing keys, an empty `repo` or `path`, a `rev` or `tree` that is not hex. If an exact check is
  wanted, a follow-up would store a hash of `[origin]` in the lock when a copy is made or pulled.
- **N2 Pinned skill** is tested with a plain linked file rather than `skill/SKILL.md`: the pin
  mechanism (`[integrity]` in an override, checked by `pull`) is the same for every file of a
  package, skill or not.
- **N3 Build command shown before install** is verified at the review layer
  (`dots-review`), which `add` uses as is, plus the provider's manifest listing. There is no
  `dots add` test with a real herdr plugin because that needs the herdr binary; the review test uses
  the provider definition with a fake manifest reader.

## sharing-sources (14)

| Scenario | Status | Evidence |
|---|---|---|
| Wrong kind | COVERED | `cli/add.rs::wrong_kind` |
| Follow a bundle | COVERED | `cli/add.rs::follow_a_bundle` |
| Source disappears | COVERED | `cli/add.rs::source_disappears` (status and apply unaffected); `cli/pull.rs::source_disappears_pull_reports_it_unreachable` (pull says unreachable) |
| Local name taken | COVERED | `cli/add.rs::local_name_taken` |
| Existing unmanaged install | COVERED | `cli/add_preview.rs::existing_unmanaged_install_is_adopted_and_nothing_is_reinstalled` |
| Existing config would be replaced | COVERED | `cli/add_preview.rs::existing_config_that_differs_is_replaced_with_a_diff_and_a_backup` |
| Unknown copy on PATH | COVERED | `cli/add_preview.rs::unknown_copy_of_a_binary_on_path_is_a_shadow_and_exclude_persists` |
| Pull with a changed script | COVERED | `cli/pull.rs::pull_with_a_changed_script_shows_its_diff_and_needs_confirmation`, `only_code_changed_since_the_record_is_shown` |
| Declarative-only upstream | COVERED | `cli/add.rs::scripts_deny_blocks_a_script_package` (not installed, `why` and `status` show `blocked-by-policy`); `cli/pull.rs::scripts_deny_applies_to_a_pulled_script` |
| Behind upstream | COVERED | `cli/pull.rs::behind_upstream` (behind and changed counts, human line); the TUI renders the real output: `tui/tui.rs::sources_panel_and_home_line_render_the_real_command_output` |
| Stale override stops the pull | COVERED | `cli/pull.rs::stale_override_stops_the_pull` (lock unchanged, error names the override and the new address) |
| Pin to a specific rev | COVERED | `cli/pull.rs::pin_to_a_specific_rev_even_an_older_one` |
| Free-text edit blocks uneject | COVERED | `cli/eject.rs::uneject_with_a_hand_edited_linked_file_refuses_and_shows_the_edit` |
| Chained upstreams | COVERED | `cli/add.rs::chained_upstreams`; cycles: `upstreams_that_follow_each_other_are_an_error` |

## Deferred by the v1 audit (9)

| Scenario (capability) | Status | Evidence |
|---|---|---|
| Patch goes stale on pull (agent-skill-packages) | COVERED | `cli/patch_layers.rs::a_patch_that_goes_stale_on_pull_stops_it_and_changes_nothing`; `cli/pull.rs::a_patch_that_goes_stale_on_pull_stops_it` |
| Add without commit (history) | was MISSING, now COVERED | added `cli/add.rs::add_without_commit_modifies_the_files_and_commits_nothing` (HEAD unchanged, `dots.toml` and `dots.lock` dirty); with `--commit`: `add_commit_makes_one_commit_with_trailers` |
| Rewritten history (integrity) | COVERED | `cli/source_integrity.rs::a_changed_checkout_is_an_integrity_mismatch_naming_the_item_and_both_hashes`, `rewritten_history_in_the_lock_is_detected`, `a_force_pushed_upstream_warns_on_pull_and_the_pinned_content_still_verifies` |
| Pinned skill (integrity) | COVERED (N2) | `cli/source_integrity.rs::an_override_pin_holds_until_a_pull_changes_the_file` (pull refuses with `integrity-mismatch`, lock unchanged, updating the pin lets it through) |
| Eject a followed package (overrides) | COVERED | `cli/eject.rs::eject_a_followed_package_folds_the_override_and_keeps_the_files` |
| Build command shown before install (provider-contract) | COVERED (N3) | `review/review.rs::plugin_build_commands_are_listed_and_the_provider_definition_too`; `providers/declarative.rs::review_lists_the_manifest_commands_before_anything_is_installed` |
| Build command changed on pull (provider-contract) | COVERED | `cli/pull.rs::build_command_changed_on_pull` |
| Hand-written origin (repo-schema) | was MISSING, now PARTIAL (B1, N1) | added `cli/add.rs::a_hand_written_origin_is_reported_by_lint` (a dots-written origin lints clean; `rev = "main"` is `origin-modified`) |
| Viewing a script before confirming (terminal-ui) | COVERED | `review/review.rs::v_opens_the_script_in_the_pager_and_the_prompt_returns` |

## TUI against real `sources --json`

`cli/pull.rs::sources_json_matches_the_fixture_the_tui_is_tested_against` builds a sandbox (a
followed local source 14 commits behind with a stale override, a copy whose source moved, and a
followed source that was deleted after being cached), runs the real `dots sources --refresh
--json`, normalizes paths, commit ids and times, and compares the result with
`crates/dots-tui/tests/fixtures/sources-real.json` (`DOTS_UPDATE_GOLDEN=1` rewrites it), so the
fixture cannot drift from the command. `dots-tui/tests/tui.rs::sources_panel_and_home_line_render_the_real_command_output`
feeds that fixture to the TUI and snapshots Home (`home-real-sources-160`), the Sources panel
(`sources-real-120`) and a source's detail (`source-real-detail-120`). It checks the Home line
`friend  14 commits behind · 1 changed · pull would stop` under "Bundle updates  1" (sources with
nothing new are not listed), the Sources list, "source moved" for the copy, the stale-override
blocker, and (after B2) "cached only" for the stale source.
