# Traceability matrix

From requirement (ID in [development-program.md](development-program.md), source in the
specification) to code, to tests and to recorded evidence. Only requirements with code
are listed; all others are *Planned* in the program. Test names are Rust test functions
unless stated otherwise; `web:` marks vitest files in `apps/web/src/lib`.

Recorded evidence runs:

- **L1** local, Arch Linux, 2026-12-17: `IMGSTOW_REQUIRE_MEDIA_TOOLS=1 cargo test --workspace`
  (86 tests), `npm run check`, `npm run lint`, `npm test` (26), `npm run build`.
- **CI** GitHub Actions `ci` workflow on branch `claude/tender-edison-v2xcwc`: Arch Linux
  with media tools (all tests, clippy, fmt, desktop build), macOS 15 and Windows 2025
  (tests without media tools), web checks, cargo-deny. Results are in the run history;
  first fully green run: 50164689349 (2026-12-17).
- **E1** browser E2E, headless Chromium 159 over CDP against `imgstow-server` with 46 and
  68 synthetic files (sign-in, grid, details, dark mode, de-CH, folder tree, breadcrumb,
  include-subfolders, empty states; no CSP violations or exceptions), 2026-12-17.
- **D1** desktop, Arch Linux, WebKitGTK 2.54.5: window starts, signs in by itself, native
  folder dialog works (confirmed by the user), real folders scanned, 2026-12-17.

