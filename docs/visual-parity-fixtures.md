# Visual parity fixtures

These fixtures are the executable structural baselines for the native shell. They are intentionally represented as Rune headless UI tests first: they verify real layout, accessibility keys, selection surfaces, and interaction state without depending on GPU availability or host font rasterization. Golden bitmap comparisons should be added only after the layout is stable enough that host-independent rendering noise can be controlled.

## Library shell fixture

Implemented by `library_shell_renders_three_panes` in `crates/studium-app/src/main.rs`.

Required surfaces:

- `collections`: library/collection/workspace navigation pane
- `item-table`: central item table
- `details`: metadata/details pane
- `search`: library search field
- `read-selected`: reader entry point
- `detail-attachments` / `detail-attachment-N`: actionable attachment rows
- `detail-attachment-open-N` / `detail-attachment-reveal-N`: system open and file-manager reveal actions for local attachments
- `detail-notes` / `detail-note-N`: actionable note rows with title and plaintext preview
- `note-format-toolbar` / `note-format-*`: rich-note inline and paragraph formatting actions
- `duplicate-review` / `duplicate-version-N` / `duplicate-field-*`: duplicate primary-version and differing-field review controls
- `merge-duplicate`: duplicate-view merge action for the selected primary candidate

Behavioral fixtures extending this baseline:

- `collections_filter_item_rows` verifies collection membership filtering and mounted membership controls.
- `unfiled_and_duplicate_views_filter_expected_items` verifies deterministic special-view membership.
- `selected_tag_filters_require_all_tags` verifies cumulative tag filtering semantics.
- `tag-selector-header`, `tag-filter-N` and `tag-filter-clear` verify the current-view tag selector controls.
- `collection-new-name`/`collection-create` verify native collection creation controls.
- `collection_membership_targets_parent_for_child_rows` verifies membership operations target bibliographic parents rather than child notes/attachments.
- `detail_pane_renders_attachment_and_note_sections` verifies attachment and note visibility plus mounted metadata, creator and tag editors.
- `creator-mode-N` / `creator-up-N` / `creator-down-N`: creator mode and ordering controls
- `creator_editor_syncs_and_persists_people_and_organizations` verifies person/organization creator editing, ordering, mode conversion and removal state transitions.
- `tag_editor_adds_deduplicates_and_removes_tags` verifies tag editing behavior.
- `new-item`, `new-child-note`, `import-pdf` and `trash-selected` verify native library mutation controls mount in the main toolbar.
- `metadata_editor_syncs_when_selection_changes` verifies editor state is per selected item.
- `note_editor_syncs_selected_note_and_html_escapes_plaintext` and `selected_note_renders_autosaving_note_inputs` verify note editing state and mounted note inputs.
- `hierarchical_rows_include_searchable_children_and_collapse` verifies parent/child row structure, child-aware search, and collapse state.
- `item_tree_renders_child_rows_with_indentation_keys` verifies mounted child rows and expansion controls.
- `library_rows_exclude_deleted_items` verifies trashed rows leave the visible library model.
- `knowledge_graph_map_renders_local_and_external_nodes` verifies the graph panel and heterogeneous local/external nodes.
- `graph-relationships` / `graph-outgoing-N` / `graph-incoming-N` / `graph-other-N`: exhaustive local relationship lists with direction, provenance and confidence
- `local_graph_relationships_group_direction_and_navigate` verifies citation direction grouping and graph-row navigation
- `reciprocal_local_citation_edges_keep_one_visual_neighbor` verifies reciprocal edge visual deduplication
- `personal_notes_and_annotations_join_graph_context_as_typed_nodes` verifies derived note/annotation graph links and typed visual node models
- `graph_edges_include_personal_notes_and_annotations` verifies store-level personal-knowledge edges shared by CLI, API and shell
- `detail-discover` is the explicit asynchronous scholarly-discovery entry point; the details fixture verifies it mounts beside the graph context.
- `copy-citation` / `copy-bibliography` verify native citation copy controls mount in the details pane.
- `detail-related` / `related-item-input` / `related-item-add` verify the related-items editor mounts in the details pane.
- `item-type-editor` / `item-type-book` verify the scrollable native item-type picker mounts for bibliographic items.
- `export_library_writes_selected_format_without_child_rows` verifies shell export format selection and bibliographic-row filtering.
- `related_items_add_and_remove_through_typed_commands` verifies bidirectional visibility/navigation plus typed add/remove persistence.
- `permanent_delete_removes_parent_and_child_backing_items` verifies trash-scoped permanent deletion and backing-child cleanup.
- `advanced_builder_composes_filters_and_saves_typed_query` verifies live boolean composition and persistence from the visual builder.
- `item_table_virtualizes_large_libraries` verifies large hierarchical item tables mount only nearby rows while preserving the first visible row keys.
- `continuous_pdf_pages_virtualize_large_documents` verifies large continuous PDFs mount only nearby page frames.
- `continuous_navigation_reaches_virtualized_variable_height_pages` verifies key-based navigation reaches unmounted variable-height virtual pages.
- `item_type_editor_changes_bibliographic_kind_through_command` verifies typed item-kind mutation and persistence.
- `item_table_sorts_columns_in_both_directions` verifies title, creator and date ordering semantics.
- `attachment_rows_open_pdf_with_saved_position_from_active_database` verifies attachment-driven reader entry and persisted position restoration.
- `discovered_external_work_collects_once_with_metadata` verifies explicit collection of external graph discoveries with metadata and deduplication.
- `discovery-candidates` / `discovery-candidate-N`: ranked research-gap candidates with score, direction, availability and citation-impact context
- `discovery_candidates_rank_unread_and_missing_work` verifies deterministic gap scoring, read-work exclusion and unread/missing classification
- `discovery_candidate_panel_collects_ranked_missing_work` verifies clicking a ranked gap collects it through the existing external-work path
- `detail_note_rows_select_backing_note_and_sync_editor` verifies note-row navigation into autosaving note editing.
- `workspace_shell_renders_research_state` verifies research workspace questions, hypotheses, evidence cards, source-opening controls, removal controls, question/hypothesis creation inputs, enqueue controls, and queue state.
- `workspace_editors_add_question_hypothesis_and_queue_entry` verifies shell-driven workspace editing and queue idempotence.
- `workspace-question-text-N` / `question-link-N` / `question-toggle-N` / `question-priority-up-N`: editable, linkable, closable and prioritizable research questions
- `workspace-hypothesis-text-N` / `hypothesis-confidence-up-N`: editable hypotheses with confidence controls
- `queue-up-N` / `queue-status-N` / `queue-priority-N`: reading-queue ordering and state controls
- `workspace_depth_controls_update_questions_hypotheses_and_queue` verifies persisted question, hypothesis and queue depth transitions
- `workspace_depth_controls_are_structurally_present` verifies the native workspace-depth controls mount
- `workspace-new-name`/`workspace-create` verify native workspace creation controls.
- `workspace_evidence_actions_update_selection_and_cards` verifies evidence-card editing, source navigation, and removal state transitions.
- `add_selected_item_evidence_is_idempotent` verifies workspace evidence creation from the selected library row without duplicate cards.