| ID | Code | Tests | Evidence | Status |
| --- | --- | --- | --- | --- |
| DEP-01 | `apps/desktop/src/main.rs`, `apps/server/src/lib.rs` | — (manual) | D1 | In Progress |
| DEP-02 | `apps/server/src/main.rs`, `lib.rs` | `headless_server_runs_the_media_slice`, `non_loopback_bind_is_refused` (`apps/server/tests/smoke.rs`) | L1, CI | In Progress |
| DEP-04 | `apps/web`, `crates/api/src/web.rs` | `web_ui_paths_never_fall_through_to_the_api_or_the_file_system` | E1 | In Progress |
| ARC-01 | `apps/server/src/lib.rs` (`build_app`, `start`) used by `apps/desktop` | smoke test + D1 | L1, D1 | Verified |
| ARC-02, ARC-03 | crate layout, `crates/application/src/ports.rs` | — (structure, review) | ADR 0001 | Implemented |
| ARC-06 | `crates/application/src/thumbnails.rs` (semaphore), `scan.rs` (bounded `JoinSet`, cancel) | `cancellation_stops_the_walk`, `job_lifecycle_counts_issues_and_recovers_stale_jobs`, `concurrent_scan_reports_every_case_collision` | L1, CI | In Progress |
| CAT-01 | `crates/application/src/model.rs`, `migrations/sqlite/*` | `reopening_applies_migrations_once_and_db_is_consistent` | L1, CI | In Progress |
| CAT-02 | `crates/domain/src/path.rs`, `ids.rs`, `crates/storage/src/lib.rs` | domain unit tests (`path.rs`), `local_file_is_confined_to_the_root`, `sha256_streams_the_original`, `known_locations_roundtrip_exact_mtime_and_detect_collisions` | L1, CI (Unix) | Verified (Unix) |
| CAT-03 | `crates/application/src/scan.rs` | `deleted_and_changed_files_are_reconciled_without_losing_identity`, `an_empty_walk_never_marks_everything_missing`, `an_unreachable_folder_fails_the_scan_and_changes_nothing`, `unseen_locations_become_missing_and_are_never_deleted`, `external_change_keeps_identity_and_replaces_metadata` | L1, CI | Verified |
| CAT-04 | `migrations/sqlite/0001_init.sql`, `0002_folders_and_metadata_version.sql` | `parent_path_backfill_expression`, `derivatives_upsert_and_constraints_hold` | L1, CI | Implemented |
| CAT-06 | `crates/catalog/src/repo.rs` (`update_assets`), `crates/catalog/src/albums.rs` (`update`, `delete`), `crates/application/src/service.rs`, `apps/web/src/lib/state.svelte.ts` (`apply`, `conflict`), `ChangeDialogs.svelte` | `batch_changes_use_revisions_and_maintain_tags`, `media_slice_over_http` (stale revision → conflict, not applied); browser check (second window changes a medium, the stale change is reported and applied only after "Apply anyway"; stale album rename → conflict message, current state loaded), `albums_nest_in_folders_and_change_only_with_the_current_revision`, `smart_albums_change_only_with_the_current_revision` | L1, CI, E1 | In Progress |
| CAT-07 | `crates/catalog/src/fsguard.rs`, `lib.rs` (`lock_data_dir`, `backup_to`, `integrity_check`), `apps/server/src/lib.rs` (`prepare_data_dir`) | `fsguard` unit tests (incl. `unc_paths_are_recognised`), `a_data_directory_is_used_by_one_catalog_at_a_time`, `a_second_server_on_the_same_data_directory_is_refused`, `a_new_data_directory_is_private_to_the_user`, `backup_is_a_consistent_openable_copy` | L1, CI | In Progress |
| LIB-01.1 | `crates/application/src/service.rs` (`add_referenced_folder`), `crates/storage` | `scan_is_idempotent_and_never_touches_originals`, `folder_to_timeline_with_real_metadata_and_thumbnails` | L1, CI | Verified |
| LIB-01.3 | `crates/storage/src/lib.rs` (availability) | `availability_follows_the_folder_and_detects_a_swapped_root`, `an_unreachable_folder_fails_the_scan_and_changes_nothing` | L1, CI | In Progress |
| LIB-01.4 | `scan.rs`, `crates/api/src/routes.rs` (scans, jobs, issues), `apps/web/src/components/StatusBar.svelte`, `IssuesDialog.svelte` | `scan_is_idempotent_and_never_touches_originals`, `unrepresentable_names_warn_but_do_not_block_reconciliation`, `media_slice_over_http` | L1, CI, E1 | In Progress |
| LIB-02.1 | `crates/domain/src/time.rs`, `crates/metadata`, `crates/application/src/localtime.rs` | `time.rs` unit tests, `exif_fallbacks_and_invalid_values`, `outdated_metadata_is_read_again_without_counting_as_a_change`, `localtime` unit test | L1, CI | In Progress |
| LIB-02.2 | `crates/catalog/src/repo.rs` (folder filter, `folder_counts`), `service.rs` (`folder_tree`), `FolderTree.svelte`, `ViewHeader.svelte` | `timeline_can_be_restricted_to_a_folder`, `folder_views_only_count_present_files`, `folder_tree_and_folder_timeline`, `folder_tree_adds_intermediate_folders_and_sums_counts`, `folder_paths_are_validated`, `web: tree.test.ts` | L1, CI, E1 | Verified |
| LIB-02.4 | `apps/web/src/components/AssetGrid.svelte`, `lib/grid.ts` | `web: grid.test.ts`, `timeline_pages_are_complete_ordered_and_stable` | L1, CI, E1 | In Progress |
| LIB-03.1 | `migrations/sqlite/0005_albums.sql`, `crates/catalog/src/albums.rs`, `service.rs` (albums), `routes.rs` (albums), `Sidebar.svelte`, `AlbumDialog.svelte`, `OrganizePanel.svelte`, `lib/albums.ts` | `album_names_are_trimmed_and_checked`, `albums_nest_in_folders_and_change_only_with_the_current_revision`, `album_folders_are_nested_at_most_twenty_levels`, `media_slice_over_http` (albums), `web: albums.test.ts`; browser check (folder, album, duplicate name refused, add 3 media, remove, rename + move, delete; stale dialog after a rename in another window → conflict, then saved on purpose) | L1, CI, E1 | In Progress |
| LIB-03.2 | `crates/domain/src/organize.rs`, `migrations/sqlite/0004_ratings_flags_tags.sql`, `migrations/sqlite/0006_smart_albums.sql`, `repo.rs` (`push_filter`, `push_rule`, `list_tags`), `crates/application/src/smart.rs`, `crates/catalog/src/smart.rs`, `OrganizePanel.svelte`, `Sidebar.svelte`, `SmartAlbumDialog.svelte`, `lib/organize.ts`, `lib/smart.ts` | domain `organize` unit tests, `batch_changes_use_revisions_and_maintain_tags`, `rules_are_normalized_and_checked`, `rules_reject_unknown_criteria`, `smart_rules_combine_criteria_with_bound_values`, `smart_albums_change_only_with_the_current_revision`, `media_slice_over_http` (marks, smart albums), `web: organize.test.ts`, `web: smart.test.ts`, `web: api.test.ts`; browser check (smart album with live count, inverted period refused, rule change, stale save after a rename in another window, delete) | L1, CI, E1 | In Progress |
| LIB-01.2 | `migrations/sqlite/0008_managed_import.sql`, `crates/application/src/import.rs` (`add_managed_folder`, layouts, `free_target`), `crates/storage/src/lib.rs` (`managed_folder_candidate`, `prepare_managed_folder`, `exists`), `ImportDialog.svelte`, `FolderTree.svelte` | `plan_then_copy_keeps_the_source_and_skips_duplicates`, `taken_names_are_renamed_never_replaced`, `managed_folders_and_sources_are_checked`, `targets_follow_the_layout`, `taken_names_get_a_number_before_the_extension`, `managed_folder_and_import_over_http`; browser check (set up folder, preview 8 files/6 to copy/2 duplicates/1 renamed, import, tree "managed" with year/month, second run all duplicates, card byte- and time-identical) | L1, CI, E1 | Implemented |
| IMP-01 | `crates/application/src/import.rs` (plan, copy, discard), `routes.rs` (imports), `ImportDialog.svelte`, `StatusBar.svelte`, `JobHistoryDialog.svelte` | as LIB-01.2, `web: api.test.ts` | L1, CI, E1 | In Progress |
| CAT-05 | `crates/application/src/import.rs` (`copy_item`, `commit_published`, `recover_imports`), `crates/catalog/src/imports.rs` (`commit_item`), `crates/storage/src/lib.rs` (`stage_copy`, `staged_sha256`, `publish_staged`, `discard_staged`) | `copy_recovers_from_a_crash_in_every_journal_state`, `a_plan_interrupted_by_a_crash_is_dropped`, `job_rebuild_keeps_jobs_and_their_issues`, `only_managed_roots_take_new_files_and_nothing_is_deleted` | L1, CI | Implemented (imports) |
| LIB-03.5 | `migrations/sqlite/0009_duplicates.sql`, `crates/catalog/src/duplicates.rs`, `crates/application/src/duplicates.rs`, `routes.rs` (duplicates), `DuplicatesDialog.svelte`, `Sidebar.svelte` | `duplicates_are_grouped_and_resolved_only_by_decision`, `duplicates_over_http`, `cursors_round_trip_and_reject_garbage`, `web: api.test.ts`; browser check (groups with missing/available entries, keep a chosen medium, mark as intended, counts in sidebar and trash); 500k query measurement | L1, CI, E1 | In Progress (identical done) |
| LIB-03.6 | `migrations/sqlite/0007_trash.sql`, `crates/catalog/src/trash.rs`, `crates/application/src/trash.rs`, `scan.rs` (exclusions), `repo.rs` (`push_filter`), `routes.rs` (trash, `update_library`), `TrashDialog.svelte`, `ViewHeader.svelte`, `OrganizePanel.svelte`, `Sidebar.svelte` | `trash_hides_media_everywhere_and_purge_only_removes_trashed_ones`, `trash_restore_purge_and_rescan`, `web: api.test.ts`; browser check (Delete on 3 media with confirmation, trash view with date, restore, remove for good, empty, retention 7 days, rescan adds nothing) | L1, CI, E1 | In Progress |
| LIB-03.4 | `routes.rs` (`change_assets`), `ChangeDialogs.svelte`, `AssetGrid.svelte` (multi-select) | `media_slice_over_http` (limits, invalid input), browser check (Ctrl+A on 68 media, confirmation, applied) | L1, CI, E1 | In Progress |
| LIB-02.7 | `DetailsPanel.svelte`, `routes.rs` (`get_asset`) | `media_slice_over_http` | E1 | Implemented |
| LIB-04.1 | `crates/metadata/src/exif.rs`, `probe.rs`, `lib.rs` (`in_process_header`) | `in_process_headers_match_libvips`, `exif_full_record`, `exif_fallbacks_and_invalid_values`, `jpeg_dimensions_and_orientation_from_libvips`, `heif_family_is_already_oriented_by_the_decoder`, `video_probe` | L1, CI | In Progress |
| MED-01.1 | `crates/domain/src/media.rs`, `crates/media/src/lib.rs` | `jpeg_orientation_is_applied_exactly_once`, `heif_family_png_and_bracket_names`, `broken_content_is_unsupported`, `broken_images_degrade_to_warnings` | L1, CI | In Progress |
| MED-01.2 | `crates/media/src/lib.rs` (RAW via vips) | — (no RAW sample) | — | In Progress (unverified) |
| MED-01.3 | `crates/metadata/src/probe.rs`, `crates/media/src/lib.rs` (ffmpeg) | `video_probe`, `video_poster_frame_respects_rotation` | L1, CI | In Progress |
| VID-01.3 | `crates/metadata/src/process.rs` | `process.rs` unit tests (timeout, kill, bounded output), `missing_tools_are_unavailable_not_content_failures`, `missing_tool_is_reported_not_fatal` | L1, CI | In Progress |
| STO-01.1 | `crates/storage/src/lib.rs` | `local_file_is_confined_to_the_root`, `resolve_folder_validates_input`, `capabilities_are_read_only_in_m0`, `scan_finds_media_and_skips_everything_else` | L1, CI (Unix) | In Progress |
| STO-01.2 | `crates/storage/src/lib.rs` (`availability`) | `availability_follows_the_folder_and_detects_a_swapped_root` | L1, CI | In Progress |
| IAM-01.1 | `crates/api/src/security.rs` (`AccessKey`), `apps/server/src/main.rs` | `login_sets_a_strict_http_only_cookie_and_logout_revokes_it` | L1, CI | Implemented |
| IAM-01.5 | `security.rs` (guards, rate limit) | `state_changing_requests_need_the_custom_header_and_an_allowed_origin`, `repeated_wrong_keys_are_rate_limited` | L1, CI | In Progress |
| SEC-01.1 | `security.rs`, `apps/server/src/lib.rs` (`start`), `crates/api/src/web.rs` | `health_is_public_and_protected_routes_need_a_session`, `foreign_host_headers_are_refused`, `state_changing_requests_need_the_custom_header_and_an_allowed_origin`, `server_folder_policy_is_enforced_over_http`, `non_loopback_bind_is_refused` | L1, CI, E1 | Verified |
| SEC-01.2 | `apps/desktop/capabilities/main.json`, `build.rs`, `src/main.rs` (`on_navigation`) | — (manual) | D1 | Implemented |
| SEC-01.3 | `crates/metadata/src/process.rs`, `crates/media` | `broken_content_is_unsupported`, `file_names_with_vips_option_syntax_are_read_literally` | L1, CI | In Progress |
| SEC-01.4 | `crates/api/src/error.rs` (internal details only logged), `routes.rs` (login logging without key) | `errors_use_one_json_format` | L1, CI | Implemented |
| SEC-01.5 | `docs/security/threat-model.md`, `deny.toml`, `.github/workflows/ci.yml` | cargo-deny, `npm audit` | CI | In Progress |
| OPS-01.1 | `crates/catalog/src/lib.rs` (`backup_to`) | `backup_is_a_consistent_openable_copy` | L1, CI | In Progress |
| OPS-01.3 | `crates/catalog/src/lib.rs` (`integrity_check`), `scan.rs` | `reopening_applies_migrations_once_and_db_is_consistent` | L1, CI | In Progress |
| LIB-02.3 (job history) | `apps/web/src/components/JobHistoryDialog.svelte`, `IssuesDialog.svelte`, `apps/web/src/lib/jobs.ts` | `web: jobs.test.ts`; browser check (history lists every scan with duration and counts, problems open per scan) | L1 | Implemented |
| LIB-02.1, LIB-02.4 (timeline) | `migrations/sqlite/0003_timeline_local_order.sql`, `crates/catalog/src/repo.rs` (`list_assets`, `timeline_days`, `library_days`), `crates/api/src/routes.rs` (`timeline`), `apps/web/src/lib/{timeline,grid}.ts`, `AssetGrid.svelte` | `timeline_groups_by_local_day_with_filters_and_random_access`, `library_day_counts_follow_inserts_and_changed_capture_days`, HTTP timeline checks in `media_slice_over_http`, `web: timeline.test.ts, grid.test.ts`; browser check with 100k records | L1 | Implemented |
| PERF-01, PERF-03, PERF-04 | `crates/catalog/examples/timeline_bench.rs` | benchmark runs 100k and 1M (poc-results 2026-12-18); UI scale run (scratchpad CDP script) | L1 | Measured |
| API-02 | `crates/application/src/events.rs`, `crates/api/src/routes.rs` (`library_events`), `apps/web/src/lib/state.svelte.ts` (`connectEvents`) | `job_progress_is_streamed_as_server_sent_events` (auth, 404, event order, sign-out and shutdown end the stream), `web: api.test.ts` (job events), browser check (no `/jobs` polling while a scan runs) | L1 | Implemented |
| API-01 | `crates/api/src/openapi.rs`, `docs/api/openapi.json`, `apps/web/scripts/gen-api-types.mjs` | `committed_openapi_document_matches_the_code`, security-declaration test (`crates/api/tests/openapi.rs`), `npm run check:api`, `web: api.test.ts` | L1, CI | Verified |
| API-03 | `apps/desktop/src/main.rs` (`select_folder`), `apps/web/src/lib/platform.ts` | — (manual) | D1 | Implemented |
| UX-01 | `apps/web` | `web:` all unit tests | E1, D1 | Verified |
| UX-02 | `apps/web/src/app.css`, `Logo.svelte`, `Icon.svelte`, `docs/design/*` | — | — | Implemented |
| UX-03 | `Onboarding.svelte`, `SignIn.svelte`, `lib/api.ts` (`accessKeyFromHash`) | `web: api.test.ts` | E1 | Implemented |
| UX-04 | `AssetGrid.svelte` (listbox), `FolderTree.svelte` (disclosure), `Dialog.svelte` | `npm run check` (svelte a11y checks) | E1 (keyboard) | In Progress |
| UX-05 | `apps/web/src/lib/i18n.ts`, `messages.ts` | `web: i18n.test.ts` (key completeness, de-CH formats) | L1, CI | Verified |
| UX-06 | `lib/settings.ts`, `SettingsDialog.svelte` | `web: settings.test.ts` | L1, CI, E1 | In Progress |
| UX-07 | `AssetGrid.svelte` (empty states), `StatusBar.svelte`, `IssuesDialog.svelte` | — | E1 | Implemented |
| QA-01 | `tests/integration` | `scan_is_idempotent_and_never_touches_originals` (bytes + mtime snapshot), `folder_to_timeline_with_real_metadata_and_thumbnails`, `headless_server_runs_the_media_slice` | L1, CI | Verified |
| QA-02 | `.github/workflows/ci.yml` | — | CI | Verified |
| QA-05 | CI matrix | — | CI | In Progress |
| LEG-01 | `docs/legal/license-inventory.md`, `deny.toml` | cargo-deny licenses | CI | Implemented |