## PDF reader fixture

Implemented by `reader_shell_has_navigation_and_positioned_text_layer` in `crates/studium-app/src/main.rs`.

Required surfaces:

- `reader-toolbar`: navigation, split-screen, and annotation toolbar
- `pdf-page`: bitmap page surface
- `pdf-text-layer-primary` / `pdf-text-layer-secondary`: selectable positioned-text layers aligned with each bitmap pane
- `pdf-pane-primary` / `pdf-pane-secondary`: independently focused split-screen page panes
- `reader-search`: PDF text search input
- `reader-search-go` / `reader-search-next`: document-wide search execution and hit navigation
- `reader-text-note`: click-to-place text annotation mode
- `reader-ink` / `ink-target-primary` / `ink-overlay-primary`: interactive ink drawing mode, stroke capture surface and rendered ink layer
- `reader-image` / `image-target-primary` / `image-annotation-primary-N`: interactive image-region capture mode, drag surface and persistent rectangle overlay
- `reader-eraser` / `eraser-target-primary`: interactive ink eraser mode and stroke capture surface
- `reader-status`: loading/search/selection/status feedback
- `reader-outline` / `reader-outline-entry-N`: hierarchical asynchronous document-outline navigation
- `reader-thumbnails` / `reader-thumbnail-N`: lazy page-thumbnail strip and direct page navigation
- `thumbnail_strip_virtualizes_large_documents` verifies the strip mounts only visible rows in large documents
- `thumbnail_strip_follows_reader_pages_to_unmounted_rows` verifies strip scrolling reaches the active page
- `thumbnail_keep_window_bounds_cache_around_visible_rows` verifies bounded thumbnail-cache eviction windows

Behavioral fixtures extending this baseline:

- positioned glyph extraction tests in `crates/studium-pdf/tests/pdfium.rs`
- byte-range-to-rectangle annotation mapping tests in `crates/studium-app/src/main.rs`
- byte-budgeted page cache tests in `crates/studium-pdf/tests/pdfium.rs`
- `out_of_range_pdf_result_restores_last_valid_page` verifies restored positions clamp to the last valid page
- `pdf_search_ranges_are_case_insensitive_and_byte_accurate` verifies visible-page search highlighting ranges
- `real_pdf_document_search_finds_fixture_text_off_ui_thread_path` verifies asynchronous-search extraction logic against real PDFium output
- `reader_annotation_sidebar_renders_comment_editor_and_delete_control` verifies annotation inspection controls
- `text_annotation_creation_persists_position_and_child_link` verifies coordinate conversion, atomic persistence and hierarchy linking
- `ink_tool_drag_persists_pdf_coordinate_annotation` verifies pointer-captured PDF-coordinate ink paths, atomic persistence and canvas overlay mounting
- `clockwise_rotation_transforms_ink_paths` verifies intrinsic page rotation transforms ink geometry
- `nearby_quick_ink_strokes_merge_into_one_annotation` verifies rapid neighboring ink strokes merge into multiple paths
- `eraser_drag_splits_and_deletes_ink_annotations_atomically` verifies partial stroke splitting, empty-stroke deletion and typed transactional persistence
- `image_tool_drag_persists_pdf_coordinate_region_annotation` verifies reverse-compatible image-region drags, the 10 pt minimum, atomic persistence and automatic tool release
- `annotation-image-preview-N`: extracted bitmap preview for image annotations in the sidebar
- `image_annotation_crops_scale_and_clamp_pdf_regions` / `pdfium_backed_crop_extracts_region_pixels` verify region scaling, clamping and real PDF extraction
- `image_crop_results_populate_reader_previews` verifies asynchronous crop results enter reader state only for the open document
- `moving_annotations_translates_positions_by_kind` verifies PDF-coordinate translation for marker, rectangle and ink geometry
- `dragging_image_annotation_moves_and_persists_position` verifies overlay drags move annotations visually and persist through typed commands
- `dragging_resize_handle_grows_and_persists_image_annotation` verifies corner-handle resizing persists with fixed origin; `resizing_image_annotations_never_shrinks_below_minimum` verifies the 10 pt clamp
- `text_annotation_content_edits_persist_and_render_on_page` verifies freeform text renders on the page and sidebar edits persist
- `dragging_on_ink_stroke_moves_annotation_but_missing_stroke_does_not` verifies stroke hit-tested ink moving; `ink_hit_testing_respects_distance_threshold` verifies segment-distance geometry
- `ink_merge_window_survives_reader_reopen_within_ten_seconds` verifies merge recency persists across reader sessions
- `fit_zoom_computes_width_and_page_ratios` and `fit_width_action_applies_measured_viewport_zoom` verify fit-width/fit-page against measured viewport layout
- `note_from_annotations_collects_sorted_content_with_escaping` verifies page-sorted note compilation with HTML escaping
- `png_encoding_round_trips_rgba_pixels` and `adding_crop_to_note_creates_and_appends_extracted_images_note` verify lossless crop encoding and note embedding
- `annotation_color_change_persists_and_updates_visuals` verifies preset color persistence and overlay repainting
- `reader-annotation-filter` / `annotation-open-N`: document-wide annotation filtering and cross-page navigation controls
- `document_annotation_sidebar_filters_and_opens_other_pages` verifies annotation filtering and navigation beyond the current page
- `deleting_annotation_rebuilds_page_visuals` verifies annotation deletion updates highlight/underline overlays
- `pdfium_extracts_hierarchical_outline_destinations` verifies real outline titles, nesting and page destinations
- `pdf_outline_results_populate_sidebar_model_and_navigate_active_pane` verifies outline application and destination navigation
- the same reader model test verifies asynchronous thumbnail bitmaps enter state and navigate pages
- `reader_keyboard_navigation_and_zoom_shortcuts_update_active_pane` verifies keyboard page navigation, zoom shortcuts, actual-size reset and annotation-placement cancellation
- `zooming_scales_paginated_page_layout_width` / `zooming_scales_continuous_page_layout_width` verify zoom doubles laid-out page width in both modes
- `zoom_buckets_render_width_in_half_steps_capped` / `continuous_pages_are_stale_when_zoom_render_width_changes` verify zoom-resolution re-render keys and continuous cache invalidation
- `reader-search-previous` / `reader-search-next`: bidirectional document-match navigation controls
- `document_search_navigation_wraps_forward_and_backward` verifies forward/backward wraparound navigation
- `reader-scroll-mode`: persistent continuous/single-page mode toggle
- `continuous-pages-primary` / `continuous-page-primary-N`: vertically stacked asynchronous continuous-reading page surfaces
- `continuous_page_targets_prefetch_forward_with_one_previous_page` verifies bounded nearby-page prefetch targeting
- `adjacent_continuous_pdf_result_caches_without_changing_current_page` verifies background continuous-page caching cannot hijack the current page
- `continuous_scroll_offset_syncs_current_page_and_copies_cached_content` verifies continuous scroll positions synchronize current-page state and reuse cached glyphs/bitmaps
- `continuous_scroll_mode_control_and_page_stack_are_structurally_present` verifies mode toggling and continuous/single-page structural surfaces
- `reader-rotate-left` / `reader-rotate-right`: in-place counterclockwise/clockwise page-rotation controls
- `rotating_pages_updates_intrinsic_rotation_atomically` verifies durable quarter-turns, dimensions, text preservation and rotation-aware glyph coordinates across 90/180/270/360 degrees
- `rotation_request_edits_pdf_off_ui_thread_and_reloads_reader` verifies asynchronous UI editing and document reload
- `successful_rotation_persists_transformed_annotation_positions` verifies annotation coordinates remain aligned after rotation
- `local_attachment_rows_queue_open_and_reveal_system_path_requests` verifies native open/reveal path requests
- `dropping_pdf_files_on_library_starts_batch_import` verifies drag-and-drop PDF import starts from the library surface
- `batch_pdf_import_results_create_all_hierarchical_items` verifies multi-file import results all persist as parent/attachment hierarchies
- `note_format_toolbar_bolds_selection_and_autosaves_html` verifies rich-note formatting persists serialized HTML transactionally
- `duplicate_merge_button_combines_selected_item_with_matching_candidate` verifies native duplicate merging and persistent removal
- `duplicate_review_selects_primary_version_and_field_values` verifies primary-version selection and explicit differing-field choice

## Layout presets and Appearance

The M3-12 native overhaul adds three layout placements over the existing shell, selected through Settings → Appearance. Structural and behavioral fixtures live in `crates/studium-app/src/tests.rs`:

- `appearance-open` opens the `appearance-dialog` sheet and `view-appearance` is the matching View-menu action; `appearance-layout-group` and `appearance-theme-group` are named radio groups with `layout-option-marginalia`, `layout-option-register`, `layout-option-fieldwork`, `layout-preview-*`, `appearance-done` and `appearance-save-error`.
- `layout_preference_defaults_missing_unknown_and_does_not_overwrite` verifies missing, unknown and future `ui.layout` values fall back to Marginalia without rewriting stored state.
- `layout_switches_persist_all_ordered_transitions_and_keep_state` records all six ordered switches and verifies the stored preference plus selection, query, tabs and theme-preference independence.
- `layout_save_failure_keeps_session_choice_and_reports_it` verifies the active choice survives a failed save and the sheet reports the failure.
- `layout_change_preserves_zoom_and_recomputes_fit_mode` verifies explicit zoom is preserved and fit geometry recalculates for the changed pane.
- `appearance_sheet_live_choices_focus_and_escape_return` verifies live choice, radio focus movement, Escape dismissal and focus restoration.
- `appearance_and_view_menu_agree_on_theme_and_system_follows_os` verifies View menu theme checks, persisted override agreement and System palette resolution.
- `each_layout_mounts_only_its_own_placement` verifies `record-ledger`, `fieldwork-context` and Marginalia's `inspector-pane` mount only in their own preset.
- `reader_presets_place_notes_in_margin_dock_and_fieldwork_context` verifies `reader-note-dock` (Register, wide with marks), `reader-rail` / `reader-rail-notes` adaptation (narrow window) and `fieldwork-reader-context` / `reader-queue-context` (Fieldwork).
- `layout_switches_preserve_uncommitted_drafts_split_reader_and_workspace_history` verifies draft inputs, open split reader, workspace edits/history, undo and selection survive ordered layout changes without reloads or evidence writes.
- `annotation_index_virtualizes_large_documents_without_losing_active_editor` verifies 150 marks mount bounded virtual rows while keeping the active comment editor.

Visible placement keys used by the new layouts include `record-ledger` for Register's bottom ledger, `reader-note-dock` for its notes below the page, and `fieldwork-context`, `fieldwork-question`, `fieldwork-context-switcher`, `fieldwork-inline-brief-N`, `fieldwork-reader-context` and `reader-queue-context` for Fieldwork. Shared controls keep their existing semantic keys across presets. `reader-more` / `reader-overflow-menu` hold secondary reader actions without dropping the active text selection.

### Deterministic review captures

The overhaul was reviewed with native Rune captures from matched real builds on the same synthetic fixture copies, using `--snap --tree --fps 10` under Linux Xvfb with software Vulkan. For each scenario the review manifest records build, commit, renderer, OS, fixture hash, input trace, theme, locale, scale, viewport, tree and image hashes:

- Matched before/after scenarios: library default light/dark, narrow 900×600, German locale, 150% text scale; reader with the fixture PDF; workspace at 1180×1200.
- New-only scenarios: Settings → Appearance (light, German, narrow, 150% text); Register and Fieldwork library (light/dark, narrow, 150% text where listed); reader in Register and Fieldwork with seeded marks; workspace in Register and Fieldwork; adversarial library with long German, CJK, Arabic and combining-mark titles.
- Recorded intentional differences: all application chrome, palette and typography changed; the Appearance sheet and alternate presets are new; special-size layouts adapt rather than clipping. The PDF page crop in `reader-light` is asserted byte-identical before and after, and the synthetic fixture's domain data, selected IDs, query and workspace evidence remain unchanged.

The side-by-side real-paper recording uses both native desktop builds in equal logical windows over public arXiv papers (Attention Is All You Need, ResNet and BERT) with recorded attribution and checksums. It covers collection search, range selection, opening a paper, moving to a figure, zoom, text selection, highlight and comment, following evidence back to the passage, and restart persistence. The raw capture, edited compatibility video, manifest and diff images remain review artifacts and are not committed to the repository.

## Golden-image policy

When added, golden images must record:

1. light and dark mode,
2. scale factors 1.0 and 2.0,
3. empty, populated, selected, and error states,
4. PDF text selection and annotation states,
5. deterministic fixture data, fonts, window size, and platform metadata.

A golden image is evidence, not the specification. The structural keys and behavior assertions above remain the executable specification when cosmetic pixels shift intentionally.

## Library sidebar saved searches

- `saved-search-new-name` — name editor for saving the current quick-search query.
- `saved-search-save` — creates or replaces a persisted search.
- `saved-search-N` — selectable saved-search row; selection applies the stored advanced query.
- `saved-search-delete` — deletes the selected saved search without touching library items.

## Library trash

- `collection-unfiled` / `collection-duplicates` — sidebar special-library rows with visible candidate counts.
- `collection-trash` — sidebar trash row with visible trashed-item count.
- `restore-selected` — toolbar action shown only while the trash view is active.
- Trashed rows use the same title/creator/date table geometry as normal library rows.

## Identifier lookup

- `import-pdf` — opens the native PDF picker; extraction and hashing finish asynchronously before atomic persistence.
- `export-library` — opens the native save dialog for BibTeX, CSL JSON or RIS export.
- `identifier-input` — compact DOI/PMID/arXiv entry in the library toolbar.
- `identifier-lookup` — starts asynchronous metadata lookup without blocking library interaction.
- Successful imports select the new collected item; repeated DOI imports report duplication instead of creating copies.

## Bitmap regression goldens

`crates/studium-pdf/tests/golden/` stores SHA-256 digests of committed reference renders (`rendered_pages_match_committed_goldens_when_engine_is_available` in `crates/studium-pdf/tests/pdfium.rs`). The test renders fixture pages through real PDFium at fixed widths and fails when output diverges. When a rendering change is intentional, regenerate with:

```
STUDIUM_UPDATE_GOLDENS=1 STUDIUM_PDFIUM_LIBRARY=vendor/pdfium/linux-x64/lib/libpdfium.so cargo test -p studium-pdf
```

and commit the updated digests alongside the rendering change. Digests are environment-stable for the vendored PDFium build; if the PDFium version is upgraded, regenerate goldens in the same commit.
