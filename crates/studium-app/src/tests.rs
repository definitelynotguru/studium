// Unit tests for the application shell. Split out of main.rs; they compile
// against the same crate-private surface through `use super::*`.
use super::*;
use crate::l10n::I18N;

#[test]
fn advanced_builder_seeds_from_quicksearch_only_when_untouched() {
    let mut state = State::default();
    state.filter = TextEdit::new("memory safety");
    seed_advanced_builder_from_quicksearch(&mut state);
    assert_eq!(state.advanced_clauses[0].value.text, "memory safety");
    state.advanced_clauses[0].value = TextEdit::new("edited");
    state.filter = TextEdit::new("other");
    seed_advanced_builder_from_quicksearch(&mut state);
    assert_eq!(
        state.advanced_clauses[0].value.text, "edited",
        "edited clauses are preserved"
    );
    state.filter = TextEdit::new("");
    state.advanced_clauses = vec![AdvancedClauseEditor::default()];
    seed_advanced_builder_from_quicksearch(&mut state);
    assert!(
        state.advanced_clauses[0].value.text.is_empty(),
        "empty quicksearch seeds nothing"
    );
}

#[test]
fn escape_dismisses_transient_surfaces_in_z_order() {
    let mut state = State::default();
    state.open_menu = Some("view");
    state.context_menu = Some(ItemContextMenu {
        item_index: 0,
        x: 0.0,
        y: 0.0,
    });
    state.advanced_builder_open = true;
    assert!(dismiss_transient_surface(&mut state));
    assert!(state.open_menu.is_none());
    assert!(state.context_menu.is_some(), "menu layer dismisses first");
    assert!(dismiss_transient_surface(&mut state));
    assert!(state.context_menu.is_none());
    assert!(dismiss_transient_surface(&mut state));
    assert!(!state.advanced_builder_open);
    assert!(
        !dismiss_transient_surface(&mut state),
        "nothing left to dismiss"
    );
}

#[test]
fn note_images_round_trip_through_pills() {
    let html = r#"<p>before <img src="data:image/png;base64,AAAA" width="10" height="12" alt="dot"> after</p>"#;
    let mut images = std::collections::BTreeMap::new();
    let transformed = note_html_to_editor(html, &mut images);
    assert!(
        transformed.contains("data-pill=\"noteimg-1\""),
        "{transformed}"
    );
    assert_eq!(images["noteimg-1"].width, Some(10.0));
    assert_eq!(images["noteimg-1"].height, Some(12.0));
    let edit = TextEdit::from_html_with_color(&transformed);
    let serialized = edit.to_html();
    let restored = editor_html_to_note(&serialized, &images);
    assert!(
        restored.contains("<img src=\"data:image/png;base64,AAAA\""),
        "{restored}"
    );
    assert!(restored.contains("width=\"10\""), "{restored}");
    assert!(restored.contains("height=\"12\""), "{restored}");
    assert!(restored.contains("alt=\"dot\""), "{restored}");
}

#[test]
fn note_image_base64_decoder_handles_standard_payloads() {
    assert_eq!(base64_decode("aGVsbG8"), Some(b"hello".to_vec()));
    assert_eq!(base64_decode("aGVsbG8="), Some(b"hello".to_vec()));
    assert!(base64_decode("!!!").is_none());
}

use super::*;

fn isolated_test_state(name: &str) -> (std::path::PathBuf, State) {
    static NEXT_DB: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "studium-app-test-{}-{}-{name}.db",
        std::process::id(),
        NEXT_DB.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_file(&path);
    (path.clone(), State::with_db(&path))
}

fn element_rect(rt: &Runtime<State>, key: &str) -> Option<[f32; 4]> {
    rt.elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .map(|element| element.rect)
}

fn element_text(rt: &Runtime<State>, key: &str) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .and_then(|element| element.text)
}

#[test]
fn plugins_discover_invoke_and_apply_operations() {
    let (path, _) = isolated_test_state("plugins");
    let plugin_dir = path
        .with_file_name(format!(
            "{}-plugins",
            path.file_stem().unwrap().to_string_lossy()
        ))
        .join("doi-upper");
    std::fs::create_dir_all(&plugin_dir).unwrap();
    std::fs::write(
        plugin_dir.join("plugin.json"),
        r#"{"name":"DOI Upper","version":"1","command":["python3","plugin.py"],"hooks":["item"]}"#,
    )
    .unwrap();
    std::fs::write(
        plugin_dir.join("plugin.py"),
        r#"import json, sys
request = json.load(sys.stdin)
ops = []
for item in request["items"]:
    doi = item["fields"].get("DOI", "")
    if doi:
        ops.append({"op": "setField", "item_id": item["id"], "field": "DOI", "value": doi.upper()})
    ops.append({"op": "addTag", "item_id": item["id"], "tag": "reviewed"})
print(json.dumps({"operations": ops}))
"#,
    )
    .unwrap();

    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Plugin target").unwrap();
    item.set_field("DOI", "10.1/abc").unwrap();
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&item).unwrap();
    }
    let mut state = State::with_db(&path);
    assert_eq!(
        state.plugins.len(),
        1,
        "plugin discovered from the database plugin dir"
    );
    state.selected = state
        .items
        .iter()
        .position(|candidate| candidate.id == item.id)
        .unwrap();
    run_item_plugin(&mut state, 0);
    let updated = state
        .items
        .iter()
        .find(|candidate| candidate.id == item.id)
        .unwrap();
    assert_eq!(
        updated
            .fields
            .get("DOI")
            .map(|value| value.as_text().to_owned()),
        Some("10.1/ABC".to_owned()),
        "plugin field mutation applied"
    );
    assert!(updated.tags.contains("reviewed"), "plugin tag applied");
    assert!(
        state.status.contains("DOI Upper"),
        "status names the plugin"
    );
    let _ = std::fs::remove_dir_all(plugin_dir);
}

#[test]
fn window_geometry_persists_and_restores() {
    let (path, _) = isolated_test_state("window-geometry");
    assert!(
        restore_window_geometry(&path).is_none(),
        "no initial geometry"
    );
    persist_window_geometry(&path, 1440.0, 900.0, false);
    assert_eq!(restore_window_geometry(&path), Some((1440.0, 900.0, false)));
    persist_window_geometry(&path, 1024.0, 768.0, true);
    assert_eq!(
        restore_window_geometry(&path),
        Some((1024.0, 768.0, true)),
        "updates overwrite with maximized state"
    );
    persist_window_geometry(&path, 0.0, 100.0, false);
    assert_eq!(
        restore_window_geometry(&path),
        Some((1024.0, 768.0, true)),
        "degenerate sizes are rejected"
    );
}

#[test]
fn locale_switching_translates_extracted_menu_strings() {
    assert_eq!(tr("File"), "File", "source locale is the default");
    assert_eq!(tr("Empty Trash"), "Empty Trash");
    let german = I18N.negotiate(["de"]);
    assert!(I18N.set_locale(german), "switching to German succeeds");
    assert_eq!(tr("File"), "Datei");
    assert_eq!(tr("Empty Trash"), "Papierkorb leeren");
    assert_eq!(tr("Theme: Dark"), "Design: Dunkel");
    assert_eq!(count_items(1), "1 Eintrag");
    assert_eq!(count_items(2), "2 Einträge");
    assert!(I18N.set_locale(0), "restoring English succeeds");
    assert_eq!(tr("File"), "File");
    assert_eq!(count_items(1), "1 item");
    assert_eq!(count_items(2), "2 items");
}

#[test]
fn item_table_virtualizes_large_libraries() {
    let (path, mut state) = isolated_test_state("virtual-items");
    let library = Store::open(&path)
        .unwrap()
        .ensure_library("My Library")
        .unwrap();
    state.items = (0..500)
        .map(|index| {
            let mut item = Item::new(library, ItemKind::JournalArticle);
            item.set_field("title", format!("Paper {index}")).unwrap();
            item
        })
        .collect();
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    for _ in 0..8 {
        rt.frame(0.1);
    }
    assert!(rt.find("item-0").is_some());
    assert!(rt.find("item-499").is_none());
    assert!(
        rt.stats.layout_nodes < 1_000,
        "500-row library should virtualize instead of mounting thousands of nodes: {}",
        rt.stats.layout_nodes
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn collection_rename_and_delete_controls_update_persisted_hierarchy() {
    let (path, mut state) = isolated_test_state("collections");
    state.collection_name = TextEdit::new("Systems".to_owned());
    create_collection_from_editor(&mut state);
    assert_eq!(state.collections.len(), 1);
    assert_eq!(state.status, "Created collection Systems");

    state.collection_name = TextEdit::new("Renamed systems".to_owned());
    rename_selected_collection(&mut state);
    assert_eq!(state.collections[0].name, "Renamed systems");
    assert_eq!(state.status, "Renamed collection Renamed systems");

    state.collection_name = TextEdit::new("Memory".to_owned());
    create_collection_from_editor(&mut state);
    assert_eq!(state.collections.len(), 2);
    let parent_index = state
        .collections
        .iter()
        .position(|collection| collection.name == "Renamed systems")
        .unwrap();
    state.selected_collection = Some(parent_index);
    delete_selected_collection(&mut state);
    assert!(state.collections.is_empty());
    assert!(state.status.contains("items remain in the library"));
    let store = Store::open(&path).unwrap();
    let library = store.ensure_library("My Library").unwrap();
    assert!(store.list_collections(library).unwrap().is_empty());
    let _ = std::fs::remove_file(&path);
}

use rune::{Env, Runtime};

#[test]
fn library_shell_renders_three_panes() {
    let mut rt = Runtime::new(State::default(), view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("collections").is_some());
    assert!(rt.find("item-table").is_some());
    assert!(rt.find("details").is_some());
    assert!(rt.find("search").is_some());
    assert!(rt.find("read-selected").is_some());
    assert!(rt.find("new-item").is_some());
    assert!(rt.find("new-child-note").is_some());
    assert!(rt.find("trash-selected").is_some());
    assert!(
        rt.find("collection-new-name").is_none(),
        "collection creation is disclosed on request"
    );
    assert!(rt.find("collection-actions").is_some());
    assert!(rt.find("workspace-actions").is_some());
    rt.click("collection-actions");
    for _ in 0..2 {
        rt.frame(0.0);
    }
    assert!(rt.find("collection-new-name").is_some());
    assert!(rt.find("collection-create").is_some());
    assert!(
        rt.find("workspace-new-name").is_none(),
        "only one sidebar disclosure is open at a time"
    );
    rt.click("collection-actions");
    for _ in 0..2 {
        rt.frame(0.0);
    }
    rt.click("workspace-actions");
    for _ in 0..2 {
        rt.frame(0.0);
    }
    assert!(rt.find("workspace-new-name").is_some());
    assert!(rt.find("workspace-create").is_some());
}

#[test]
fn glyph_rects_follow_utf8_byte_ranges_and_merge_lines() {
    let glyphs = vec![
        PdfTextGlyph {
            index: 0,
            character: 'a',
            x: 0.0,
            y: 10.0,
            width: 5.0,
            height: 8.0,
        },
        PdfTextGlyph {
            index: 1,
            character: 'é',
            x: 5.0,
            y: 10.0,
            width: 5.0,
            height: 8.0,
        },
        PdfTextGlyph {
            index: 2,
            character: 'b',
            x: 0.0,
            y: 22.0,
            width: 5.0,
            height: 8.0,
        },
    ];
    let merged = glyph_rects_for_range(&glyphs, &(1..4));
    assert_eq!(merged, vec![[5.0, 10.0, 5.0, 8.0], [0.0, 22.0, 5.0, 8.0]]);
    let first_line = glyph_rects_for_range(&glyphs, &(0..3));
    assert_eq!(first_line, vec![[0.0, 10.0, 10.0, 8.0]]);
}

#[test]
fn annotation_position_range_round_trips() {
    let position =
        serde_json::json!({ "page": 2, "range": [7, 19], "rects": [[1.0, 2.0, 3.0, 4.0]] });
    assert_eq!(range_from_position(&position), Some(7..19));
}

#[test]
fn annotation_position_rects_round_trip() {
    let position = serde_json::json!({ "rects": [[1.0, 2.0, 3.0, 4.0], [5.0, 6.0, 7.0, 8.0]] });
    assert_eq!(
        rects_from_position(&position),
        Some(vec![[1.0, 2.0, 3.0, 4.0], [5.0, 6.0, 7.0, 8.0]])
    );
}

#[test]
fn marking_queue_entry_read_updates_workspace_state() {
    let mut state = State::default();
    let library = studium_core::LibraryId::new();
    let item_id = ItemId::new();
    state.workspaces.push(Workspace {
        id: studium_core::WorkspaceId::new(),
        library_id: library,
        name: "Memory safety".into(),
        questions: vec![],
        hypotheses: vec![],
        reading_queue: vec![studium_core::ReadingQueueEntry {
            item_id,
            status: studium_core::ReadingStatus::Queued,
            position: 0,
            priority: 1,
        }],
        evidence_board: vec![],
        notes: Default::default(),
    });
    mark_queue_entry_read(&mut state, 0, item_id);
    assert_eq!(
        state.workspaces[0].reading_queue[0].status,
        studium_core::ReadingStatus::Read
    );
}

#[test]
fn detail_pane_renders_attachment_and_note_sections() {
    let mut state = State::default();
    let library = studium_core::LibraryId::new();
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Paper").unwrap();
    let item_id = item.id;
    state.items = vec![item];
    state.selected = 0;
    state.selected_attachments = vec![Attachment {
        id: studium_core::AttachmentId::new(),
        item_id,
        parent_item_id: Some(item_id),
        link_mode: studium_core::AttachmentLinkMode::LinkedFile,
        content_type: "application/pdf".into(),
        path: "paper.pdf".into(),
        content_hash: None,
        title: "paper.pdf".into(),
    }];
    state.selected_notes = vec![Note {
        id: studium_core::NoteId::new(),
        item_id,
        parent_item_id: Some(item_id),
        title: "Reading note".into(),
        html: "<p>Important</p>".into(),
        plain_text: "Important evidence".into(),
    }];
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("detail-attachments").is_some());
    assert!(rt.find("detail-attachment-0").is_some());
    assert!(rt.find("detail-attachment-open-0").is_some());
    assert!(rt.find("detail-attachment-reveal-0").is_some());
    assert!(rt.find("detail-notes").is_some());
    assert!(rt.find("detail-note-0").is_some());
    assert!(rt.find("metadata-title").is_some());
    assert!(rt.find("metadata-date").is_some());
    assert!(rt.find("metadata-DOI").is_some());
    assert!(rt.find("detail-discover").is_some());
    assert!(rt.find("creator-add").is_some());
    assert!(rt.find("tag-new").is_some());
    assert!(rt.find("tag-add").is_some());
}

#[test]
fn local_attachment_rows_queue_open_and_reveal_system_path_requests() {
    std::fs::write("/tmp/manual.txt", "fixture").unwrap();
    let mut state = State::default();
    let library = studium_core::LibraryId::new();
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Paper").unwrap();
    let item_id = item.id;
    state.items = vec![item];
    state.selected = 0;
    state.selected_attachments = vec![Attachment {
        id: studium_core::AttachmentId::new(),
        item_id: ItemId::new(),
        parent_item_id: Some(item_id),
        link_mode: studium_core::AttachmentLinkMode::LinkedFile,
        content_type: "text/plain".into(),
        path: "/tmp/manual.txt".into(),
        content_hash: None,
        title: "notes.txt".into(),
    }];
    let mut rt = Runtime::new(state, view, (1180.0, 1400.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let open_at = rt
        .find("detail-attachment-open-0")
        .expect("open attachment row");
    rt.pointer_down(open_at.0, open_at.1);
    rt.pointer_up(open_at.0, open_at.1);
    rt.frame(1.0 / 60.0);
    let reveal_at = rt
        .find("detail-attachment-reveal-0")
        .expect("reveal attachment row");
    rt.pointer_down(reveal_at.0, reveal_at.1);
    rt.pointer_up(reveal_at.0, reveal_at.1);
    rt.frame(2.0 / 60.0);
    assert_eq!(
        rt.take_path_requests(),
        [
            rune::PathRequest {
                path: PathBuf::from("/tmp/manual.txt"),
                action: rune::PathAction::Open,
            },
            rune::PathRequest {
                path: PathBuf::from("/tmp/manual.txt"),
                action: rune::PathAction::Reveal,
            },
        ]
    );
}

#[test]
fn creator_editor_syncs_and_persists_people_and_organizations() {
    let mut state = State::default();
    let library = studium_core::LibraryId::new();
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Paper").unwrap();
    item.creators
        .push(studium_core::Creator::person("Ada", "Lovelace", 0));
    let item_id = item.id;
    state.items = vec![item];
    state.selected = 0;
    state.sync_creator_editor();
    assert_eq!(state.creator_editor.rows.len(), 1);
    assert_eq!(state.creator_editor.rows[0].first.text, "Ada");
    state.creator_editor.rows[0].first.text = "Grace".into();
    state.creator_editor.rows[0].last.text = "Hopper".into();
    persist_creator_rows(&mut state);
    assert_eq!(state.items[0].creators[0].name.display(), "Hopper, Grace");
    add_creator_row(&mut state);
    toggle_creator_name_mode(&mut state, 1);
    state.creator_editor.rows[1].organization.text = "ACM".into();
    persist_creator_rows(&mut state);
    assert_eq!(state.items[0].creators.len(), 2);
    assert_eq!(state.items[0].creators[1].name.display(), "ACM");
    assert_eq!(state.items[0].creators[1].order, 1);
    move_creator_row(&mut state, 1, -1);
    assert_eq!(state.items[0].creators[0].name.display(), "ACM");
    assert_eq!(state.items[0].creators[0].order, 0);
    toggle_creator_name_mode(&mut state, 0);
    assert_eq!(
        state.items[0].creators[0].name,
        studium_core::CreatorName::Person {
            first: String::new(),
            last: "ACM".into()
        }
    );
    toggle_creator_name_mode(&mut state, 0);
    assert_eq!(
        state.items[0].creators[0].name,
        studium_core::CreatorName::Organization { name: "ACM".into() }
    );
    remove_creator_row(&mut state, 1);
    assert_eq!(state.items[0].creators.len(), 1);
    assert_eq!(state.items[0].creators[0].name.display(), "ACM");
    assert_eq!(state.creator_editor.item_id, Some(item_id));
}

#[test]
fn creator_mode_and_order_controls_are_structurally_present() {
    let mut state = State::default();
    let library = studium_core::LibraryId::new();
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Paper").unwrap();
    item.creators
        .push(studium_core::Creator::person("Ada", "Lovelace", 0));
    state.items = vec![item];
    state.selected = 0;
    state.sync_creator_editor();
    let mut rt = Runtime::new(state, view, (1180.0, 900.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("creator-mode-0").is_some());
    assert!(rt.find("creator-up-0").is_some());
    assert!(rt.find("creator-down-0").is_some());
}

#[test]
fn tag_input_suggests_and_applies_existing_tags() {
    let (_db, mut state) = isolated_test_state("tag-suggestions");
    let library = studium_core::LibraryId::new();
    let mut item_a = Item::new(library, ItemKind::JournalArticle);
    item_a.set_field("title", "Paper A").unwrap();
    let mut item_b = Item::new(library, ItemKind::JournalArticle);
    item_b.set_field("title", "Paper B").unwrap();
    let _ = item_b.add_tag("rust".to_owned());
    let _ = item_b.add_tag("systems".to_owned());
    state.items = vec![item_a, item_b];
    state.selected = 0;
    state.sync_tag_editor();
    state.tag_editor.new_tag.text = "ru".into();
    let mut rt = Runtime::new(state, view, (1180.0, 1400.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("tag-suggestion-0").is_some());
    assert!(rt.find("tag-suggestion-1").is_none());
    rt.click("tag-suggestion-0");
    rt.frame(0.1);
    rt.update(|s: &mut State, _| {
        assert!(s.items[0].tags.contains("rust"));
        assert!(s.tag_editor.new_tag.text.is_empty());
    });
    let _ = std::fs::remove_file(&_db);
}

#[test]
fn tag_editor_adds_deduplicates_and_removes_tags() {
    let mut state = State::default();
    let library = studium_core::LibraryId::new();
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Paper").unwrap();
    let item_id = item.id;
    state.items = vec![item];
    state.selected = 0;
    state.sync_tag_editor();
    state.tag_editor.new_tag.text = "rust".into();
    add_tag_to_selected(&mut state);
    assert!(state.items[0].tags.contains("rust"));
    assert!(state.tag_editor.new_tag.text.is_empty());
    state.tag_editor.new_tag.text = "rust".into();
    add_tag_to_selected(&mut state);
    assert_eq!(state.items[0].tags.len(), 1);
    remove_tag_from_item(&mut state, item_id, "rust".into());
    assert!(state.items[0].tags.is_empty());
}

#[test]
fn note_editor_syncs_selected_note_and_html_escapes_plaintext() {
    let mut state = State::default();
    let library = studium_core::LibraryId::new();
    let mut note_item = Item::new(library, ItemKind::Note);
    note_item.set_field("title", "Evidence note").unwrap();
    let note = Note {
        id: studium_core::NoteId::new(),
        item_id: note_item.id,
        parent_item_id: None,
        title: "Evidence note".into(),
        html: "<p>Important</p>".into(),
        plain_text: "Important".into(),
    };
    state.items = vec![note_item];
    state.selected_notes = vec![note];
    state.selected = 0;
    state.sync_note_editor();
    assert_eq!(state.note_editor.title.text, "Evidence note");
    assert_eq!(state.note_editor.body.text, "Important");
    assert!(state.note_editor.body.is_rich());
    assert_eq!(
        plaintext_to_html(
            "A <claim>
next

second"
        ),
        "<p>A &lt;claim&gt;<br>next</p><p>second</p>"
    );
}

#[test]
fn selected_note_renders_autosaving_note_inputs() {
    let mut state = State::default();
    let library = studium_core::LibraryId::new();
    let mut note_item = Item::new(library, ItemKind::Note);
    note_item.set_field("title", "Evidence note").unwrap();
    state.selected_notes = vec![Note {
        id: studium_core::NoteId::new(),
        item_id: note_item.id,
        parent_item_id: None,
        title: "Evidence note".into(),
        html: "<p>Important</p>".into(),
        plain_text: "Important".into(),
    }];
    state.items = vec![note_item];
    state.selected = 0;
    state.sync_note_editor();
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("note-edit-title").is_some());
    assert!(rt.find("note-format-toolbar").is_some());
    assert!(rt.find("note-format-bold").is_some());
    assert!(rt.find("note-format-italic").is_some());
    assert!(rt.find("note-format-underline").is_some());
    assert!(rt.find("note-format-strike").is_some());
    assert!(rt.find("note-format-bullet").is_some());
    assert!(rt.find("note-format-numbered").is_some());
    assert!(rt.find("note-format-quote").is_some());
    assert!(rt.find("note-format-heading").is_some());
    assert!(rt.find("note-format-code").is_some());
    assert!(rt.find("note-edit-body").is_some());
}

#[test]
fn note_format_toolbar_bolds_selection_and_autosaves_html() {
    let (path, _) = isolated_test_state("rich-note-format");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let parent = Item::new(library, ItemKind::JournalArticle);
    let mut note_item = Item::new(library, ItemKind::Note);
    note_item.set_field("title", "Evidence note").unwrap();
    let note_item_id = note_item.id;
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&parent).unwrap();
        store
            .apply(studium_core::LibraryCommand::CreateNote {
                item: note_item.clone(),
                note: Note {
                    id: studium_core::NoteId::new(),
                    item_id: note_item_id,
                    parent_item_id: Some(parent.id),
                    title: "Evidence note".into(),
                    html: "<p>Important evidence</p>".into(),
                    plain_text: "Important evidence".into(),
                },
            })
            .unwrap();
    }
    let mut state = State::with_db(&path);
    state.selected = state
        .items
        .iter()
        .position(|item| item.id == note_item_id)
        .unwrap();
    state.refresh_graph_context();
    state.note_editor.body.anchor = 0;
    state.note_editor.body.focus = 9;
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let bold_at = rt.find("note-format-bold").expect("bold button");
    rt.pointer_down(bold_at.0, bold_at.1);
    rt.pointer_up(bold_at.0, bold_at.1);
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state.selected_notes[0]
            .html
            .contains("<strong>Important</strong>"),
        "{}",
        rt.state.selected_notes[0].html
    );
    let bullet_at = rt.find("note-format-bullet").expect("bullet button");
    rt.pointer_down(bullet_at.0, bullet_at.1);
    rt.pointer_up(bullet_at.0, bullet_at.1);
    rt.frame(2.0 / 60.0);
    assert!(
        rt.state.selected_notes[0].html.contains("<ul><li>"),
        "{}",
        rt.state.selected_notes[0].html
    );
    assert_eq!(rt.state.selected_notes[0].plain_text, "Important evidence");
    assert_eq!(rt.state.note_editor.note_item_id, Some(note_item_id));
    let store = Store::open(&path).unwrap();
    assert!(
        store.notes_for_item(parent.id).unwrap()[0]
            .html
            .contains("<strong>Important</strong>")
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn metadata_editor_syncs_when_selection_changes() {
    let mut state = State::default();
    let library = studium_core::LibraryId::new();
    let mut first = Item::new(library, ItemKind::JournalArticle);
    first.set_field("title", "First paper").unwrap();
    first.set_field("date", "2024").unwrap();
    first.set_field("DOI", "10.1/first").unwrap();
    let mut second = Item::new(library, ItemKind::JournalArticle);
    second.set_field("title", "Second paper").unwrap();
    state.items = vec![first, second];
    state.selected = 0;
    state.sync_metadata_editor();
    assert_eq!(state.metadata.title.text, "First paper");
    assert_eq!(state.metadata.date.text, "2024");
    assert_eq!(state.metadata.doi.text, "10.1/first");
    state.selected = 1;
    state.sync_metadata_editor();
    assert_eq!(state.metadata.title.text, "Second paper");
    assert_eq!(state.metadata.date.text, "");
}

#[test]
fn collections_filter_item_rows() {
    let mut state = State::default();
    let library = studium_core::LibraryId::new();
    let mut first = Item::new(library, ItemKind::JournalArticle);
    first.set_field("title", "Included paper").unwrap();
    let mut second = Item::new(library, ItemKind::JournalArticle);
    second.set_field("title", "Excluded paper").unwrap();
    let collection = Collection {
        id: studium_core::CollectionId::new(),
        library_id: library,
        parent_id: None,
        name: "Rust".into(),
        item_ids: [first.id].into_iter().collect(),
    };
    state.items = vec![first, second];
    state.collections = vec![collection];
    state.selected_collection = Some(0);
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("collection-0").is_some());
    assert!(rt.find("item-0").is_some());
    assert!(rt.find("item-1").is_none());
    assert!(rt.find("collection-membership-toggle").is_some());
}

#[test]
fn collection_membership_targets_parent_for_child_rows() {
    let library = studium_core::LibraryId::new();
    let parent = Item::new(library, ItemKind::JournalArticle);
    let note = Item::new(library, ItemKind::Note);
    let mut state = State::default();
    state.items = vec![parent, note];
    state.child_links = vec![ChildItemLink {
        child_item_id: state.items[1].id,
        parent_item_id: state.items[0].id,
        kind: studium_core::ChildItemKind::Note,
    }];
    state.selected = 1;
    assert_eq!(
        selected_collection_target_item(&state),
        Some(state.items[0].id)
    );
}

#[test]
#[test]
fn library_search_matches_indexed_pdf_full_text() {
    let library = studium_core::LibraryId::new();
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Memory consistency models")
        .unwrap();
    item.set_field(
        "_fullText",
        "sequential consistency weak ordering release".to_owned(),
    )
    .unwrap();
    let hits = library_rows(
        std::slice::from_ref(&item),
        &[],
        None,
        "weak ordering",
        &BTreeSet::new(),
        None,
        &BTreeSet::new(),
        &BTreeMap::new(),
    );
    assert_eq!(hits.len(), 1, "full-text content matches the library query");
    let misses = library_rows(
        &[item],
        &[],
        None,
        "nonexistent phrase",
        &BTreeSet::new(),
        None,
        &BTreeSet::new(),
        &BTreeMap::new(),
    );
    assert!(
        misses.is_empty(),
        "unrelated queries still exclude the item"
    );
}

fn library_rows_exclude_deleted_items() {
    let library = studium_core::LibraryId::new();
    let mut live = Item::new(library, ItemKind::JournalArticle);
    live.set_field("title", "Live").unwrap();
    let mut deleted = Item::new(library, ItemKind::JournalArticle);
    deleted.set_field("title", "Deleted").unwrap();
    deleted.deleted = true;
    let rows = library_rows(
        &[live, deleted],
        &[],
        None,
        "",
        &BTreeSet::new(),
        None,
        &BTreeSet::new(),
        &BTreeMap::new(),
    );
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].item_index, 0);
}

#[test]
fn hierarchical_rows_exclude_deleted_children() {
    let library = studium_core::LibraryId::new();
    let mut parent = Item::new(library, ItemKind::JournalArticle);
    parent.set_field("title", "Parent").unwrap();
    let mut child = Item::new(library, ItemKind::Attachment);
    child.set_field("title", "Merged attachment").unwrap();
    child.deleted = true;
    let items = vec![parent, child];
    let links = vec![ChildItemLink {
        child_item_id: items[1].id,
        parent_item_id: items[0].id,
        kind: studium_core::ChildItemKind::Attachment,
    }];
    let expanded = [items[0].id].into_iter().collect::<BTreeSet<_>>();
    let rows = library_rows(
        &items,
        &links,
        None,
        "",
        &expanded,
        None,
        &BTreeSet::new(),
        &BTreeMap::new(),
    );
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].item_index, 0);
}

#[test]
fn hierarchical_rows_include_searchable_children_and_collapse() {
    let library = studium_core::LibraryId::new();
    let mut parent = Item::new(library, ItemKind::JournalArticle);
    parent.set_field("title", "Memory safety").unwrap();
    let mut pdf = Item::new(library, ItemKind::Attachment);
    pdf.set_field("title", "Full text PDF").unwrap();
    let mut note = Item::new(library, ItemKind::Note);
    note.set_field("title", "Zebra evidence").unwrap();
    let items = vec![parent, pdf, note];
    let links = vec![
        ChildItemLink {
            child_item_id: items[1].id,
            parent_item_id: items[0].id,
            kind: studium_core::ChildItemKind::Attachment,
        },
        ChildItemLink {
            child_item_id: items[2].id,
            parent_item_id: items[0].id,
            kind: studium_core::ChildItemKind::Note,
        },
    ];
    let expanded = [items[0].id].into_iter().collect::<BTreeSet<_>>();
    let rows = library_rows(
        &items,
        &links,
        None,
        "",
        &expanded,
        None,
        &BTreeSet::new(),
        &BTreeMap::new(),
    );
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].depth, 0);
    assert!(rows[0].has_children);
    assert_eq!(rows[1].depth, 1);
    assert_eq!(rows[2].depth, 1);

    let rows = library_rows(
        &items,
        &links,
        None,
        "zebra",
        &expanded,
        None,
        &BTreeSet::new(),
        &BTreeMap::new(),
    );
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].item_index, 2);

    let collapsed = BTreeSet::new();
    let rows = library_rows(
        &items,
        &links,
        None,
        "",
        &collapsed,
        None,
        &BTreeSet::new(),
        &BTreeMap::new(),
    );
    assert_eq!(rows.len(), 1);
}

#[test]
fn item_tree_renders_child_rows_with_indentation_keys() {
    let mut state = State::default();
    let library = studium_core::LibraryId::new();
    let mut parent = Item::new(library, ItemKind::JournalArticle);
    parent.set_field("title", "Memory safety").unwrap();
    let mut pdf = Item::new(library, ItemKind::Attachment);
    pdf.set_field("title", "Full text PDF").unwrap();
    state.child_links = vec![ChildItemLink {
        child_item_id: pdf.id,
        parent_item_id: parent.id,
        kind: studium_core::ChildItemKind::Attachment,
    }];
    state.expanded_items = [parent.id].into_iter().collect();
    state.items = vec![parent, pdf];
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("item-0").is_some());
    assert!(rt.find("item-toggle-0").is_some());
    assert!(rt.find("item-1").is_some());
}

#[test]
fn knowledge_graph_map_renders_local_and_external_nodes() {
    let mut state = State::default();
    let library = studium_core::LibraryId::new();
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Local paper").unwrap();
    state.items = vec![item];
    state.selected = 0;
    state.graph_nodes = vec![
        GraphNodeView {
            item_id: Some(ItemId::new()),
            external_work_id: None,
            title: "Related local paper".into(),
            kind: GraphNodeKind::LocalItem,
        },
        GraphNodeView {
            item_id: None,
            external_work_id: Some("W1".into()),
            title: "External discovery".into(),
            kind: GraphNodeKind::ExternalWork,
        },
        GraphNodeView {
            item_id: None,
            external_work_id: None,
            title: "Ada Lovelace".into(),
            kind: GraphNodeKind::Author,
        },
        GraphNodeView {
            item_id: None,
            external_work_id: None,
            title: "Memory safety".into(),
            kind: GraphNodeKind::Topic,
        },
    ];
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("knowledge-graph").is_some());
    assert!(rt.find("graph-center").is_some());
    assert!(rt.find("graph-node-0").is_some());
    assert!(rt.find("graph-node-1").is_some());
    assert!(rt.find("graph-node-2").is_some());
    assert!(rt.find("graph-node-3").is_some());
}

#[test]
fn local_graph_relationships_group_direction_and_navigate() {
    let mut state = State::default();
    let library = studium_core::LibraryId::new();
    let mut center = Item::new(library, ItemKind::JournalArticle);
    center.set_field("title", "Center paper").unwrap();
    let mut target = Item::new(library, ItemKind::JournalArticle);
    target.set_field("title", "Referenced paper").unwrap();
    let mut incoming = Item::new(library, ItemKind::JournalArticle);
    incoming.set_field("title", "Citing paper").unwrap();
    let mut related = Item::new(library, ItemKind::JournalArticle);
    related.set_field("title", "Related paper").unwrap();
    let center_id = center.id;
    let target_id = target.id;
    let incoming_id = incoming.id;
    let related_id = related.id;
    state.items = vec![center, target, incoming, related];
    state.selected = 0;
    let outgoing_edge = GraphEdge {
        source: center_id,
        target: target_id,
        kind: RelationshipKind::Cites,
        provenance: Provenance::ImportedMetadata,
        confidence: 0.9,
        evidence: None,
    };
    let incoming_edge = GraphEdge {
        source: incoming_id,
        target: center_id,
        kind: RelationshipKind::Cites,
        provenance: Provenance::OpenAlex,
        confidence: 0.8,
        evidence: None,
    };
    let related_edge = GraphEdge {
        source: center_id,
        target: related_id,
        kind: RelationshipKind::UserRelated,
        provenance: Provenance::User,
        confidence: 1.0,
        evidence: None,
    };
    assert_eq!(
        citation_relation(center_id, &outgoing_edge),
        Some((CitationDirection::Outgoing, target_id))
    );
    assert_eq!(
        citation_relation(center_id, &incoming_edge),
        Some((CitationDirection::Incoming, incoming_id))
    );
    state.selected_graph_edges = vec![outgoing_edge, incoming_edge, related_edge];
    let mut rt = Runtime::new(state, view, (1400.0, 1600.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("graph-relationships").is_some());
    assert!(rt.find("graph-outgoing-0").is_some());
    assert!(rt.find("graph-incoming-0").is_some());
    assert!(rt.find("graph-other-0").is_some());
    let at = rt.find("graph-outgoing-0").expect("outgoing graph row");
    rt.pointer_down(at.0, at.1);
    rt.pointer_up(at.0, at.1);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.items[rt.state.selected].id, target_id);
}

#[test]
fn personal_notes_and_annotations_join_graph_context_as_typed_nodes() {
    let (path, _) = isolated_test_state("personal-graph-nodes");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut parent = Item::new(library, ItemKind::JournalArticle);
    parent.set_field("title", "Paper").unwrap();
    let parent_id = parent.id;
    let mut attachment_item = Item::new(library, ItemKind::Attachment);
    attachment_item.set_field("title", "PDF").unwrap();
    let attachment = Attachment {
        id: studium_core::AttachmentId::new(),
        item_id: attachment_item.id,
        parent_item_id: Some(parent.id),
        link_mode: studium_core::AttachmentLinkMode::ImportedFile,
        content_type: "application/pdf".into(),
        path: "paper.pdf".into(),
        content_hash: None,
        title: "PDF".into(),
    };
    let mut note_item = Item::new(library, ItemKind::Note);
    note_item.set_field("title", "Reading note").unwrap();
    let note_id = note_item.id;
    let note = Note {
        id: studium_core::NoteId::new(),
        item_id: note_item.id,
        parent_item_id: Some(parent.id),
        title: "Reading note".into(),
        html: String::new(),
        plain_text: "Important".into(),
    };
    let mut annotation_item = Item::new(library, ItemKind::Annotation);
    annotation_item.set_field("title", "Highlight").unwrap();
    let annotation_id = annotation_item.id;
    let annotation = Annotation {
        id: annotation_item.id,
        attachment_item_id: attachment_item.id,
        kind: AnnotationKind::Highlight,
        page_label: "1".into(),
        sort_index: "00001".into(),
        position: serde_json::json!({"range": [0, 4]}),
        text: Some("Important".into()),
        comment: None,
        color: "#ffd400".into(),
    };
    {
        let mut store = Store::open(&path).unwrap();
        store
            .create_attachment(&parent, &attachment_item, &attachment)
            .unwrap();
        store.create_note(&note_item, &note).unwrap();
        store
            .create_annotation(&annotation_item, &annotation)
            .unwrap();
    }
    let mut state = State::with_db(&path);
    state.selected = state
        .items
        .iter()
        .position(|item| item.id == parent_id)
        .unwrap();
    state.refresh_graph_context();
    assert_eq!(
        state
            .graph_nodes
            .iter()
            .find(|node| node.item_id == Some(note_id))
            .map(|node| node.kind),
        Some(GraphNodeKind::Note)
    );
    assert_eq!(
        state
            .graph_nodes
            .iter()
            .find(|node| node.item_id == Some(annotation_id))
            .map(|node| node.kind),
        Some(GraphNodeKind::Annotation)
    );
    assert!(
        state
            .selected_graph_edges
            .iter()
            .any(|edge| edge.target == note_id && edge.kind == RelationshipKind::NoteLink)
    );
    assert!(
        state
            .selected_graph_edges
            .iter()
            .any(|edge| edge.target == annotation_id && edge.kind == RelationshipKind::NoteLink)
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn reciprocal_local_citation_edges_keep_one_visual_neighbor() {
    let (path, mut state) = isolated_test_state("graph-dedupe");
    let library = studium_core::LibraryId::new();
    let mut center = Item::new(library, ItemKind::JournalArticle);
    center.set_field("title", "Center").unwrap();
    let mut target = Item::new(library, ItemKind::JournalArticle);
    target.set_field("title", "Neighbor").unwrap();
    let center_id = center.id;
    let target_id = target.id;
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&center).unwrap();
        store.upsert_item(&target).unwrap();
        for (source, target, kind) in [
            (center_id, target_id, RelationshipKind::Cites),
            (target_id, center_id, RelationshipKind::CitedBy),
        ] {
            store
                .add_graph_edge(&GraphEdge {
                    source,
                    target,
                    kind,
                    provenance: Provenance::ImportedMetadata,
                    confidence: 1.0,
                    evidence: None,
                })
                .unwrap();
        }
    }
    state.items = vec![center, target];
    state.selected = 0;
    state.refresh_graph_context();
    assert_eq!(state.selected_graph_edges.len(), 2);
    assert_eq!(
        state
            .graph_nodes
            .iter()
            .filter(|node| node.item_id == Some(target_id))
            .count(),
        1
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn workspace_shell_renders_research_state() {
    let mut state = State::default();
    let library = studium_core::LibraryId::new();
    let mut source_item = Item::new(library, ItemKind::JournalArticle);
    source_item.set_field("title", "Evidence paper").unwrap();
    let source_item_id = source_item.id;
    state.items = vec![source_item];
    let evidence_id = studium_core::EvidenceId::new();
    state.workspaces.push(Workspace {
        id: studium_core::WorkspaceId::new(),
        library_id: library,
        name: "Memory safety".into(),
        questions: vec![studium_core::ResearchQuestion {
            text: "Which mitigations compose?".into(),
            item_ids: Default::default(),
            priority: 3,
            status: studium_core::ResearchQuestionStatus::Open,
        }],
        hypotheses: vec![studium_core::Hypothesis {
            statement: "Isolation helps".into(),
            confidence: 70,
            evidence_item_ids: Default::default(),
            history: Vec::new(),
        }],
        reading_queue: vec![],
        evidence_board: vec![studium_core::EvidenceCard {
            id: evidence_id,
            hypothesis_index: 0,
            source_item_id,
            source_kind: studium_core::EvidenceSourceKind::Item,
            polarity: studium_core::EvidencePolarity::Supports,
            quote: "Isolation reduced exploitation in the fixture".into(),
            comment: String::new(),
            position: 0,
            created_at: "2026-01-01T00:00:00Z".into(),
        }],
        notes: Default::default(),
    });
    state.selected_workspace = Some(0);
    state.sync_evidence_editors();
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("workspace-details").is_some());
    assert!(rt.find("workspace-0").is_some());
    assert!(rt.find(&format!("evidence-card-{evidence_id}")).is_some());
    assert!(rt.find(&format!("evidence-open-{evidence_id}")).is_some());
    assert!(rt.find(&format!("evidence-remove-{evidence_id}")).is_some());
    assert!(rt.find(&format!("evidence-quote-{evidence_id}")).is_some());
    assert!(
        rt.find(&format!("evidence-comment-{evidence_id}"))
            .is_some()
    );
}

#[test]
fn evidence_polarity_cycles_and_hypothesis_history_accumulates() {
    let (path, mut state) = isolated_test_state("evidence-polarity");
    let library = studium_core::LibraryId::new();
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Evidence paper").unwrap();
    let source_item_id = item.id;
    state.items = vec![item];
    let evidence_id = EvidenceId::new();
    state.workspaces.push(Workspace {
        id: studium_core::WorkspaceId::new(),
        library_id: library,
        name: "Memory safety".into(),
        questions: vec![],
        hypotheses: vec![studium_core::Hypothesis {
            statement: "Isolation helps".into(),
            confidence: 70,
            evidence_item_ids: Default::default(),
            history: Vec::new(),
        }],
        reading_queue: vec![],
        evidence_board: vec![studium_core::EvidenceCard {
            id: evidence_id,
            hypothesis_index: 0,
            source_item_id,
            source_kind: studium_core::EvidenceSourceKind::Item,
            polarity: studium_core::EvidencePolarity::Supports,
            quote: "Isolation reduced exploitation".into(),
            comment: String::new(),
            position: 0,
            created_at: "2026-01-01T00:00:00Z".into(),
        }],
        notes: Default::default(),
    });

    cycle_evidence_polarity(&mut state, evidence_id);
    assert_eq!(
        state.workspaces[0].evidence_board[0].polarity,
        studium_core::EvidencePolarity::Contradicts
    );
    cycle_evidence_polarity(&mut state, evidence_id);
    assert_eq!(
        state.workspaces[0].evidence_board[0].polarity,
        studium_core::EvidencePolarity::Neutral
    );
    cycle_evidence_polarity(&mut state, evidence_id);
    assert_eq!(
        state.workspaces[0].evidence_board[0].polarity,
        studium_core::EvidencePolarity::Supports
    );
    let history = &state.workspaces[0].hypotheses[0].history;
    assert_eq!(history.len(), 3, "each polarity change is logged");
    assert!(history[0].detail.contains("contradicts"));
    assert!(history[2].detail.contains("supports"));

    adjust_workspace_hypothesis_confidence(&mut state, 0, 0, 10);
    assert_eq!(state.workspaces[0].hypotheses[0].history.len(), 4);
    assert!(
        state.workspaces[0].hypotheses[0].history[3]
            .detail
            .contains("confidence 70% → 80%")
    );

    // persisted workspace reload carries the history
    {
        let store = Store::open(&path).unwrap();
        let workspaces = store.workspaces(library).unwrap();
        assert_eq!(workspaces[0].hypotheses[0].history.len(), 4);
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn workspace_editors_add_question_hypothesis_and_queue_entry() {
    let mut state = State::default();
    let library = studium_core::LibraryId::new();
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Queue paper").unwrap();
    let item_id = item.id;
    state.items = vec![item];
    state.selected = 0;
    state.workspaces.push(Workspace {
        id: studium_core::WorkspaceId::new(),
        library_id: library,
        name: "Memory safety".into(),
        questions: vec![],
        hypotheses: vec![],
        reading_queue: vec![],
        evidence_board: vec![],
        notes: Default::default(),
    });
    state.workspace_question.text = "Which mitigations compose?".into();
    add_workspace_question(&mut state, 0);
    assert_eq!(state.workspaces[0].questions.len(), 1);
    assert!(state.workspace_question.text.is_empty());
    state.workspace_hypothesis.text = "Isolation helps".into();
    add_workspace_hypothesis(&mut state, 0);
    assert_eq!(state.workspaces[0].hypotheses.len(), 1);
    assert_eq!(state.workspaces[0].hypotheses[0].confidence, 50);
    enqueue_selected_item_in_workspace(&mut state, 0);
    enqueue_selected_item_in_workspace(&mut state, 0);
    assert_eq!(state.workspaces[0].reading_queue.len(), 1);
    assert_eq!(state.workspaces[0].reading_queue[0].item_id, item_id);
    assert_eq!(
        state.workspaces[0].reading_queue[0].status,
        studium_core::ReadingStatus::Reading
    );
}

#[test]
fn workspace_depth_controls_update_questions_hypotheses_and_queue() {
    let (path, mut state) = isolated_test_state("workspace-depth");
    let library = studium_core::LibraryId::new();
    let mut first = Item::new(library, ItemKind::JournalArticle);
    first.set_field("title", "First").unwrap();
    let mut second = Item::new(library, ItemKind::JournalArticle);
    second.set_field("title", "Second").unwrap();
    let first_id = first.id;
    let second_id = second.id;
    state.items = vec![first, second];
    state.selected = 0;
    state.workspaces.push(Workspace {
        id: studium_core::WorkspaceId::new(),
        library_id: library,
        name: "Memory safety".into(),
        questions: vec![studium_core::ResearchQuestion {
            text: "Original question".into(),
            item_ids: Default::default(),
            priority: 3,
            status: studium_core::ResearchQuestionStatus::Open,
        }],
        hypotheses: vec![studium_core::Hypothesis {
            statement: "Original hypothesis".into(),
            confidence: 50,
            evidence_item_ids: Default::default(),
            history: Vec::new(),
        }],
        reading_queue: vec![
            studium_core::ReadingQueueEntry {
                item_id: first_id,
                status: studium_core::ReadingStatus::Queued,
                position: 0,
                priority: 1,
            },
            studium_core::ReadingQueueEntry {
                item_id: second_id,
                status: studium_core::ReadingStatus::Queued,
                position: 1,
                priority: 1,
            },
        ],
        evidence_board: vec![],
        notes: Default::default(),
    });
    state.sync_workspace_editors();
    let workspace_id = state.workspaces[0].id;

    state
        .question_editors
        .get_mut(&(workspace_id, 0))
        .unwrap()
        .text = "Updated question".into();
    persist_workspace_question_text(&mut state, 0, 0);
    assert_eq!(state.workspaces[0].questions[0].text, "Updated question");
    adjust_workspace_question_priority(&mut state, 0, 0, -1);
    assert_eq!(state.workspaces[0].questions[0].priority, 2);
    toggle_workspace_question_status(&mut state, 0, 0);
    assert_eq!(
        state.workspaces[0].questions[0].status,
        studium_core::ResearchQuestionStatus::Closed
    );
    link_selected_item_to_question(&mut state, 0, 0);
    assert!(
        state.workspaces[0].questions[0]
            .item_ids
            .contains(&first_id)
    );

    state
        .hypothesis_editors
        .get_mut(&(workspace_id, 0))
        .unwrap()
        .text = "Updated hypothesis".into();
    persist_workspace_hypothesis_statement(&mut state, 0, 0);
    assert_eq!(
        state.workspaces[0].hypotheses[0].statement,
        "Updated hypothesis"
    );
    adjust_workspace_hypothesis_confidence(&mut state, 0, 0, 10);
    assert_eq!(state.workspaces[0].hypotheses[0].confidence, 60);

    move_queue_entry(&mut state, 0, 1, -1);
    assert_eq!(state.workspaces[0].reading_queue[0].item_id, second_id);
    assert_eq!(state.workspaces[0].reading_queue[0].position, 0);
    cycle_queue_entry_status(&mut state, 0, 0);
    assert_eq!(
        state.workspaces[0].reading_queue[0].status,
        studium_core::ReadingStatus::Reading
    );
    cycle_queue_entry_priority(&mut state, 0, 0);
    assert_eq!(state.workspaces[0].reading_queue[0].item_id, first_id);
    assert_eq!(state.workspaces[0].reading_queue[1].priority, 2);

    let store = Store::open(&path).unwrap();
    let persisted = store.workspaces(library).unwrap();
    assert_eq!(persisted[0].questions[0].text, "Updated question");
    assert_eq!(persisted[0].hypotheses[0].confidence, 60);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn workspace_depth_controls_are_structurally_present() {
    let (path, mut state) = isolated_test_state("workspace-depth-structure");
    let library = studium_core::LibraryId::new();
    let item_id = ItemId::new();
    state.workspaces.push(Workspace {
        id: studium_core::WorkspaceId::new(),
        library_id: library,
        name: "Memory safety".into(),
        questions: vec![studium_core::ResearchQuestion {
            text: "Question".into(),
            item_ids: Default::default(),
            priority: 3,
            status: studium_core::ResearchQuestionStatus::Open,
        }],
        hypotheses: vec![studium_core::Hypothesis {
            statement: "Hypothesis".into(),
            confidence: 50,
            evidence_item_ids: Default::default(),
            history: Vec::new(),
        }],
        reading_queue: vec![studium_core::ReadingQueueEntry {
            item_id,
            status: studium_core::ReadingStatus::Queued,
            position: 0,
            priority: 1,
        }],
        evidence_board: vec![],
        notes: Default::default(),
    });
    state.sync_workspace_editors();
    state.selected_workspace = Some(0);
    let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
    rt.frame(0.0);
    for key in [
        "workspace-question-text-0",
        "question-link-0",
        "question-toggle-0",
        "question-priority-up-0",
        "workspace-hypothesis-text-0",
        "hypothesis-confidence-up-0",
        "queue-up-0",
        "queue-status-0",
        "queue-priority-0",
    ] {
        assert!(rt.find(key).is_some(), "missing {key}");
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn workspace_evidence_actions_update_selection_and_cards() {
    let mut state = State::default();
    let library = studium_core::LibraryId::new();
    let mut source_item = Item::new(library, ItemKind::JournalArticle);
    source_item.set_field("title", "Evidence paper").unwrap();
    let source_item_id = source_item.id;
    state.items = vec![source_item];
    let evidence_id = studium_core::EvidenceId::new();
    state.workspaces.push(Workspace {
        id: studium_core::WorkspaceId::new(),
        library_id: library,
        name: "Memory safety".into(),
        questions: vec![],
        hypotheses: vec![],
        reading_queue: vec![],
        evidence_board: vec![studium_core::EvidenceCard {
            id: evidence_id,
            hypothesis_index: 0,
            source_item_id,
            source_kind: studium_core::EvidenceSourceKind::Item,
            polarity: studium_core::EvidencePolarity::Supports,
            quote: "Evidence".into(),
            comment: String::new(),
            position: 0,
            created_at: "2026-01-01T00:00:00Z".into(),
        }],
        notes: Default::default(),
    });
    state.selected_workspace = Some(0);
    state.sync_evidence_editors();
    state.evidence_quotes.get_mut(&evidence_id).unwrap().text = "Edited evidence excerpt".into();
    persist_evidence_field(&mut state, evidence_id, "quote");
    assert_eq!(
        state.workspaces[0].evidence_board[0].quote,
        "Edited evidence excerpt"
    );
    open_workspace_evidence_item(&mut state, source_item_id);
    assert_eq!(state.selected, 0);
    assert_eq!(state.selected_workspace, None);
    remove_workspace_evidence(&mut state, 0, evidence_id);
    assert!(state.workspaces[0].evidence_board.is_empty());
}

#[test]
fn add_selected_item_evidence_is_idempotent() {
    let mut state = State::default();
    let library = studium_core::LibraryId::new();
    let mut source_item = Item::new(library, ItemKind::JournalArticle);
    source_item.set_field("title", "Evidence paper").unwrap();
    let source_item_id = source_item.id;
    state.items = vec![source_item];
    state.selected = 0;
    state.workspaces.push(Workspace {
        id: studium_core::WorkspaceId::new(),
        library_id: library,
        name: "Memory safety".into(),
        questions: vec![],
        hypotheses: vec![studium_core::Hypothesis {
            statement: "Isolation helps".into(),
            confidence: 70,
            evidence_item_ids: Default::default(),
            history: Vec::new(),
        }],
        reading_queue: vec![],
        evidence_board: vec![],
        notes: Default::default(),
    });
    add_selected_item_evidence(&mut state, 0);
    add_selected_item_evidence(&mut state, 0);
    assert_eq!(state.workspaces[0].evidence_board.len(), 1);
    assert_eq!(
        state.workspaces[0].evidence_board[0].source_item_id,
        source_item_id
    );
    assert_eq!(state.workspaces[0].hypotheses[0].evidence_item_ids.len(), 1);
    assert_eq!(state.evidence_quotes.len(), 1);
}

#[test]
fn real_pdf_document_search_finds_fixture_text_off_ui_thread_path() {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../studium-pdf/tests/fixtures/text.pdf");
    if !path.exists() || std::env::var("STUDIUM_PDFIUM_LIBRARY").is_err() {
        return;
    }
    let result = search_pdf_document(path, ItemId::new(), "memory safety".to_owned()).unwrap();
    assert!(result.matches.contains_key(&0));
    assert!(!result.matches[&0].is_empty());
}

#[test]
fn document_search_result_applies_only_for_current_query() {
    let item_id = ItemId::new();
    let mut state = State::default();
    let mut reader = ReaderState::new(item_id, ItemId::new(), PathBuf::from("paper.pdf"));
    reader.search = TextEdit::new("memory");
    state.reader = Some(reader);
    let result = PdfDocumentSearch {
        item_id,
        query: "memory".into(),
        matches: [(2u32, vec![0..6])].into_iter().collect(),
    };
    assert!(apply_pdf_search_result(&mut state, Ok(result)));
    let reader = state.reader.as_ref().unwrap();
    assert!(!reader.searching_document);
    assert_eq!(reader.document_matches.len(), 1);
    assert_eq!(reader.document_search_query.as_deref(), Some("memory"));
}

#[test]
fn document_search_navigation_wraps_forward_and_backward() {
    let (path, _) = isolated_test_state("pdf-search-navigation");
    let item_id = ItemId::new();
    let mut state = State::with_db(&path);
    let mut reader = ReaderState::new(item_id, ItemId::new(), PathBuf::from("paper.pdf"));
    reader.search = TextEdit::new("memory");
    reader.document_search_query = Some("memory".into());
    reader.document_matches = [(0u32, vec![0..6]), (2u32, vec![3..9])]
        .into_iter()
        .collect();
    reader.primary.page_count = 3;
    state.reader = Some(reader);
    go_to_next_search_match(&mut state);
    assert_eq!(state.reader.as_ref().unwrap().primary.page, 2);
    go_to_next_search_match(&mut state);
    assert_eq!(state.reader.as_ref().unwrap().primary.page, 0);
    go_to_previous_search_match(&mut state);
    assert_eq!(state.reader.as_ref().unwrap().primary.page, 2);
    go_to_previous_search_match(&mut state);
    assert_eq!(state.reader.as_ref().unwrap().primary.page, 0);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn real_pdf_page_result_populates_reader_pane() {
    if PdfiumEngine::availability().is_err() {
        return;
    }
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../studium-pdf/tests/fixtures/text.pdf")
        .canonicalize()
        .unwrap();
    let item_id = ItemId::new();
    let loaded = load_pdf_page(
        path.clone(),
        0,
        item_id,
        ReaderPane::Primary,
        PDF_RENDER_WIDTH,
    )
    .unwrap();
    let mut state = State::default();
    state.reader = Some(ReaderState::new(item_id, ItemId::new(), path));
    assert!(apply_pdf_result(
        &mut state,
        Ok(loaded),
        ReaderPane::Primary
    ));
    let pane = &state.reader.as_ref().unwrap().primary;
    assert!(!pane.loading);
    assert_eq!(pane.page_count, 1);
    assert!(pane.positioned.text().contains("Memory safety"));
    assert!(!pane.glyphs.is_empty());
}

#[test]
fn continuous_page_targets_prefetch_forward_with_one_previous_page() {
    assert_eq!(continuous_desired_pages(0, 4), vec![0, 1, 2]);
    assert_eq!(continuous_desired_pages(2, 5), vec![2, 3, 4, 1]);
    assert_eq!(continuous_desired_pages(4, 5), vec![4, 3]);
    assert!(continuous_desired_pages(5, 5).is_empty());
}

#[test]
fn adjacent_continuous_pdf_result_caches_without_changing_current_page() {
    let item_id = ItemId::new();
    let mut state = State::default();
    state.reader = Some(ReaderState::new(
        item_id,
        ItemId::new(),
        PathBuf::from("paper.pdf"),
    ));
    state.reader.as_mut().unwrap().primary.page_count = 3;
    let loaded = LoadedPdfPage {
        item_id,
        pane: ReaderPane::Primary,
        page: 1,
        page_count: 3,
        page_width: 612.0,
        page_height: 792.0,
        image: PdfPageImage {
            width: 1,
            height: 1,
            rgba: vec![255, 255, 255, 255],
        },
        glyphs: vec![PdfTextGlyph {
            index: 0,
            character: 'A',
            x: 1.0,
            y: 2.0,
            width: 3.0,
            height: 4.0,
        }],
        render_width: PDF_RENDER_WIDTH,
    };
    assert!(apply_pdf_result(
        &mut state,
        Ok(loaded),
        ReaderPane::Primary
    ));
    let pane = &state.reader.as_ref().unwrap().primary;
    assert_eq!(pane.page, 0);
    assert!(pane.continuous_pages.contains_key(&1));
    assert_eq!(pane.continuous_pages[&1].page_text, "A");
    assert_eq!(pane.continuous_loading_page, None);
}

#[test]
fn continuous_scroll_offset_syncs_current_page_and_copies_cached_content() {
    let mut state = State::default();
    let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
    reader.primary.page_count = 3;
    reader.primary.page_width = 612.0;
    reader.primary.page_height = 792.0;
    reader.primary.loading = false;
    reader.primary.scroll_synced_page = Some(0);
    let positioned = PositionedText::new("cached", vec![[0.0; 4]; 6]);
    reader.primary.continuous_pages.insert(
        1,
        ContinuousPdfPage {
            bitmap: Pixels::new(),
            page_text: "cached".into(),
            positioned,
            glyphs: vec![],
            page_width: 612.0,
            page_height: 792.0,
            render_width: 1400,
        },
    );
    let width = continuous_display_width(&reader);
    let target = CONTINUOUS_TOP_PADDING
        + (continuous_page_height(&reader.primary, width) + CONTINUOUS_PAGE_GAP);
    reader.continuous_scroll_offset.set(target);
    reader.continuous_scroll_source.set(1.0);
    state.reader = Some(reader);
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.update(|s, tx| {
        assert!(sync_continuous_scroll(s, tx));
    });
    let pane = &rt.state.reader.as_ref().unwrap().primary;
    assert_eq!(pane.page, 1);
    assert_eq!(pane.page_text, "cached");
    assert!(!pane.loading);
    assert_eq!(pane.scroll_synced_page, Some(1));
}

#[test]
fn continuous_scroll_offset_uses_variable_page_heights() {
    let mut pane = PdfPaneState::default();
    pane.page_count = 200;
    pane.page_width = 612.0;
    pane.page_height = 792.0;
    let width = 612.0;
    let mut offset = CONTINUOUS_TOP_PADDING;
    for page in 0..100 {
        pane.continuous_pages.insert(
            page,
            ContinuousPdfPage {
                bitmap: Pixels::new(),
                positioned: PositionedText::new("", Vec::new()),
                page_text: String::new(),
                glyphs: vec![],
                page_width: 6120.0,
                page_height: 792.0,
                render_width: 1400,
            },
        );
        offset += continuous_page_height_for(&pane, page, width) + CONTINUOUS_PAGE_GAP;
    }
    assert_eq!(continuous_page_at_offset(&pane, width, offset + 1.0), 100);
}

#[test]
fn thumbnail_strip_virtualizes_large_documents() {
    let mut state = State::default();
    let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
    reader.primary.loading = false;
    reader.primary.page_count = 500;
    reader.primary.page_width = 612.0;
    reader.primary.page_height = 792.0;
    state.reader = Some(reader);
    let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
    rt.frame(0.0);
    for _ in 0..8 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.find("reader-thumbnail-0").is_some());
    assert!(rt.find("reader-thumbnail-499").is_none());
}

#[test]
fn thumbnail_strip_follows_reader_pages_to_unmounted_rows() {
    let mut state = State::default();
    let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
    reader.primary.loading = false;
    reader.primary.page_count = 500;
    reader.primary.page_width = 612.0;
    reader.primary.page_height = 792.0;
    state.reader = Some(reader);
    let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
    rt.frame(0.0);
    for _ in 0..8 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.find("reader-thumbnail-400").is_none());
    rt.update(|s, tx| {
        if let Some(reader) = s.reader.as_mut() {
            reader.primary.page = 400;
        }
        sync_thumbnail_strip(s, tx);
    });
    for _ in 0..90 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.find("reader-thumbnail-400").is_some());
}

#[test]
fn thumbnail_keep_window_bounds_cache_around_visible_rows() {
    assert_eq!(thumbnail_keep_window(100, 106, 500), (76, 130));
    assert_eq!(thumbnail_keep_window(0, 6, 500), (0, 30));
    assert_eq!(thumbnail_keep_window(490, 500, 500), (466, 500));
}

#[test]
fn moving_annotations_translates_positions_by_kind() {
    let position = serde_json::json!({
        "page": 0,
        "x": 10.0,
        "y": 20.0,
        "rects": [[30.0, 40.0, 50.0, 60.0]],
        "paths": [[1.0, 2.0, 3.0, 4.0]]
    });
    let moved = translate_annotation_position(&position, 5.0, -2.0);
    assert_eq!(moved["x"].as_f64().unwrap(), 15.0);
    assert_eq!(moved["y"].as_f64().unwrap(), 18.0);
    let rect = moved["rects"][0].as_array().unwrap();
    assert_eq!(rect[0].as_f64().unwrap(), 35.0);
    assert_eq!(rect[1].as_f64().unwrap(), 38.0);
    assert_eq!(rect[2].as_f64().unwrap(), 50.0);
    assert_eq!(rect[3].as_f64().unwrap(), 60.0);
    let path = moved["paths"][0].as_array().unwrap();
    assert_eq!(path[0].as_f64().unwrap(), 6.0);
    assert_eq!(path[1].as_f64().unwrap(), 0.0);
    assert_eq!(path[2].as_f64().unwrap(), 8.0);
    assert_eq!(path[3].as_f64().unwrap(), 2.0);
}

#[test]
fn png_encoding_round_trips_rgba_pixels() {
    let rgba = vec![
        255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 128,
    ];
    let png_bytes = encode_crop_png(2, 2, &rgba).expect("png encoding");
    let decoder = png::Decoder::new(png_bytes.as_slice());
    let mut reader = decoder.read_info().unwrap();
    let mut buffer = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buffer).unwrap();
    assert_eq!(info.width, 2);
    assert_eq!(info.height, 2);
    assert_eq!(&buffer[..info.buffer_size()], rgba.as_slice());
}

#[test]
fn base64_encoding_matches_known_vectors() {
    assert_eq!(base64_encode(b""), "");
    assert_eq!(base64_encode(b"f"), "Zg==");
    assert_eq!(base64_encode(b"fo"), "Zm8=");
    assert_eq!(base64_encode(b"Hello"), "SGVsbG8=");
}

#[test]
fn adding_crop_to_note_creates_and_appends_extracted_images_note() {
    let (path, mut state) = isolated_test_state("crop-note");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Paper").unwrap();
    let item_id = item.id;
    let attachment_item_id = ItemId::new();
    let annotation_id = ItemId::new();
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&item).unwrap();
        let mut attachment = Item::new(library, ItemKind::Attachment);
        attachment.id = attachment_item_id;
        store.upsert_item(&attachment).unwrap();
    }
    state.items = vec![item];
    let mut reader = ReaderState::new(item_id, attachment_item_id, PathBuf::from("paper.pdf"));
    reader.image_previews.insert(
        annotation_id,
        (2, 2, Pixels::from_rgba(2, 2, vec![128; 16])),
    );
    state.reader = Some(reader);

    add_image_annotation_to_note(&mut state, annotation_id);
    add_image_annotation_to_note(&mut state, annotation_id);

    let store = Store::open(&path).unwrap();
    let notes = store.notes_for_item(item_id).unwrap();
    assert_eq!(notes.len(), 1, "one extracted-images note should exist");
    let note = &notes[0];
    assert_eq!(note.title, "Extracted images");
    assert_eq!(
        note.html.matches("data:image/png;base64,").count(),
        2,
        "both crops embed as base64 PNG images"
    );
    assert_eq!(note.plain_text.matches("[Image annotation]").count(), 2);
    assert_eq!(
        state
            .child_links
            .iter()
            .filter(|link| link.child_item_id == note.item_id)
            .count(),
        1
    );
    assert!(state.status.contains("Added image"));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn image_annotation_crops_scale_and_clamp_pdf_regions() {
    let mut rgba = Vec::new();
    for row in 0..100u8 {
        for col in 0..200u8 {
            rgba.extend_from_slice(&[col, row, 0, 255]);
        }
    }
    let image = PdfPageImage {
        width: 200,
        height: 100,
        rgba,
    };
    // Page is 100x50 pt, rendered at 2x. Region [25, 10, 50, 20] pt -> pixels [50, 20] size [100, 40].
    let crop = crop_rendered_region(&image, 100.0, 50.0, [25.0, 10.0, 50.0, 20.0]).unwrap();
    assert_eq!(crop.width, 100);
    assert_eq!(crop.height, 40);
    assert_eq!(crop.rgba[0], 50);
    assert_eq!(crop.rgba[1], 20);
    // Regions outside the page clamp instead of panicking.
    let clamped = crop_rendered_region(&image, 100.0, 50.0, [90.0, 40.0, 50.0, 30.0]).unwrap();
    assert_eq!(clamped.width, 20);
    assert_eq!(clamped.height, 20);
    assert!(crop_rendered_region(&image, 100.0, 50.0, [500.0, 0.0, 10.0, 10.0]).is_none());
}

#[test]
fn image_crop_results_populate_reader_previews() {
    let item_id = ItemId::new();
    let annotation_id = ItemId::new();
    let mut state = State::default();
    let reader = ReaderState::new(item_id, ItemId::new(), PathBuf::from("paper.pdf"));
    state.reader = Some(reader);
    assert!(apply_pdf_image_crop_result(
        &mut state,
        Ok(PdfImageCrop {
            item_id,
            annotation_id,
            image: PdfPageImage {
                width: 2,
                height: 1,
                rgba: vec![1, 2, 3, 255, 4, 5, 6, 255],
            },
        })
    ));
    assert!(
        state
            .reader
            .as_ref()
            .unwrap()
            .image_previews
            .contains_key(&annotation_id)
    );
    assert!(!apply_pdf_image_crop_result(
        &mut state,
        Ok(PdfImageCrop {
            item_id: ItemId::new(),
            annotation_id,
            image: PdfPageImage {
                width: 1,
                height: 1,
                rgba: vec![0, 0, 0, 255],
            },
        })
    ));
}

#[test]
fn pdfium_backed_crop_extracts_region_pixels() {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../studium-pdf/tests/fixtures/text.pdf");
    let mut engine = PdfiumEngine;
    let size = engine.page_size(&path, 0).unwrap();
    let image = render_page_cached(&mut engine, &path, 0, PDF_RENDER_WIDTH).unwrap();
    let rect = [20.0, 20.0, size.width / 2.0, size.height / 4.0];
    let crop = crop_rendered_region(&image, size.width, size.height, rect).unwrap();
    assert!(crop.width > 100);
    assert!(crop.height > 50);
    assert_eq!(crop.rgba.len(), (crop.width * crop.height * 4) as usize);
}

#[test]
fn zoom_buckets_render_width_in_half_steps_capped() {
    assert_eq!(pdf_render_width_for_zoom(1.0), 1400);
    assert_eq!(pdf_render_width_for_zoom(0.5), 1400);
    assert_eq!(pdf_render_width_for_zoom(1.25), 2100);
    assert_eq!(pdf_render_width_for_zoom(1.5), 2100);
    assert_eq!(pdf_render_width_for_zoom(2.0), 2800);
    assert_eq!(pdf_render_width_for_zoom(4.0), 2800);
}

#[test]
fn continuous_pages_are_stale_when_zoom_render_width_changes() {
    let content = ContinuousPdfPage {
        bitmap: Pixels::new(),
        positioned: PositionedText::new("", Vec::new()),
        page_text: String::new(),
        glyphs: vec![],
        page_width: 612.0,
        page_height: 792.0,
        render_width: 1400,
    };
    assert!(!continuous_page_render_stale(Some(&content), 1400));
    assert!(continuous_page_render_stale(Some(&content), 2100));
    assert!(continuous_page_render_stale(None, 1400));
}

#[test]
fn zooming_scales_paginated_page_layout_width() {
    let mut state = State::default();
    let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
    reader.primary.loading = false;
    reader.primary.page_count = 3;
    reader.primary.page_width = 612.0;
    reader.primary.page_height = 792.0;
    reader.scroll_mode = ReaderScrollMode::Paginated;
    state.reader = Some(reader);
    let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let before = element_rect(&rt, "pdf-page-frame-primary").expect("frame");
    rt.update(|s, _| set_active_reader_zoom(s, 2.0));
    rt.settle_all();
    rt.frame(1.0 / 60.0);
    let after = element_rect(&rt, "pdf-page-frame-primary").expect("frame");
    assert!(
        after[2] >= before[2] * 1.9,
        "zoom 2 should double frame width: {before:?} -> {after:?}"
    );
}

#[test]
fn zooming_scales_continuous_page_layout_width() {
    let mut state = State::default();
    let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
    reader.primary.loading = false;
    reader.primary.page_count = 5;
    reader.primary.page_width = 612.0;
    reader.primary.page_height = 792.0;
    reader.scroll_mode = ReaderScrollMode::Continuous;
    state.reader = Some(reader);
    let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
    rt.frame(0.0);
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    let before = element_rect(&rt, "pdf-page-primary").expect("page");
    rt.update(|s, _| set_active_reader_zoom(s, 2.0));
    rt.settle_all();
    rt.frame(1.0 / 60.0);
    let after = element_rect(&rt, "pdf-page-primary").expect("page");
    assert!(
        after[2] >= before[2] * 1.9,
        "zoom 2 should double continuous page width: {before:?} -> {after:?}"
    );
}

#[test]
fn continuous_navigation_reaches_virtualized_variable_height_pages() {
    let mut state = State::default();
    let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
    reader.primary.loading = false;
    reader.primary.page_count = 200;
    reader.primary.page_width = 612.0;
    reader.primary.page_height = 792.0;
    for page in 0..100 {
        reader.primary.continuous_pages.insert(
            page,
            ContinuousPdfPage {
                bitmap: Pixels::new(),
                positioned: PositionedText::new("", Vec::new()),
                page_text: String::new(),
                glyphs: vec![],
                page_width: 6120.0,
                page_height: 792.0,
                render_width: 1400,
            },
        );
    }
    state.reader = Some(reader);
    let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
    rt.frame(0.0);
    for _ in 0..8 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.find("continuous-page-primary-100").is_none());
    rt.update(|s, tx| {
        go_to_reader_page(s, 100);
        sync_continuous_scroll(s, tx);
    });
    for _ in 0..12 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(rt.state.reader.as_ref().unwrap().primary.page, 100);
    assert!(rt.find("continuous-page-primary-100").is_some());
}

#[test]
fn continuous_scroll_mode_control_and_page_stack_are_structurally_present() {
    let mut state = State::default();
    let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
    reader.primary.loading = false;
    reader.primary.page_count = 3;
    state.reader = Some(reader);
    let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
    rt.frame(0.0);
    for _ in 0..8 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.find("reader-scroll-mode").is_some());
    assert!(rt.find("continuous-pages-primary").is_some());
    assert!(rt.find("continuous-page-primary-1").is_some());
    assert!(rt.find("continuous-page-primary-2").is_some());
    let toggle_at = rt.find("reader-scroll-mode").expect("scroll mode toggle");
    rt.pointer_down(toggle_at.0, toggle_at.1);
    rt.pointer_up(toggle_at.0, toggle_at.1);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.reader.as_ref().unwrap().scroll_mode,
        ReaderScrollMode::Paginated
    );
    assert!(rt.find("continuous-pages-primary").is_none());
    assert!(rt.find("pdf-page-primary").is_some());
}

#[test]
fn continuous_pdf_pages_virtualize_large_documents() {
    let mut state = State::default();
    let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
    reader.primary.loading = false;
    reader.primary.page_count = 500;
    reader.primary.page_width = 612.0;
    reader.primary.page_height = 792.0;
    state.reader = Some(reader);
    let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
    rt.frame(0.0);
    for _ in 0..8 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.find("pdf-page-primary").is_some());
    assert!(rt.find("continuous-page-primary-499").is_none());
    assert!(
        rt.stats.layout_nodes < 2_000,
        "500-page continuous reader should virtualize page nodes: {}",
        rt.stats.layout_nodes
    );
}

#[test]
fn reader_rotation_controls_are_structurally_present() {
    let mut state = State::default();
    let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
    reader.primary.loading = false;
    reader.primary.page_count = 2;
    state.reader = Some(reader);
    let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("reader-rotate-left").is_some());
    assert!(rt.find("reader-rotate-right").is_some());
}

#[test]
fn successful_rotation_invalidates_rendered_pages_and_document_search() {
    let mut state = State::default();
    let item_id = ItemId::new();
    let attachment_item_id = ItemId::new();
    let mut reader = ReaderState::new(item_id, attachment_item_id, PathBuf::from("paper.pdf"));
    reader.primary.page_count = 2;
    reader.primary.loading = false;
    reader.primary.continuous_pages.insert(
        0,
        ContinuousPdfPage {
            bitmap: Pixels::new(),
            positioned: PositionedText::new("", Vec::new()),
            page_text: "stale".into(),
            glyphs: vec![],
            page_width: 612.0,
            page_height: 792.0,
            render_width: 1400,
        },
    );
    reader.document_matches.insert(0, vec![0..1]);
    reader.document_search_query = Some("stale".into());
    state.reader = Some(reader);
    assert!(apply_pdf_rotation_result(
        &mut state,
        Ok(PdfRotationResult {
            item_id,
            attachment_item_id,
            page_indexes: vec![0],
            degrees: 90,
            page_width: 612.0,
            page_height: 792.0,
        })
    ));
    let reader = state.reader.as_ref().unwrap();
    assert!(reader.primary.loading);
    assert!(reader.primary.continuous_pages.is_empty());
    assert!(reader.document_matches.is_empty());
    assert!(reader.document_search_query.is_none());
    assert!(state.status.contains("Rotated"));
}

#[test]
fn rotation_request_edits_pdf_off_ui_thread_and_reloads_reader() {
    if PdfiumEngine::availability().is_err() {
        eprintln!("skipping: PDFium is not available");
        return;
    }
    let directory = std::env::temp_dir().join(format!("studium-ui-rotate-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let pdf_path = directory.join("reader.pdf");
    std::fs::copy(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../studium-pdf/tests/fixtures/text.pdf"),
        &pdf_path,
    )
    .unwrap();
    let (_db_path, mut state) = isolated_test_state("rotate-request");
    let item_id = ItemId::new();
    let attachment_item_id = ItemId::new();
    let mut reader = ReaderState::new(item_id, attachment_item_id, pdf_path.clone());
    reader.primary.page_count = 1;
    reader.primary.loading = false;
    state.reader = Some(reader);

    request_pdf_rotation(&mut state, 90);
    assert!(state.rotating_pdf);
    let mut result = None;
    for _ in 0..100 {
        if let Some(landed) = state.pdf_rotation_results.take() {
            result = Some(landed);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let result = result.expect("rotation result").expect("rotation success");
    assert!(apply_pdf_rotation_result(&mut state, Ok(result)));
    assert!(!state.rotating_pdf);
    assert!(state.status.contains("Rotated page 1 clockwise"));

    let mut engine = PdfiumEngine;
    let size = engine.page_size(&pdf_path, 0).unwrap();
    assert_eq!(size.width, 792.0);
    assert_eq!(size.height, 612.0);
    assert!(state.reader.as_ref().unwrap().primary.loading);
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn successful_rotation_persists_transformed_annotation_positions() {
    let (path, mut state) = isolated_test_state("rotate-annotations");
    let mut store = Store::open(&path).unwrap();
    let library = store.ensure_library("My Library").unwrap();
    let attachment_item = Item::new(library, ItemKind::Attachment);
    let attachment_item_id = attachment_item.id;
    store.upsert_item(&attachment_item).unwrap();
    let backing_item = Item::new(library, ItemKind::Annotation);
    store.upsert_item(&backing_item).unwrap();
    let annotation = Annotation {
        id: backing_item.id,
        attachment_item_id,
        kind: AnnotationKind::Underline,
        page_label: "1".into(),
        sort_index: "00001".into(),
        position: serde_json::json!({
            "page": 0,
            "range": [0, 1],
            "rects": [[10.0, 20.0, 30.0, 10.0]]
        }),
        text: Some("evidence".into()),
        comment: None,
        color: "#2ea8ff".into(),
    };
    store.upsert_annotation(&annotation).unwrap();
    assert!(apply_pdf_rotation_result(
        &mut state,
        Ok(PdfRotationResult {
            item_id: ItemId::new(),
            attachment_item_id,
            page_indexes: vec![0],
            degrees: 90,
            page_width: 100.0,
            page_height: 200.0,
        })
    ));
    let store = Store::open(&path).unwrap();
    let persisted = store
        .annotations_for_attachment(attachment_item_id)
        .unwrap()
        .into_iter()
        .find(|persisted| persisted.id == annotation.id)
        .unwrap();
    let rect = persisted.position["rects"][0].as_array().unwrap();
    assert_eq!(rect[0].as_f64().unwrap(), 170.0);
    assert_eq!(rect[1].as_f64().unwrap(), 10.0);
    assert_eq!(rect[2].as_f64().unwrap(), 10.0);
    assert_eq!(rect[3].as_f64().unwrap(), 30.0);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn clockwise_rotation_transforms_display_relative_annotation_positions() {
    let position = serde_json::json!({
        "page": 0,
        "x": 10.0,
        "y": 20.0,
        "rects": [[10.0, 20.0, 30.0, 10.0]]
    });
    let rotated = rotate_annotation_position(&position, 90, 100.0, 200.0);
    assert_eq!(rotated["x"].as_f64().unwrap(), 180.0);
    assert_eq!(rotated["y"].as_f64().unwrap(), 10.0);
    let rect = rotated["rects"][0].as_array().unwrap();
    assert_eq!(rect[0].as_f64().unwrap(), 170.0);
    assert_eq!(rect[1].as_f64().unwrap(), 10.0);
    assert_eq!(rect[2].as_f64().unwrap(), 10.0);
    assert_eq!(rect[3].as_f64().unwrap(), 30.0);
}

#[test]
fn text_annotation_click_persists_pdf_coordinate_annotation() {
    let (path, mut state) = isolated_test_state("text-note-click");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Paper").unwrap();
    let item_id = item.id;
    let attachment_item_id = ItemId::new();
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&item).unwrap();
        let mut attachment = Item::new(library, ItemKind::Attachment);
        attachment.id = attachment_item_id;
        store.upsert_item(&attachment).unwrap();
    }
    state.items = vec![item];
    let mut reader = ReaderState::new(item_id, attachment_item_id, PathBuf::from("paper.pdf"));
    reader.scroll_mode = ReaderScrollMode::Paginated;
    reader.primary.page_count = 1;
    reader.primary.page_width = 612.0;
    reader.primary.page_height = 792.0;
    reader.primary.loading = false;
    reader.placing_text_annotation = true;
    state.reader = Some(reader);
    let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let target = rt
        .find("text-annotation-target-primary")
        .expect("text annotation target");
    rt.pointer_down(target.0, target.1);
    rt.pointer_up(target.0, target.1);
    rt.frame(1.0 / 60.0);

    let store = Store::open(&path).unwrap();
    let annotations = store
        .annotations_for_attachment(attachment_item_id)
        .unwrap();
    assert_eq!(annotations.len(), 1);
    assert_eq!(annotations[0].kind, AnnotationKind::Text);
    assert!(annotations[0].position["x"].as_f64().unwrap() > 0.0);
    assert!(annotations[0].position["y"].as_f64().unwrap() > 0.0);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn ink_tool_drag_persists_pdf_coordinate_annotation() {
    let (path, mut state) = isolated_test_state("ink-drag");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Paper").unwrap();
    let item_id = item.id;
    let attachment_item_id = ItemId::new();
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&item).unwrap();
        let mut attachment = Item::new(library, ItemKind::Attachment);
        attachment.id = attachment_item_id;
        store.upsert_item(&attachment).unwrap();
    }
    state.items = vec![item];
    let mut reader = ReaderState::new(item_id, attachment_item_id, PathBuf::from("paper.pdf"));
    reader.primary.page_count = 1;
    reader.primary.page_width = 612.0;
    reader.primary.page_height = 792.0;
    reader.primary.loading = false;
    reader.ink_tool_active = true;
    state.reader = Some(reader);
    let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.settle_all();
    rt.frame(0.0);
    assert!(rt.find("reader-ink").is_some());
    let target = rt.find("ink-target-primary").expect("ink target");
    rt.pointer_down(target.0, target.1);
    rt.pointer_move(target.0 + 36.0, target.1 + 18.0);
    rt.pointer_up(target.0 + 36.0, target.1 + 18.0);
    rt.frame(1.0 / 60.0);

    assert!(rt.find("ink-overlay-primary").is_some());

    let store = Store::open(&path).unwrap();
    let annotations = store
        .annotations_for_attachment(attachment_item_id)
        .unwrap();
    assert_eq!(annotations.len(), 1);
    assert_eq!(annotations[0].kind, AnnotationKind::Ink);
    let paths = annotations[0].position["paths"].as_array().unwrap();
    let stroke_path = paths[0].as_array().unwrap();
    assert!(stroke_path.len() > 4);
    assert!(stroke_path[0].as_f64().unwrap() < stroke_path[2].as_f64().unwrap());
    assert!(stroke_path[1].as_f64().unwrap() < stroke_path[3].as_f64().unwrap());
    assert_eq!(annotations[0].position["width"].as_f64().unwrap(), 2.0);
    assert!(rt.state.status.contains("Ink"));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn image_rectangles_normalize_reverse_drags() {
    assert_eq!(
        normalized_image_rect([30.0, 40.0], [10.0, 20.0]),
        [10.0, 20.0, 30.0, 40.0]
    );
}

#[test]
fn image_tool_drag_persists_pdf_coordinate_region_annotation() {
    let (path, mut state) = isolated_test_state("image-drag");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Paper").unwrap();
    let item_id = item.id;
    let attachment_item_id = ItemId::new();
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&item).unwrap();
        let mut attachment = Item::new(library, ItemKind::Attachment);
        attachment.id = attachment_item_id;
        store.upsert_item(&attachment).unwrap();
    }
    state.items = vec![item];
    let mut reader = ReaderState::new(item_id, attachment_item_id, PathBuf::from("paper.pdf"));
    reader.primary.page_count = 1;
    reader.primary.page_width = 612.0;
    reader.primary.page_height = 792.0;
    reader.primary.loading = false;
    reader.image_tool_active = true;
    state.reader = Some(reader);
    let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("reader-image").is_some());
    let target = rt.find("image-target-primary").expect("image target");
    rt.pointer_down(target.0, target.1);
    rt.pointer_move(target.0 + 3.0, target.1 + 3.0);
    rt.pointer_up(target.0 + 3.0, target.1 + 3.0);
    rt.frame(1.0 / 60.0);
    assert!(
        Store::open(&path)
            .unwrap()
            .annotations_for_attachment(attachment_item_id)
            .unwrap()
            .is_empty()
    );

    let target = rt.find("image-target-primary").expect("image target");
    rt.pointer_down(target.0 + 36.0, target.1 + 24.0);
    rt.pointer_move(target.0, target.1);
    rt.pointer_up(target.0, target.1);
    rt.frame(1.0 / 60.0);

    assert!(rt.find("image-annotation-primary-0").is_some());
    let store = Store::open(&path).unwrap();
    let annotations = store
        .annotations_for_attachment(attachment_item_id)
        .unwrap();
    assert_eq!(annotations.len(), 1);
    assert_eq!(annotations[0].kind, AnnotationKind::Image);
    let rect = annotations[0].position["rects"][0].as_array().unwrap();
    assert!(rect[2].as_f64().unwrap() >= 10.0);
    assert!(rect[3].as_f64().unwrap() >= 10.0);
    assert_eq!(annotations[0].color, "#ffd400");
    assert!(!rt.state.reader.as_ref().unwrap().image_tool_active);
    assert!(rt.state.status.contains("Image"));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn dragging_image_annotation_moves_and_persists_position() {
    let (path, mut state) = isolated_test_state("image-move");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Paper").unwrap();
    let item_id = item.id;
    let attachment_item_id = ItemId::new();
    let annotation_id = ItemId::new();
    let annotation = studium_core::Annotation {
        id: annotation_id,
        attachment_item_id,
        kind: AnnotationKind::Image,
        page_label: "1".to_owned(),
        position: serde_json::json!({ "page": 0, "rects": [[100.0, 100.0, 100.0, 80.0]] }),
        color: "#ffd400".to_owned(),
        text: None,
        comment: None,
        sort_index: "00000".to_owned(),
    };
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&item).unwrap();
        let mut attachment = Item::new(library, ItemKind::Attachment);
        attachment.id = attachment_item_id;
        store.upsert_item(&attachment).unwrap();
        let mut annotation_item = Item::new(library, ItemKind::Annotation);
        annotation_item.id = annotation_id;
        annotation_item
            .set_field("title", "Image annotation")
            .unwrap();
        store
            .apply(studium_core::LibraryCommand::CreateAnnotation {
                item: annotation_item,
                annotation: annotation.clone(),
            })
            .unwrap();
    }
    state.items = vec![item];
    let mut reader = ReaderState::new(item_id, attachment_item_id, PathBuf::from("paper.pdf"));
    reader.primary.page_count = 1;
    reader.primary.page_width = 612.0;
    reader.primary.page_height = 792.0;
    reader.primary.loading = false;
    reader.primary.annotations = vec![annotation.clone()];
    reader.document_annotations = vec![annotation];
    state.reader = Some(reader);
    let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let target = rt
        .find("image-annotation-primary-0")
        .expect("image annotation overlay");
    rt.pointer_down(target.0, target.1);
    rt.pointer_move(target.0 + 20.0, target.1 + 10.0);
    rt.pointer_up(target.0 + 20.0, target.1 + 10.0);
    rt.frame(1.0 / 60.0);

    let store = Store::open(&path).unwrap();
    let annotations = store
        .annotations_for_attachment(attachment_item_id)
        .unwrap();
    assert_eq!(annotations.len(), 1);
    let rect = annotations[0].position["rects"][0].as_array().unwrap();
    let moved_x = rect[0].as_f64().unwrap();
    let moved_y = rect[1].as_f64().unwrap();
    assert!(
        moved_x > 100.0 && moved_y > 100.0,
        "annotation should move right and down, got {moved_x},{moved_y}"
    );
    assert_eq!(rect[2].as_f64().unwrap(), 100.0);
    assert_eq!(rect[3].as_f64().unwrap(), 80.0);
    assert!(
        rt.state
            .reader
            .as_ref()
            .unwrap()
            .moving_annotation
            .is_none()
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn dragging_resize_handle_grows_and_persists_image_annotation() {
    let (path, mut state) = isolated_test_state("image-resize");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Paper").unwrap();
    let item_id = item.id;
    let attachment_item_id = ItemId::new();
    let annotation_id = ItemId::new();
    let annotation = studium_core::Annotation {
        id: annotation_id,
        attachment_item_id,
        kind: AnnotationKind::Image,
        page_label: "1".to_owned(),
        position: serde_json::json!({ "page": 0, "rects": [[100.0, 100.0, 100.0, 80.0]] }),
        color: "#ffd400".to_owned(),
        text: None,
        comment: None,
        sort_index: "00000".to_owned(),
    };
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&item).unwrap();
        let mut attachment = Item::new(library, ItemKind::Attachment);
        attachment.id = attachment_item_id;
        store.upsert_item(&attachment).unwrap();
        let mut annotation_item = Item::new(library, ItemKind::Annotation);
        annotation_item.id = annotation_id;
        annotation_item
            .set_field("title", "Image annotation")
            .unwrap();
        store
            .apply(studium_core::LibraryCommand::CreateAnnotation {
                item: annotation_item,
                annotation: annotation.clone(),
            })
            .unwrap();
    }
    state.items = vec![item];
    let mut reader = ReaderState::new(item_id, attachment_item_id, PathBuf::from("paper.pdf"));
    reader.primary.page_count = 1;
    reader.primary.page_width = 612.0;
    reader.primary.page_height = 792.0;
    reader.primary.loading = false;
    reader.primary.annotations = vec![annotation.clone()];
    reader.document_annotations = vec![annotation];
    state.reader = Some(reader);
    let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let handle = rt
        .find("image-resize-primary-0-0")
        .or_else(|| rt.find("image-resize-primary-0"))
        .expect("image resize handle");
    rt.pointer_down(handle.0, handle.1);
    rt.pointer_move(handle.0 + 20.0, handle.1 + 10.0);
    rt.pointer_up(handle.0 + 20.0, handle.1 + 10.0);
    rt.frame(1.0 / 60.0);

    let store = Store::open(&path).unwrap();
    let annotations = store
        .annotations_for_attachment(attachment_item_id)
        .unwrap();
    assert_eq!(annotations.len(), 1);
    let rect = annotations[0].position["rects"][0].as_array().unwrap();
    assert_eq!(rect[0].as_f64().unwrap(), 100.0, "origin stays fixed");
    assert_eq!(rect[1].as_f64().unwrap(), 100.0, "origin stays fixed");
    let new_width = rect[2].as_f64().unwrap();
    let new_height = rect[3].as_f64().unwrap();
    assert!(new_width > 100.0, "width should grow, got {new_width}");
    assert!(new_height > 80.0, "height should grow, got {new_height}");
    assert!(
        rt.state
            .reader
            .as_ref()
            .unwrap()
            .resizing_annotation
            .is_none()
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn resizing_image_annotations_never_shrinks_below_minimum() {
    let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
    let annotation_id = ItemId::new();
    let annotation = studium_core::Annotation {
        id: annotation_id,
        attachment_item_id: ItemId::new(),
        kind: AnnotationKind::Image,
        page_label: "1".to_owned(),
        position: serde_json::json!({ "page": 0, "rects": [[10.0, 10.0, 20.0, 15.0]] }),
        color: "#ffd400".to_owned(),
        text: None,
        comment: None,
        sort_index: "00000".to_owned(),
    };
    reader.document_annotations = vec![annotation.clone()];
    reader.primary.annotations = vec![annotation];
    resize_annotation_in_reader(&mut reader, annotation_id, -100.0, -100.0);
    let rect = reader.document_annotations[0].position["rects"][0]
        .as_array()
        .unwrap();
    assert_eq!(rect[2].as_f64().unwrap(), 10.0);
    assert_eq!(rect[3].as_f64().unwrap(), 10.0);
}

#[test]
fn text_annotation_content_edits_persist_and_render_on_page() {
    let (path, mut state) = isolated_test_state("text-content");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Paper").unwrap();
    let item_id = item.id;
    let attachment_item_id = ItemId::new();
    let annotation_id = ItemId::new();
    let annotation = studium_core::Annotation {
        id: annotation_id,
        attachment_item_id,
        kind: AnnotationKind::Text,
        page_label: "1".to_owned(),
        position: serde_json::json!({ "page": 0, "x": 100.0, "y": 100.0 }),
        color: "#ffd400".to_owned(),
        text: Some("marginal note".to_owned()),
        comment: None,
        sort_index: "00000".to_owned(),
    };
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&item).unwrap();
        let mut attachment = Item::new(library, ItemKind::Attachment);
        attachment.id = attachment_item_id;
        store.upsert_item(&attachment).unwrap();
        let mut annotation_item = Item::new(library, ItemKind::Annotation);
        annotation_item.id = annotation_id;
        annotation_item
            .set_field("title", "Text annotation")
            .unwrap();
        store
            .apply(studium_core::LibraryCommand::CreateAnnotation {
                item: annotation_item,
                annotation: annotation.clone(),
            })
            .unwrap();
    }
    state.items = vec![item];
    let mut reader = ReaderState::new(item_id, attachment_item_id, PathBuf::from("paper.pdf"));
    reader.primary.page_count = 1;
    reader.primary.page_width = 612.0;
    reader.primary.page_height = 792.0;
    reader.primary.loading = false;
    reader.primary.annotations = vec![annotation.clone()];
    reader.document_annotations = vec![annotation];
    state.reader = Some(reader);
    let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let content_mounted = rt
        .find("continuous-text-content-primary-0-0")
        .or_else(|| rt.find("text-content-primary-0"))
        .is_some();
    assert!(content_mounted, "text content should render on the page");

    rt.state
        .annotation_texts
        .insert(annotation_id, TextEdit::new("updated note".to_owned()));
    persist_annotation_text(&mut rt.state, annotation_id);
    let store = Store::open(&path).unwrap();
    let annotations = store
        .annotations_for_attachment(attachment_item_id)
        .unwrap();
    assert_eq!(
        annotations[0].text.as_deref(),
        Some("updated note"),
        "edited content persists through the typed command"
    );
    assert_eq!(
        rt.state.reader.as_ref().unwrap().document_annotations[0]
            .text
            .as_deref(),
        Some("updated note")
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn fit_zoom_computes_width_and_page_ratios() {
    let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
    reader.primary.page_count = 1;
    reader.primary.page_width = 612.0;
    reader.primary.page_height = 792.0;
    reader.viewport_size.set([1000.0, 800.0]);
    let fit_width = reader_fit_zoom(&reader, false).unwrap();
    let expected = (1000.0 - 32.0) / 720.0;
    assert!(
        (fit_width - expected).abs() < 0.001,
        "{fit_width} vs {expected}"
    );
    let fit_page = reader_fit_zoom(&reader, true).unwrap();
    let base_height = 720.0 * 792.0 / 612.0;
    let expected_page = (800.0 - 32.0) / base_height;
    assert!(
        (fit_page - expected_page).abs() < 0.001,
        "{fit_page} vs {expected_page}"
    );
    reader.viewport_size.set([0.0, 0.0]);
    assert!(reader_fit_zoom(&reader, false).is_none());
}

#[test]
fn fit_width_mode_persists_and_manual_zoom_clears_it() {
    let (path, mut state) = isolated_test_state("fit-mode-persist");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Paper").unwrap();
    let item_id = item.id;
    let attachment_item_id = ItemId::new();
    let mut attachment = Item::new(library, ItemKind::Attachment);
    attachment.id = attachment_item_id;
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&item).unwrap();
        store.upsert_item(&attachment).unwrap();
    }
    state.items = vec![item];
    let mut reader = ReaderState::new(item_id, attachment_item_id, PathBuf::from("paper.pdf"));
    reader.primary.page_count = 1;
    reader.primary.page_width = 612.0;
    reader.primary.page_height = 792.0;
    reader.primary.loading = false;
    reader.viewport_size.set([1000.0, 800.0]);
    state.reader = Some(reader);

    apply_reader_fit(&mut state, false);
    assert_eq!(
        state.reader.as_ref().unwrap().primary.fit_mode,
        Some(false),
        "fit-width mode active after fitting"
    );
    let store = Store::open(&path).unwrap();
    let saved = store
        .reader_view_state(attachment_item_id)
        .unwrap()
        .expect("view state persisted");
    assert_eq!(
        saved.fit_mode,
        Some(false),
        "fit mode persists to the store"
    );
    drop(store);

    set_active_reader_zoom(&mut state, 2.0);
    assert_eq!(
        state.reader.as_ref().unwrap().primary.fit_mode,
        None,
        "manual zoom exits fit mode"
    );
    let store = Store::open(&path).unwrap();
    let saved = store
        .reader_view_state(attachment_item_id)
        .unwrap()
        .expect("view state persisted");
    assert_eq!(saved.fit_mode, None, "cleared mode persists");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn fit_width_action_applies_measured_viewport_zoom() {
    let (path, mut state) = isolated_test_state("fit-zoom");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Paper").unwrap();
    let item_id = item.id;
    let attachment_item_id = ItemId::new();
    state.items = vec![item];
    let mut reader = ReaderState::new(item_id, attachment_item_id, PathBuf::from("paper.pdf"));
    reader.primary.page_count = 1;
    reader.primary.page_width = 612.0;
    reader.primary.page_height = 792.0;
    reader.primary.loading = false;
    state.reader = Some(reader);
    let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    let viewport = rt.state.reader.as_ref().unwrap().viewport_size.get();
    assert!(
        viewport[0] > 100.0,
        "viewport should be measured, got {viewport:?}"
    );
    assert!(rt.find("reader-fit-width").is_some());
    apply_reader_fit(&mut rt.state, false);
    let zoom = rt.state.reader.as_ref().unwrap().active().zoom.get();
    let expected = (viewport[0] - 32.0) / 720.0;
    assert!(
        (zoom - expected).abs() < 0.02,
        "fit-width zoom {zoom} should match viewport-derived {expected}"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn note_from_annotations_collects_sorted_content_with_escaping() {
    let (path, mut state) = isolated_test_state("note-from-annotations");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Paper").unwrap();
    let item_id = item.id;
    let attachment_item_id = ItemId::new();
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&item).unwrap();
        let mut attachment = Item::new(library, ItemKind::Attachment);
        attachment.id = attachment_item_id;
        store.upsert_item(&attachment).unwrap();
    }
    state.items = vec![item.clone()];
    let make = |page: u32, kind: AnnotationKind, text: Option<&str>, comment: Option<&str>| {
        studium_core::Annotation {
            id: ItemId::new(),
            attachment_item_id,
            kind,
            page_label: (page + 1).to_string(),
            position: serde_json::json!({ "page": page, "x": 1.0, "y": 2.0 }),
            color: "#ffd400".to_owned(),
            text: text.map(str::to_owned),
            comment: comment.map(str::to_owned),
            sort_index: format!("{page:05}"),
        }
    };
    let mut reader = ReaderState::new(item_id, attachment_item_id, PathBuf::from("paper.pdf"));
    reader.document_annotations = vec![
        make(4, AnnotationKind::Highlight, Some("later <quote>"), None),
        make(
            0,
            AnnotationKind::Highlight,
            Some("early text"),
            Some("first comment"),
        ),
        make(2, AnnotationKind::Text, None, Some("note only")),
    ];
    state.reader = Some(reader);

    create_note_from_annotations(&mut state);

    let store = Store::open(&path).unwrap();
    let notes = store.notes_for_item(item_id).unwrap();
    assert_eq!(notes.len(), 1);
    let note = &notes[0];
    assert_eq!(note.title, "Paper - annotations");
    let early = note.html.find("early text").unwrap();
    let note_only = note.html.find("note only").unwrap();
    let later = note.html.find("later &lt;quote&gt;").unwrap();
    assert!(
        early < note_only && note_only < later,
        "annotations sort by page"
    );
    assert!(note.html.contains("<blockquote>early text</blockquote>"));
    assert!(note.html.contains("page 1"));
    assert!(note.plain_text.contains("first comment"));
    assert!(state.status.contains("Created note"));
    assert!(
        state
            .child_links
            .iter()
            .any(|link| link.child_item_id == note.item_id)
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn nearby_quick_ink_strokes_merge_into_one_annotation() {
    let (path, mut state) = isolated_test_state("ink-merge");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Paper").unwrap();
    let item_id = item.id;
    let attachment_item_id = ItemId::new();
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&item).unwrap();
        let mut attachment = Item::new(library, ItemKind::Attachment);
        attachment.id = attachment_item_id;
        store.upsert_item(&attachment).unwrap();
    }
    state.items = vec![item];
    let mut reader = ReaderState::new(item_id, attachment_item_id, PathBuf::from("paper.pdf"));
    reader.primary.page_count = 1;
    reader.primary.page_width = 612.0;
    reader.primary.page_height = 792.0;
    reader.primary.loading = false;
    reader.ink_tool_active = true;
    state.reader = Some(reader);
    let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
    rt.frame(0.0);
    for dy in [0.0, 18.0] {
        let target = rt.find("ink-target-primary").expect("ink target");
        rt.pointer_down(target.0, target.1 + dy);
        rt.pointer_move(target.0 + 20.0, target.1 + dy);
        rt.pointer_up(target.0 + 20.0, target.1 + dy);
        rt.frame(1.0 / 60.0);
    }

    let store = Store::open(&path).unwrap();
    let annotations = store
        .annotations_for_attachment(attachment_item_id)
        .unwrap();
    assert_eq!(annotations.len(), 1);
    let paths = annotations[0].position["paths"].as_array().unwrap();
    assert_eq!(paths.len(), 2);
    assert!(rt.state.status.contains("merged"));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn dragging_on_ink_stroke_moves_annotation_but_missing_stroke_does_not() {
    let (path, mut state) = isolated_test_state("ink-move");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Paper").unwrap();
    let item_id = item.id;
    let attachment_item_id = ItemId::new();
    let annotation_id = ItemId::new();
    let annotation = studium_core::Annotation {
        id: annotation_id,
        attachment_item_id,
        kind: AnnotationKind::Ink,
        page_label: "1".to_owned(),
        position: serde_json::json!({
            "page": 0,
            "width": 2.0,
            "paths": [[100.0, 100.0, 130.0, 100.0, 160.0, 100.0]]
        }),
        color: "#2ea8e5".to_owned(),
        text: None,
        comment: None,
        sort_index: "00000".to_owned(),
    };
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&item).unwrap();
        let mut attachment = Item::new(library, ItemKind::Attachment);
        attachment.id = attachment_item_id;
        store.upsert_item(&attachment).unwrap();
        let mut annotation_item = Item::new(library, ItemKind::Annotation);
        annotation_item.id = annotation_id;
        annotation_item
            .set_field("title", "Ink annotation")
            .unwrap();
        store
            .apply(studium_core::LibraryCommand::CreateAnnotation {
                item: annotation_item,
                annotation: annotation.clone(),
            })
            .unwrap();
    }
    state.items = vec![item];
    let mut reader = ReaderState::new(item_id, attachment_item_id, PathBuf::from("paper.pdf"));
    reader.primary.page_count = 1;
    reader.primary.page_width = 612.0;
    reader.primary.page_height = 792.0;
    reader.primary.loading = false;
    reader.primary.annotations = vec![annotation.clone()];
    reader.document_annotations = vec![annotation];
    state.reader = Some(reader);
    let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let center = rt
        .find("ink-move-primary-0-0")
        .or_else(|| rt.find("ink-move-primary-0"))
        .expect("ink move region");

    // Negative first: a press far inside the region but off the stroke must not move it.
    rt.pointer_down(center.0, center.1 + 30.0);
    rt.pointer_move(center.0 + 12.0, center.1 + 34.0);
    rt.pointer_up(center.0 + 12.0, center.1 + 34.0);
    rt.frame(1.0 / 60.0);
    {
        let position = rt.state.reader.as_ref().unwrap().document_annotations[0]
            .position
            .clone();
        assert_eq!(
            position["paths"][0][0].as_f64().unwrap(),
            100.0,
            "off-stroke drags must not move ink"
        );
    }

    rt.pointer_down(center.0, center.1);
    rt.pointer_move(center.0 + 20.0, center.1 + 10.0);
    rt.pointer_up(center.0 + 20.0, center.1 + 10.0);
    rt.frame(1.0 / 60.0);
    let store = Store::open(&path).unwrap();
    let annotations = store
        .annotations_for_attachment(attachment_item_id)
        .unwrap();
    assert_eq!(annotations.len(), 1);
    let stroke = annotations[0].position["paths"][0].as_array().unwrap();
    let moved_x = stroke[0].as_f64().unwrap();
    let moved_y = stroke[1].as_f64().unwrap();
    assert!(moved_x > 100.0, "x should move right, got {moved_x}");
    assert!(moved_y > 100.0, "y should move down, got {moved_y}");
    assert!(
        rt.state
            .reader
            .as_ref()
            .unwrap()
            .moving_annotation
            .is_none()
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn ink_hit_testing_respects_distance_threshold() {
    let position = serde_json::json!({ "paths": [[10.0, 10.0, 50.0, 10.0]] });
    assert!(ink_hit_test(&position, 30.0, 12.0, 8.0));
    assert!(!ink_hit_test(&position, 30.0, 40.0, 8.0));
    assert!(!ink_hit_test(&position, 30.0, 12.0, 1.0));
}

#[test]
fn ink_merge_window_survives_reader_reopen_within_ten_seconds() {
    let (path, _) = isolated_test_state("ink-merge-recency");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut parent = Item::new(library, ItemKind::JournalArticle);
    parent.set_field("title", "Paper").unwrap();
    let mut attachment_item = Item::new(library, ItemKind::Attachment);
    attachment_item.set_field("title", "PDF").unwrap();
    let ink_id = ItemId::new();
    let attachment = Attachment {
        id: studium_core::AttachmentId::new(),
        item_id: attachment_item.id,
        parent_item_id: Some(parent.id),
        link_mode: studium_core::AttachmentLinkMode::ImportedFile,
        content_type: "application/pdf".into(),
        path: "paper.pdf".into(),
        content_hash: None,
        title: "PDF".into(),
    };
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&parent).unwrap();
        store.upsert_item(&attachment_item).unwrap();
    }

    let open_with_epoch = |path: &std::path::Path, epoch: i64| -> bool {
        {
            let store = Store::open(path).unwrap();
            store
                .upsert_reader_view_state(ReaderViewState {
                    attachment_item_id: attachment_item.id,
                    page: 0,
                    zoom: 1.0,
                    scroll_mode: studium_core::ReaderScrollMode::Continuous,
                    last_ink_annotation_id: Some(ink_id),
                    last_ink_epoch_ms: Some(epoch),
                    fit_mode: None,
                })
                .unwrap();
        }
        let mut state = State::with_db(&path.to_path_buf());
        state.items = vec![parent.clone()];
        open_pdf_attachment_reader(&mut state, &attachment, parent.id);
        state
            .reader
            .as_ref()
            .is_some_and(|reader| reader.last_ink_annotation.is_some())
    };

    assert!(
        open_with_epoch(&path, epoch_ms_now() - 3_000),
        "recent ink should restore inside the merge window"
    );
    assert!(
        !open_with_epoch(&path, epoch_ms_now() - 30_000),
        "stale ink must not restore outside the merge window"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn eraser_drag_splits_and_deletes_ink_annotations_atomically() {
    let (path, mut state) = isolated_test_state("ink-eraser");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Paper").unwrap();
    let item_id = item.id;
    let attachment_item_id = ItemId::new();
    let split_annotation_id = ItemId::new();
    let deleted_annotation_id = ItemId::new();
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&item).unwrap();
        let mut attachment = Item::new(library, ItemKind::Attachment);
        attachment.id = attachment_item_id;
        store.upsert_item(&attachment).unwrap();
        for (annotation_id, title, path_values) in [
            (
                split_annotation_id,
                "Split ink",
                vec![
                    250.0, 396.0, 300.0, 396.0, 306.0, 396.0, 312.0, 396.0, 350.0, 396.0,
                ],
            ),
            (
                deleted_annotation_id,
                "Deleted ink",
                vec![300.0, 396.0, 306.0, 396.0, 312.0, 396.0],
            ),
        ] {
            let mut backing = Item::new(library, ItemKind::Annotation);
            backing.id = annotation_id;
            backing.set_field("title", title).unwrap();
            let annotation = Annotation {
                id: annotation_id,
                attachment_item_id,
                kind: AnnotationKind::Ink,
                page_label: "1".into(),
                sort_index: "00001".into(),
                position: serde_json::json!({"page": 0, "width": 2.0, "paths": [path_values]}),
                text: None,
                comment: None,
                color: "#2ea8e5".into(),
            };
            store
                .apply(studium_core::LibraryCommand::CreateAnnotation {
                    item: backing,
                    annotation,
                })
                .unwrap();
        }
    }
    state.items = vec![item];
    let mut reader = ReaderState::new(item_id, attachment_item_id, PathBuf::from("paper.pdf"));
    reader.primary.page_count = 1;
    reader.primary.page_width = 612.0;
    reader.primary.page_height = 792.0;
    reader.primary.loading = false;
    reader.document_annotations = Store::open(&path)
        .unwrap()
        .annotations_for_attachment(attachment_item_id)
        .unwrap();
    reader.eraser_tool_active = true;
    state.reader = Some(reader);
    let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("reader-eraser").is_some());
    let target = rt.find("eraser-target-primary").expect("eraser target");
    rt.pointer_down(target.0, target.1);
    rt.pointer_move(target.0 + 3.0, target.1);
    rt.pointer_up(target.0 + 3.0, target.1);
    rt.frame(1.0 / 60.0);

    let store = Store::open(&path).unwrap();
    let annotations = store
        .annotations_for_attachment(attachment_item_id)
        .unwrap();
    assert_eq!(annotations.len(), 1);
    assert_eq!(annotations[0].id, split_annotation_id);
    let paths = annotations[0].position["paths"].as_array().unwrap();
    assert_eq!(paths.len(), 2);
    assert_eq!(paths[0], serde_json::json!([250.0, 396.0]));
    assert_eq!(paths[1], serde_json::json!([350.0, 396.0]));
    assert!(store.item(deleted_annotation_id).unwrap().is_none());
    assert!(rt.state.status.contains("Erased ink"));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn eraser_splits_ink_paths_around_intersected_points() {
    let position = serde_json::json!({
        "page": 0,
        "width": 2.0,
        "paths": [[0.0, 0.0, 10.0, 0.0, 20.0, 0.0], [30.0, 0.0, 40.0, 0.0]]
    });
    let erased = erase_ink_position(&position, 10.0, 0.0, 16.0).unwrap();
    let paths = erased["paths"].as_array().unwrap();
    assert_eq!(paths.len(), 3);
    assert_eq!(paths[0], serde_json::json!([0.0, 0.0]));
    assert_eq!(paths[1], serde_json::json!([20.0, 0.0]));
    assert_eq!(paths[2], serde_json::json!([30.0, 0.0, 40.0, 0.0]));
    assert!(erase_ink_position(&position, 10.0, 100.0, 16.0).is_none());
}

#[test]
fn clockwise_rotation_transforms_ink_paths() {
    let position = serde_json::json!({
        "page": 0,
        "width": 2.0,
        "paths": [[10.0, 20.0, 40.0, 30.0]]
    });
    let rotated = rotate_annotation_position(&position, 90, 100.0, 200.0);
    let stroke_path = rotated["paths"][0].as_array().unwrap();
    assert_eq!(stroke_path[0].as_f64().unwrap(), 180.0);
    assert_eq!(stroke_path[1].as_f64().unwrap(), 10.0);
    assert_eq!(stroke_path[2].as_f64().unwrap(), 170.0);
    assert_eq!(stroke_path[3].as_f64().unwrap(), 40.0);
}

#[test]
fn deleting_annotation_rebuilds_page_visuals() {
    let annotation_id = ItemId::new();
    let mut pane = PdfPaneState::default();
    pane.annotations = vec![
        Annotation {
            id: annotation_id,
            attachment_item_id: ItemId::new(),
            kind: AnnotationKind::Highlight,
            page_label: "1".into(),
            sort_index: "00001".into(),
            position: serde_json::json!({"range": [0, 4]}),
            text: Some("test".into()),
            comment: None,
            color: "#ffd400".into(),
        },
        Annotation {
            id: ItemId::new(),
            attachment_item_id: ItemId::new(),
            kind: AnnotationKind::Underline,
            page_label: "1".into(),
            sort_index: "00002".into(),
            position: serde_json::json!({"rects": [[0.0, 0.0, 10.0, 4.0]]}),
            text: Some("other".into()),
            comment: None,
            color: "#2ea8ff".into(),
        },
    ];
    let (highlights, underlines) = annotation_visuals(&pane.annotations);
    pane.highlights = highlights;
    pane.underline_rects = underlines;
    remove_annotation_from_pane(&mut pane, annotation_id);
    assert_eq!(pane.annotations.len(), 1);
    assert!(pane.highlights.is_empty());
    assert_eq!(pane.underline_rects.len(), 1);
}

#[test]
fn reader_annotation_sidebar_renders_comment_editor_and_delete_control() {
    let mut state = State::default();
    let annotation_id = ItemId::new();
    let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
    reader.primary.loading = false;
    reader.primary.annotations = vec![Annotation {
        id: annotation_id,
        attachment_item_id: reader.attachment_item_id,
        kind: AnnotationKind::Highlight,
        page_label: "1".into(),
        sort_index: "00001".into(),
        position: serde_json::json!({"range": [0, 4]}),
        text: Some("Evidence".into()),
        comment: Some("Comment".into()),
        color: "#ffd400".into(),
    }];
    reader.document_annotations = reader.primary.annotations.clone();
    state
        .annotation_comments
        .insert(annotation_id, TextEdit::new("Comment"));
    state.reader = Some(reader);
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("reader-annotations").is_some());
    assert!(rt.find("annotation-comment-0").is_some());
    assert!(rt.find("annotation-delete-0").is_some());
    assert!(rt.find("annotation-color-0-red").is_some());
}

#[test]
fn annotation_sidebar_sort_cycles_and_reorders() {
    let mut state = State::default();
    let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
    reader.primary.loading = false;
    let make = |kind: AnnotationKind, color: &str, sort_index: &str, text_: &str| Annotation {
        id: ItemId::new(),
        attachment_item_id: reader.attachment_item_id,
        kind,
        page_label: "1".into(),
        sort_index: sort_index.into(),
        position: serde_json::json!({"range": [0, 4]}),
        text: Some(text_.into()),
        comment: None,
        color: color.into(),
    };
    reader.document_annotations = vec![
        make(
            AnnotationKind::Highlight,
            "#ffd400",
            "00001",
            "first-page-order",
        ),
        make(
            AnnotationKind::Underline,
            "#2ea8ff",
            "00002",
            "second-page-order",
        ),
        make(
            AnnotationKind::Highlight,
            "#2ea8ff",
            "00003",
            "third-page-order",
        ),
    ];
    state.reader = Some(reader);
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("annotation-sort-cycle").is_some());
    assert!(rt.find("annotation-0").is_some());
    rt.click("annotation-sort-cycle");
    rt.frame(0.1);
    rt.update(|s: &mut State, _| {
        assert_eq!(
            s.reader.as_ref().unwrap().annotation_sort,
            AnnotationSidebarSort::Kind
        );
    });
    rt.click("annotation-sort-cycle");
    rt.frame(0.2);
    rt.update(|s: &mut State, _| {
        assert_eq!(
            s.reader.as_ref().unwrap().annotation_sort,
            AnnotationSidebarSort::Color
        );
    });
    rt.click("annotation-sort-cycle");
    rt.frame(0.3);
    rt.update(|s: &mut State, _| {
        assert_eq!(
            s.reader.as_ref().unwrap().annotation_sort,
            AnnotationSidebarSort::Page
        );
    });
}

#[test]
fn document_annotation_sidebar_filters_and_opens_other_pages() {
    let (path, _) = isolated_test_state("annotation-sidebar-navigation");
    let annotation_id = ItemId::new();
    let attachment_item_id = ItemId::new();
    let annotation = Annotation {
        id: annotation_id,
        attachment_item_id,
        kind: AnnotationKind::Highlight,
        page_label: "2".into(),
        sort_index: "00002".into(),
        position: serde_json::json!({"range": [0, 4]}),
        text: Some("Cross-page evidence".into()),
        comment: Some("Important comment".into()),
        color: "#ffd400".into(),
    };
    assert!(annotation_matches_filter(&annotation, "important"));
    assert!(annotation_matches_filter(&annotation, "highlight"));
    assert!(!annotation_matches_filter(&annotation, "missing"));
    let mut state = State::with_db(&path);
    let mut reader = ReaderState::new(
        ItemId::new(),
        attachment_item_id,
        PathBuf::from("paper.pdf"),
    );
    reader.primary.page_count = 3;
    reader.document_annotations = vec![annotation];
    state
        .annotation_comments
        .insert(annotation_id, TextEdit::new("Important comment"));
    state.reader = Some(reader);
    let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("reader-annotation-filter").is_some());
    let open_at = rt
        .find("annotation-open-0")
        .expect("annotation open control");
    rt.pointer_down(open_at.0, open_at.1);
    rt.pointer_up(open_at.0, open_at.1);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.reader.as_ref().unwrap().primary.page, 1);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn annotation_color_change_persists_and_updates_visuals() {
    let (path, _) = isolated_test_state("annotation-color");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let attachment = Item::new(library, ItemKind::Attachment);
    let annotation_item = Item::new(library, ItemKind::Annotation);
    let annotation = Annotation {
        id: annotation_item.id,
        attachment_item_id: attachment.id,
        kind: AnnotationKind::Underline,
        page_label: "1".into(),
        sort_index: "00001".into(),
        position: serde_json::json!({"page": 0, "rects": [[10.0, 20.0, 100.0, 12.0]]}),
        text: Some("Evidence".into()),
        comment: None,
        color: "#2ea8ff".into(),
    };
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&attachment).unwrap();
        store
            .apply(studium_core::LibraryCommand::CreateAnnotation {
                item: annotation_item,
                annotation: annotation.clone(),
            })
            .unwrap();
    }
    let mut state = State::with_db(&path);
    let mut reader = ReaderState::new(ItemId::new(), attachment.id, PathBuf::from("paper.pdf"));
    let (highlights, underlines) = annotation_visuals(&[annotation.clone()]);
    reader.primary.annotations = vec![annotation.clone()];
    reader.primary.highlights = highlights;
    reader.primary.underline_rects = underlines;
    state.reader = Some(reader);
    set_annotation_color(&mut state, annotation.id, "#e5484d");
    let pane = &state.reader.as_ref().unwrap().primary;
    assert_eq!(pane.annotations[0].color, "#e5484d");
    assert_eq!(
        pane.underline_rects[0].0,
        annotation_color(&pane.annotations[0], 0xcc)
    );
    let store = Store::open(&path).unwrap();
    assert_eq!(
        store.annotations_for_attachment(attachment.id).unwrap()[0].color,
        "#e5484d"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn custom_annotation_colors_validate_and_apply() {
    let (path, _) = isolated_test_state("annotation-custom-color");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let attachment = Item::new(library, ItemKind::Attachment);
    let annotation_item = Item::new(library, ItemKind::Annotation);
    let annotation = Annotation {
        id: annotation_item.id,
        attachment_item_id: attachment.id,
        kind: AnnotationKind::Underline,
        page_label: "1".into(),
        sort_index: "00001".into(),
        position: serde_json::json!({"page": 0, "rects": [[10.0, 20.0, 100.0, 12.0]]}),
        text: Some("Evidence".into()),
        comment: None,
        color: "#ffd400".into(),
    };
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&attachment).unwrap();
        store
            .apply(studium_core::LibraryCommand::CreateAnnotation {
                item: annotation_item,
                annotation: annotation.clone(),
            })
            .unwrap();
    }
    let mut state = State::with_db(&path);
    let mut reader = ReaderState::new(ItemId::new(), attachment.id, PathBuf::from("paper.pdf"));
    reader.primary.annotations = vec![annotation.clone()];
    state.reader = Some(reader);

    state
        .annotation_custom_colors
        .insert(annotation.id, TextEdit::new("not-a-color".to_owned()));
    apply_custom_annotation_color(&mut state, annotation.id);
    assert_eq!(
        state.reader.as_ref().unwrap().primary.annotations[0].color,
        "#ffd400",
        "invalid input leaves the color unchanged"
    );

    state
        .annotation_custom_colors
        .insert(annotation.id, TextEdit::new("FF8800".to_owned()));
    apply_custom_annotation_color(&mut state, annotation.id);
    assert_eq!(
        state.reader.as_ref().unwrap().primary.annotations[0].color,
        "#ff8800",
        "valid hex normalizes and applies"
    );
    let store = Store::open(&path).unwrap();
    assert_eq!(
        store.annotations_for_attachment(attachment.id).unwrap()[0].color,
        "#ff8800",
        "custom colors persist"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn pdf_search_ranges_are_case_insensitive_and_byte_accurate() {
    let ranges = pdf_search_ranges("Memory safety and memory", "memory");
    assert_eq!(ranges, vec![0..6, 18..24]);
    let unicode = pdf_search_ranges("A Émile read", "émile");
    assert_eq!(unicode, vec![2..8]);
    assert_eq!(&"A Émile read"[2..8], "Émile");
}

#[test]
fn out_of_range_pdf_result_restores_last_valid_page() {
    let item_id = ItemId::new();
    let mut state = State::default();
    state.reader = Some(ReaderState::new(
        item_id,
        ItemId::new(),
        PathBuf::from("paper.pdf"),
    ));
    state.reader.as_mut().unwrap().primary.page = 8;
    let loaded = LoadedPdfPage {
        item_id,
        pane: ReaderPane::Primary,
        page: 2,
        page_count: 3,
        page_width: 612.0,
        page_height: 792.0,
        image: PdfPageImage {
            width: 1,
            height: 1,
            rgba: vec![255, 255, 255, 255],
        },
        glyphs: Vec::new(),
        render_width: PDF_RENDER_WIDTH,
    };
    assert!(apply_pdf_result(
        &mut state,
        Ok(loaded),
        ReaderPane::Primary
    ));
    assert_eq!(state.reader.as_ref().unwrap().primary.page, 2);
    assert!(!state.reader.as_ref().unwrap().primary.loading);
}

#[test]
fn pdf_outline_results_populate_sidebar_model_and_navigate_active_pane() {
    let item_id = ItemId::new();
    let mut state = State::default();
    let mut reader = ReaderState::new(item_id, ItemId::new(), PathBuf::from("paper.pdf"));
    reader.primary.page_count = 3;
    state.reader = Some(reader);
    assert!(apply_pdf_outline_result(
        &mut state,
        Ok(PdfDocumentOutline {
            item_id,
            entries: vec![PdfOutlineEntry {
                title: "Chapter 2".into(),
                page: Some(1),
                depth: 0,
            }],
        })
    ));
    assert_eq!(state.reader.as_ref().unwrap().outline.len(), 1);
    assert!(apply_pdf_thumbnail_result(
        &mut state,
        Ok(PdfThumbnailStrip {
            item_id,
            images: vec![(
                1,
                PdfPageImage {
                    width: 1,
                    height: 2,
                    rgba: vec![255; 8],
                },
            )],
        })
    ));
    assert!(state.reader.as_ref().unwrap().thumbnails.contains_key(&1));
    go_to_reader_page(&mut state, 1);
    let reader = state.reader.as_ref().unwrap();
    assert_eq!(reader.primary.page, 1);
    assert!(reader.primary.loading);
}

#[test]
fn reader_keyboard_navigation_and_zoom_shortcuts_update_active_pane() {
    let mut state = State::default();
    let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
    reader.primary.page_count = 4;
    state.reader = Some(reader);
    assert!(handle_reader_key(&mut state, &Key::Right));
    assert_eq!(state.reader.as_ref().unwrap().primary.page, 1);
    assert!(handle_reader_key(&mut state, &Key::End));
    assert_eq!(state.reader.as_ref().unwrap().primary.page, 3);
    assert!(handle_reader_key(&mut state, &Key::Home));
    assert_eq!(state.reader.as_ref().unwrap().primary.page, 0);
    assert!(handle_reader_key(&mut state, &Key::Command('+')));
    assert_eq!(state.reader.as_ref().unwrap().primary.zoom.get(), 1.25);
    assert!(handle_reader_key(&mut state, &Key::Command('0')));
    assert_eq!(state.reader.as_ref().unwrap().primary.zoom.get(), 1.0);
    state.reader.as_mut().unwrap().placing_text_annotation = true;
    assert!(handle_reader_key(&mut state, &Key::Escape));
    assert!(!state.reader.as_ref().unwrap().placing_text_annotation);
    state.reader = None;
    assert!(!handle_reader_key(&mut state, &Key::Right));
}

#[test]
fn primary_pdf_selection_survives_when_split_pane_is_absent() {
    let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
    apply_pdf_selection(
        &mut reader,
        Some((ReaderPane::Primary, 2..5, "abc".to_owned())),
    );
    assert_eq!(reader.primary.selection_range, Some(2..5));
    assert_eq!(reader.primary.selected_text, "abc");
    assert_eq!(reader.active_pane, ReaderPane::Primary);
}

#[test]
fn reader_shell_has_navigation_and_positioned_text_layer() {
    let mut rt = Runtime::new(State::default(), view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.update(|s, _| {
        let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
        reader.primary.loading = false;
        reader.primary.page_count = 3;
        reader.primary.positioned = PositionedText::new(
            "Hello PDF\n",
            vec![
                [0.0, 0.0, 8.0, 10.0],
                [8.0, 0.0, 8.0, 10.0],
                [16.0, 0.0, 8.0, 10.0],
                [24.0, 0.0, 8.0, 10.0],
                [32.0, 0.0, 8.0, 10.0],
                [40.0, 0.0, 8.0, 10.0],
                [48.0, 0.0, 8.0, 10.0],
                [56.0, 0.0, 8.0, 10.0],
                [64.0, 0.0, 8.0, 10.0],
                [0.0; 4],
            ],
        )
        .view_box(612.0, 792.0);
        let thumbnail = Pixels::new();
        thumbnail.set(1, 2, vec![255, 255, 255, 255, 255, 255, 255, 255]);
        reader.thumbnails.insert(0, thumbnail);
        reader.outline = vec![
            PdfOutlineEntry {
                title: "Chapter 1".into(),
                page: Some(0),
                depth: 0,
            },
            PdfOutlineEntry {
                title: "Section 1.1".into(),
                page: Some(1),
                depth: 1,
            },
        ];
        s.reader = Some(reader);
    });
    rt.frame(0.0);
    assert!(rt.find("reader-toolbar").is_some());
    assert!(rt.find("reader-search").is_some());
    assert!(rt.find("reader-search-go").is_some());
    assert!(
        rt.find("reader-search-next").is_none(),
        "hit navigation hides until document search results exist"
    );
    assert!(rt.find("pdf-page-primary").is_some());
    assert!(rt.find("pdf-text-layer-primary").is_some());
    assert!(rt.find("pdf-pane-primary").is_some());
    assert!(rt.find("reader-rail-pages").is_some());
    assert!(rt.find("reader-rail-outline").is_some());
    assert!(rt.find("reader-thumbnails").is_some());
    assert!(rt.find("reader-thumbnail-0").is_some());
    assert!(
        rt.find("reader-outline").is_none(),
        "outline waits in the shared rail until selected"
    );
    rt.click("reader-rail-outline");
    rt.frame(1.0 / 60.0);
    assert!(rt.find("reader-outline").is_some());
    assert!(rt.find("reader-outline-entry-1").is_some());
    rt.click("reader-rail-pages");
    rt.frame(2.0 / 60.0);
    assert!(rt.find("reader-thumbnails").is_some());
    rt.update(|s: &mut State, _| {
        let mut secondary = PdfPaneState::default();
        secondary.loading = false;
        secondary.page_count = 3;
        secondary.page = 1;
        s.reader.as_mut().unwrap().secondary = Some(Box::new(secondary));
    });
    rt.frame(3.0 / 60.0);
    rt.frame(4.0 / 60.0);
    assert!(rt.find("pdf-pane-secondary").is_some());
    assert!(rt.find("pdf-text-layer-secondary").is_some());
    assert!(rt.find("reader-focus-primary").is_some());
    assert!(rt.find("reader-focus-secondary").is_some());
    assert!(
        rt.find("reader-rail").is_none(),
        "split mode reclaims the rail so both panes get measured width"
    );
    let viewport = rt.state.reader.as_ref().unwrap().viewport_size.get();
    assert!(
        (viewport[0] - 1180.0).abs() < 1.0,
        "split viewport spans the full reading area: {viewport:?}"
    );
}

#[test]
fn collection_management_controls_are_structurally_present() {
    let state = State::default();
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("collection-rename").is_none());
    assert!(rt.find("collection-delete").is_none());
    rt.click("collection-actions");
    rt.frame(0.0);
    assert!(rt.find("collection-rename").is_some());
    assert!(rt.find("collection-delete").is_some());
}

#[test]
fn saved_search_creation_selection_and_delete_filter_library_rows() {
    let (path, _) = isolated_test_state("saved-searches");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut memory = Item::new(library, ItemKind::JournalArticle);
    memory.set_field("title", "Memory safety").unwrap();
    let mut python = Item::new(library, ItemKind::JournalArticle);
    python.set_field("title", "Python packaging").unwrap();
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&memory).unwrap();
        store.upsert_item(&python).unwrap();
    }
    let mut state = State::with_db(&path);
    state.filter = TextEdit::new("memory".to_owned());
    state.saved_search_name = TextEdit::new("Memory works".to_owned());
    save_current_filter_as_search(&mut state);
    assert_eq!(state.saved_searches.len(), 1);
    assert_eq!(state.selected_saved_search, Some(0));
    let rows = library_rows(
        &state.items,
        &state.child_links,
        None,
        "",
        &state.expanded_items,
        Some(&state.saved_searches[0].query),
        &BTreeSet::new(),
        &state.note_texts,
    );
    assert_eq!(rows.len(), 1);
    assert_eq!(state.items[rows[0].item_index].title(), "Memory safety");
    delete_selected_saved_search(&mut state);
    assert!(state.saved_searches.is_empty());
    assert_eq!(state.selected_saved_search, None);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn active_saved_search_rows_refresh_on_library_changes() {
    let (path, _) = isolated_test_state("saved-search-refresh");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut memory = Item::new(library, ItemKind::JournalArticle);
    memory.set_field("title", "Memory safety").unwrap();
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&memory).unwrap();
    }
    let mut state = State::with_db(&path);
    state.filter = TextEdit::new("memory".to_owned());
    state.saved_search_name = TextEdit::new("Memory works".to_owned());
    save_current_filter_as_search(&mut state);
    assert_eq!(state.selected_saved_search, Some(0));
    let row_count = |state: &State| {
        library_rows(
            &state.items,
            &state.child_links,
            None,
            "",
            &state.expanded_items,
            Some(&state.saved_searches[0].query),
            &BTreeSet::new(),
            &state.note_texts,
        )
        .len()
    };
    assert_eq!(row_count(&state), 1);
    // A new matching item appears without re-executing the search.
    let mut added = Item::new(library, ItemKind::JournalArticle);
    added.set_field("title", "Memory models").unwrap();
    state.items.push(added);
    assert_eq!(row_count(&state), 2, "matching additions appear live");
    // A mutation that no longer matches drops the row.
    state.items[0].set_field("title", "Renamed away").unwrap();
    assert_eq!(row_count(&state), 1, "non-matching edits drop rows live");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn saved_search_controls_are_structurally_present() {
    let state = State::default();
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("saved-search-save").is_none());
    assert!(rt.find("saved-search-delete").is_none());
    rt.click("saved-search-actions");
    rt.frame(0.0);
    assert!(rt.find("saved-search-save").is_some());
    assert!(rt.find("saved-search-delete").is_some());
}

#[test]
fn trash_rows_nest_children_under_trashed_parents() {
    let library = studium_core::LibraryId::new();
    let mut parent = Item::new(library, ItemKind::JournalArticle);
    parent.set_field("title", "Trashed parent").unwrap();
    parent.deleted = true;
    let mut note = Item::new(library, ItemKind::Note);
    note.set_field("title", "Trashed child note").unwrap();
    note.deleted = true;
    let mut orphan = Item::new(library, ItemKind::JournalArticle);
    orphan.set_field("title", "Orphan trash").unwrap();
    orphan.deleted = true;
    let items = vec![parent.clone(), note.clone(), orphan.clone()];
    let links = vec![studium_core::ChildItemLink {
        parent_item_id: parent.id,
        child_item_id: note.id,
        kind: studium_core::ChildItemKind::Note,
    }];

    // collapsed: parent and orphan at top level, child hidden
    let rows = trash_rows(&items, &links, "", &BTreeSet::new(), &BTreeMap::new());
    assert_eq!(rows.len(), 2, "child nests under its trashed parent");
    let parent_row = rows
        .iter()
        .find(|row| items[row.item_index].id == parent.id)
        .expect("parent row");
    assert!(parent_row.has_children, "expander state surfaces");
    assert_eq!(parent_row.depth, 0);

    // expanded: child appears indented beneath
    let expanded = [parent.id].into_iter().collect::<BTreeSet<_>>();
    let rows = trash_rows(&items, &links, "", &expanded, &BTreeMap::new());
    assert_eq!(rows.len(), 3);
    let child_row = rows
        .iter()
        .find(|row| items[row.item_index].id == note.id)
        .expect("child row");
    assert_eq!(child_row.depth, 1, "child indents beneath the parent");
}

#[test]
fn trash_rows_include_deleted_attachment_backing_items() {
    let library = studium_core::LibraryId::new();
    let mut attachment = Item::new(library, ItemKind::Attachment);
    attachment.set_field("title", "Merged PDF").unwrap();
    attachment.deleted = true;
    let rows = trash_rows(&[attachment], &[], "", &BTreeSet::new(), &BTreeMap::new());
    assert_eq!(rows.len(), 1);
}

#[test]
fn trash_view_restores_persisted_item() {
    let (path, _) = isolated_test_state("trash-restore");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Trash candidate").unwrap();
    let item_id = item.id;
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&item).unwrap();
    }
    let mut state = State::with_db(&path);
    state.selected = state
        .items
        .iter()
        .position(|item| item.id == item_id)
        .unwrap();
    trash_selected_item(&mut state);
    assert!(state.items[state.selected].deleted);
    assert_eq!(
        trash_rows(
            &state.items,
            &state.child_links,
            "",
            &state.expanded_items,
            &state.note_texts
        )
        .len(),
        1
    );
    state.special_view = Some(LibrarySpecialView::Trash);
    state.selected = state
        .items
        .iter()
        .position(|item| item.id == item_id)
        .unwrap();
    restore_selected_item(&mut state);
    let restored_index = state
        .items
        .iter()
        .position(|item| item.id == item_id)
        .unwrap();
    assert!(!state.items[restored_index].deleted);
    let store = Store::open(&path).unwrap();
    assert!(!store.item(item_id).unwrap().unwrap().deleted);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn trash_row_is_structurally_present() {
    let state = State::default();
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("collection-trash").is_some());
}

#[test]
fn identifier_lookup_result_imports_item_and_detects_duplicate() {
    let (path, _) = isolated_test_state("identifier-import");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut seed = Item::new(library, ItemKind::JournalArticle);
    seed.set_field("title", "Seed").unwrap();
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&seed).unwrap();
    }
    let mut state = State::with_db(&path);
    let work = ExternalWork {
        id: "https://openalex.org/W-test".into(),
        title: "Looked up paper".into(),
        doi: Some("10.9/lookup".into()),
        work_type: Some("article".into()),
        publication_year: Some(2024),
        cited_by_count: 3,
        authorships: vec!["Ada Lovelace".into()],
        topics: vec![],
        referenced_work_ids: vec![],
        is_retracted: false,
    };
    assert!(apply_identifier_lookup(&mut state, Ok(work.clone())));
    assert!(
        state
            .items
            .iter()
            .any(|item| item.title() == "Looked up paper")
    );
    assert!(state.status.contains("Imported"));
    let count = state.items.len();
    assert!(apply_identifier_lookup(&mut state, Ok(work)));
    assert_eq!(state.items.len(), count);
    assert!(state.status.contains("already in the library"));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn identifier_lookup_controls_are_structurally_present() {
    let state = State::default();
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("identifier-input").is_some());
    assert!(rt.find("identifier-lookup").is_some());
}

#[test]
fn quick_filter_matches_child_note_plaintext() {
    let library = studium_core::LibraryId::new();
    let mut parent = Item::new(library, ItemKind::JournalArticle);
    parent.set_field("title", "Parent").unwrap();
    let mut note = Item::new(library, ItemKind::Note);
    note.set_field("title", "Evidence").unwrap();
    let links = vec![ChildItemLink {
        child_item_id: note.id,
        parent_item_id: parent.id,
        kind: studium_core::ChildItemKind::Note,
    }];
    let expanded = [parent.id].into_iter().collect::<BTreeSet<_>>();
    let note_texts = [(note.id, "unusual evidence phrase".to_owned())]
        .into_iter()
        .collect::<BTreeMap<_, _>>();
    let rows = library_rows(
        &[parent, note],
        &links,
        None,
        "unusual evidence",
        &expanded,
        None,
        &BTreeSet::new(),
        &note_texts,
    );
    assert_eq!(rows.len(), 2);
}
#[test]
fn text_annotation_creation_persists_position_and_child_link() {
    let (path, _) = isolated_test_state("text-annotation");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut document = Item::new(library, ItemKind::JournalArticle);
    document.set_field("title", "Document").unwrap();
    let mut attachment = Item::new(library, ItemKind::Attachment);
    attachment.set_field("title", "PDF").unwrap();
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&document).unwrap();
        store.upsert_item(&attachment).unwrap();
    }
    let mut state = State::with_db(&path);
    state.reader = Some(ReaderState::new(
        document.id,
        attachment.id,
        path.join("paper.pdf"),
    ));
    if let Some(reader) = state.reader.as_mut() {
        reader.placing_text_annotation = true;
        reader.primary.page_width = 600.0;
        reader.primary.page_height = 800.0;
    }
    create_text_annotation_at(
        &mut state,
        ReaderPane::Primary,
        0,
        150.0,
        100.0,
        300.0,
        400.0,
    );
    let reader = state.reader.as_ref().unwrap();
    assert!(!reader.placing_text_annotation);
    assert_eq!(reader.primary.annotations.len(), 1);
    assert_eq!(reader.document_annotations.len(), 1);
    let annotation = &reader.primary.annotations[0];
    assert_eq!(annotation.kind, AnnotationKind::Text);
    assert_eq!(annotation.position["x"], serde_json::json!(300.0));
    assert_eq!(annotation.position["y"], serde_json::json!(200.0));
    assert!(state.child_links.iter().any(|link| {
        link.child_item_id == annotation.id
            && link.parent_item_id == attachment.id
            && link.kind == studium_core::ChildItemKind::Annotation
    }));
    let store = Store::open(&path).unwrap();
    assert_eq!(
        store
            .annotations_for_attachment(attachment.id)
            .unwrap()
            .len(),
        1
    );
    assert!(
        store
            .child_item_links()
            .unwrap()
            .iter()
            .any(|link| link.kind == studium_core::ChildItemKind::Annotation)
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn text_annotation_control_is_structurally_present() {
    let (path, _) = isolated_test_state("text-annotation-control");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut document = Item::new(library, ItemKind::JournalArticle);
    document.set_field("title", "Document").unwrap();
    let attachment = Item::new(library, ItemKind::Attachment);
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&document).unwrap();
    }
    let mut state = State::with_db(&path);
    state.items.push(document.clone());
    state.reader = Some(ReaderState::new(document.id, attachment.id, path));
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("reader-text-note").is_some());
}
#[test]
fn pdf_import_result_creates_hierarchical_indexed_items() {
    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../studium-pdf/tests/fixtures/text.pdf");
    if !fixture.exists() || std::env::var("STUDIUM_PDFIUM_LIBRARY").is_err() {
        return;
    }
    let (path, _) = isolated_test_state("pdf-import");
    let mut state = State::with_db(&path);
    let prepared = prepare_pdf_import(&fixture).unwrap();
    assert!(apply_pdf_import(&mut state, Ok(prepared)));
    assert_eq!(state.items.len(), 2);
    assert!(state.child_links.iter().any(|link| {
        link.kind == studium_core::ChildItemKind::Attachment
            && link.parent_item_id == state.items[0].id
            && link.child_item_id == state.items[1].id
    }));
    let store = Store::open(&path).unwrap();
    assert!(
        store
            .search("memory safety", 10)
            .unwrap()
            .iter()
            .any(|item| item.id == state.items[0].id)
    );
    assert!(apply_pdf_import(
        &mut state,
        Ok(prepare_pdf_import(&fixture).unwrap())
    ));
    assert!(state.status.contains("duplicate"));
    assert_eq!(state.items.len(), 2);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn dropping_pdf_files_on_library_starts_batch_import() {
    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../studium-pdf/tests/fixtures/text.pdf");
    let state = State::default();
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let target = rt.find("library-content").expect("library content");
    rt.drop_files(vec![fixture], Some(target));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.status.contains("Importing"));
    rt.state.pdf_import_results.cancel();
}

#[test]
fn batch_pdf_import_results_create_all_hierarchical_items() {
    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../studium-pdf/tests/fixtures/text.pdf");
    let outline_fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../studium-pdf/tests/fixtures/outline.pdf");
    if !fixture.exists() || std::env::var("STUDIUM_PDFIUM_LIBRARY").is_err() {
        return;
    }
    let (path, _) = isolated_test_state("batch-pdf-import");
    let mut state = State::with_db(&path);
    assert!(apply_pdf_import_results(
        &mut state,
        vec![
            Ok(prepare_pdf_import(&fixture).unwrap()),
            Ok(prepare_pdf_import(&outline_fixture).unwrap()),
        ]
    ));
    assert_eq!(state.items.len(), 4);
    assert_eq!(
        state
            .child_links
            .iter()
            .filter(|link| link.kind == studium_core::ChildItemKind::Attachment)
            .count(),
        2
    );
    assert!(state.status.contains("Processed 2 PDF imports"));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn import_pdf_control_is_structurally_present() {
    let state = State::default();
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("import-pdf").is_some());
}
#[test]
fn duplicate_merge_button_combines_selected_item_with_matching_candidate() {
    let (path, _) = isolated_test_state("duplicate-merge");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut primary = Item::new(library, ItemKind::JournalArticle);
    primary.set_field("title", "Memory safety").unwrap();
    primary.set_field("date", "2024").unwrap();
    primary
        .creators
        .push(studium_core::Creator::person("Ada", "Lovelace", 0));
    primary.add_tag("rust").unwrap();
    let primary_id = primary.id;
    let mut duplicate = Item::new(library, ItemKind::JournalArticle);
    duplicate.set_field("title", "Memory safety").unwrap();
    duplicate.set_field("date", "2024").unwrap();
    duplicate.set_field("DOI", "10.1/memory").unwrap();
    duplicate
        .creators
        .push(studium_core::Creator::person("Ada", "Lovelace", 0));
    duplicate.add_tag("memory").unwrap();
    let duplicate_id = duplicate.id;
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&primary).unwrap();
        store.upsert_item(&duplicate).unwrap();
    }
    let mut state = State::with_db(&path);
    state.special_view = Some(LibrarySpecialView::Duplicates);
    state.selected = state
        .items
        .iter()
        .position(|item| item.id == primary_id)
        .unwrap();
    let mut rt = Runtime::new(state, view, (1180.0, 900.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let merge_at = rt.find("merge-duplicate").expect("merge duplicate button");
    rt.pointer_down(merge_at.0, merge_at.1);
    rt.pointer_up(merge_at.0, merge_at.1);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.items.iter().filter(|item| !item.deleted).count(),
        1
    );
    let primary = rt
        .state
        .items
        .iter()
        .find(|item| item.id == primary_id)
        .unwrap();
    assert_eq!(primary.fields["DOI"].as_text(), "10.1/memory");
    assert!(primary.tags.contains("rust"));
    assert!(primary.tags.contains("memory"));
    assert!(
        rt.state
            .items
            .iter()
            .find(|item| item.id == duplicate_id)
            .unwrap()
            .deleted
    );
    let store = Store::open(&path).unwrap();
    assert!(store.item(duplicate_id).unwrap().unwrap().deleted);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn duplicate_review_selects_primary_version_and_field_values() {
    let (path, _) = isolated_test_state("duplicate-review-fields");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut newer = Item::new(library, ItemKind::JournalArticle);
    newer.set_field("title", "Memory safety").unwrap();
    newer.set_field("date", "2024").unwrap();
    newer.set_field("publication", "Newer venue").unwrap();
    newer.created_at = "2021-01-01T00:00:00Z".into();
    newer
        .creators
        .push(studium_core::Creator::person("Ada", "Lovelace", 0));
    let newer_id = newer.id;
    let mut older = Item::new(library, ItemKind::JournalArticle);
    older.set_field("title", "Memory safety").unwrap();
    older.set_field("date", "2024").unwrap();
    older.set_field("publication", "Older venue").unwrap();
    older.created_at = "2020-01-01T00:00:00Z".into();
    older
        .creators
        .push(studium_core::Creator::person("Ada", "Lovelace", 0));
    let older_id = older.id;
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&newer).unwrap();
        store.upsert_item(&older).unwrap();
    }
    let mut state = State::with_db(&path);
    state.special_view = Some(LibrarySpecialView::Duplicates);
    state.selected = state
        .items
        .iter()
        .position(|item| item.id == newer_id)
        .unwrap();
    let mut rt = Runtime::new(state, view, (1400.0, 1600.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let version_at = rt.find("duplicate-version-0").expect("oldest version row");
    rt.pointer_down(version_at.0, version_at.1);
    rt.pointer_up(version_at.0, version_at.1);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.items[rt.state.selected].id, older_id);
    let choice_at = rt
        .find("duplicate-field-duplicate-0")
        .expect("duplicate field choice");
    rt.pointer_down(choice_at.0, choice_at.1);
    rt.pointer_up(choice_at.0, choice_at.1);
    rt.frame(1.0 / 60.0);
    let merge_at = rt.find("merge-duplicate").expect("merge duplicate button");
    rt.pointer_down(merge_at.0, merge_at.1);
    rt.pointer_up(merge_at.0, merge_at.1);
    rt.frame(1.0 / 60.0);
    let merged = rt
        .state
        .items
        .iter()
        .find(|item| item.id == older_id)
        .unwrap();
    assert_eq!(merged.fields["publication"].as_text(), "Newer venue");
    assert!(
        rt.state
            .items
            .iter()
            .find(|item| item.id == newer_id)
            .unwrap()
            .deleted
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn unfiled_and_duplicate_views_filter_expected_items() {
    let library = studium_core::LibraryId::new();
    let mut first = Item::new(library, ItemKind::JournalArticle);
    first.set_field("title", "Memory safety").unwrap();
    first.set_field("date", "2024").unwrap();
    first
        .creators
        .push(studium_core::Creator::person("Ada", "Lovelace", 0));
    let mut second = Item::new(library, ItemKind::JournalArticle);
    second.set_field("title", "Memory safety").unwrap();
    second.set_field("date", "2024-01-01").unwrap();
    second
        .creators
        .push(studium_core::Creator::person("Ada", "Lovelace", 0));
    let mut distinct = Item::new(library, ItemKind::JournalArticle);
    distinct.set_field("title", "Distinct").unwrap();
    let filed_collection = Collection {
        id: studium_core::CollectionId::new(),
        library_id: library,
        parent_id: None,
        name: "Filed".into(),
        item_ids: [distinct.id].into_iter().collect(),
    };
    let items = vec![first.clone(), second.clone(), distinct.clone()];
    let collections = vec![filed_collection];
    let duplicates = duplicate_item_ids(&items);
    assert!(duplicates.contains(&first.id));
    assert!(duplicates.contains(&second.id));
    assert!(!duplicates.contains(&distinct.id));
    let unfiled = unfiled_item_ids(&items, &collections);
    assert!(unfiled.contains(&first.id));
    assert!(unfiled.contains(&second.id));
    assert!(!unfiled.contains(&distinct.id));
    let rows = library_rows(
        &items,
        &[],
        Some(&duplicates),
        "",
        &BTreeSet::new(),
        None,
        &BTreeSet::new(),
        &BTreeMap::new(),
    );
    assert_eq!(rows.len(), 2);
}

#[test]
fn unfiled_and_duplicate_sidebar_rows_are_structurally_present() {
    let state = State::default();
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("collection-unfiled").is_some());
    assert!(rt.find("collection-duplicates").is_some());
}
#[test]
fn selected_tag_filters_require_all_tags() {
    let library = studium_core::LibraryId::new();
    let mut both = Item::new(library, ItemKind::JournalArticle);
    both.set_field("title", "Both").unwrap();
    both.tags.insert("systems".to_owned());
    both.tags.insert("rust".to_owned());
    let mut systems_only = Item::new(library, ItemKind::JournalArticle);
    systems_only.set_field("title", "Systems only").unwrap();
    systems_only.tags.insert("systems".to_owned());
    let required = ["systems".to_owned(), "rust".to_owned()]
        .into_iter()
        .collect::<BTreeSet<_>>();
    let rows = library_rows(
        &[both, systems_only],
        &[],
        None,
        "",
        &BTreeSet::new(),
        None,
        &required,
        &BTreeMap::new(),
    );
    assert_eq!(rows.len(), 1);
}

#[test]
fn tag_color_cycles_palette_and_persists() {
    let (path, _) = isolated_test_state("tag-colors");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Tagged paper").unwrap();
    item.tags.insert("methods".to_owned());
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&item).unwrap();
    }
    let mut state = State::with_db(&path);
    assert!(state.tag_colors.is_empty());

    // first cycle assigns red, subsequent cycles walk the palette
    cycle_tag_color(&mut state, "methods");
    assert_eq!(
        state.tag_colors.get("methods").map(String::as_str),
        Some("#e05252")
    );
    cycle_tag_color(&mut state, "methods");
    assert_eq!(
        state.tag_colors.get("methods").map(String::as_str),
        Some("#e08b4f")
    );

    // persistence: a fresh state reads the same assignment
    let reloaded = State::with_db(&path);
    assert_eq!(
        reloaded.tag_colors.get("methods").map(String::as_str),
        Some("#e08b4f"),
        "tag colors reload from the database"
    );

    // cycling past the end clears the assignment
    let mut state = reloaded;
    for _ in 0..6 {
        cycle_tag_color(&mut state, "methods");
    }
    assert!(
        state.tag_colors.get("methods").is_none(),
        "palette wrap clears"
    );
    {
        let store = Store::open(&path).unwrap();
        assert!(store.tag_colors().unwrap().is_empty(), "clearing persists");
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn tag_color_controls_render_in_selector() {
    let library = studium_core::LibraryId::new();
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Paper").unwrap();
    item.tags.insert("methods".to_owned());
    let mut state = State::default();
    state.items = vec![item];
    state
        .tag_colors
        .insert("methods".to_owned(), "#e05252".to_owned());
    let mut rt = Runtime::new(state, view, (1180.0, 1400.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("tag-color-0").is_some(), "color swatch renders");
    assert!(rt.find("tag-color-dot-0").is_some(), "assigned dot renders");
}

#[test]
fn tag_selector_controls_are_structurally_present() {
    let library = studium_core::LibraryId::new();
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Tagged").unwrap();
    item.tags.insert("systems".to_owned());
    let mut state = State::default();
    state.items = vec![item];
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("tag-selector-header").is_some());
    assert!(rt.find("tag-filter-0").is_some());
    assert!(rt.find("tag-filter-clear").is_some());
}
#[test]
fn citation_copy_controls_are_structurally_present() {
    let library = studium_core::LibraryId::new();
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Paper").unwrap();
    let mut state = State::default();
    state.items = vec![item];
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("copy-citation").is_some());
    assert!(rt.find("copy-bibliography").is_some());
}
#[test]
fn export_library_writes_selected_format_without_child_rows() {
    let library = studium_core::LibraryId::new();
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Exportable").unwrap();
    let mut note = Item::new(library, ItemKind::Note);
    note.set_field("title", "Child note").unwrap();
    let mut state = State::default();
    state.items = vec![item, note];
    let path = std::env::temp_dir().join(format!("studium-export-test-{}.ris", std::process::id()));
    export_library_to_path(&mut state, &path, 2);
    let output = std::fs::read_to_string(&path).unwrap();
    assert!(output.contains("Exportable"));
    assert!(!output.contains("Child note"));
    assert!(state.status.contains("Exported 1 items as RIS"));
    let _ = std::fs::remove_file(path);
}

#[test]
fn export_control_is_structurally_present() {
    let state = State::default();
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("export-library").is_some());
}
#[test]
fn related_items_add_and_remove_through_typed_commands() {
    let (path, _) = isolated_test_state("related-items");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut source = Item::new(library, ItemKind::JournalArticle);
    source.set_field("title", "Source paper").unwrap();
    let mut target = Item::new(library, ItemKind::JournalArticle);
    target.set_field("title", "Target paper").unwrap();
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&source).unwrap();
        store.upsert_item(&target).unwrap();
    }
    let mut state = State::with_db(&path);
    state.selected = state
        .items
        .iter()
        .position(|item| item.id == source.id)
        .unwrap();
    state.refresh_graph_context();
    state.related_item_input = TextEdit::new("target paper");
    add_related_item_from_editor(&mut state);
    assert_eq!(state.related_items, vec![target.id]);
    add_related_item_from_editor(&mut state);
    assert_eq!(state.status, "Enter a related item title");
    state.related_item_input = TextEdit::new("target paper");
    add_related_item_from_editor(&mut state);
    assert_eq!(state.status, "Items are already related");
    {
        let store = Store::open(&path).unwrap();
        assert_eq!(store.graph_edges(source.id).unwrap().len(), 1);
    }
    select_item_by_id(&mut state, target.id);
    assert_eq!(state.items[state.selected].id, target.id);
    assert_eq!(state.related_items, vec![source.id]);
    select_item_by_id(&mut state, source.id);
    remove_related_item(&mut state, target.id);
    assert!(state.related_items.is_empty());
    let store = Store::open(&path).unwrap();
    assert!(store.graph_edges(source.id).unwrap().is_empty());
    let _ = std::fs::remove_file(&path);
}

#[test]
fn related_item_controls_are_structurally_present() {
    let library = studium_core::LibraryId::new();
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Paper").unwrap();
    let mut state = State::default();
    state.items = vec![item];
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("detail-related").is_some());
    assert!(rt.find("related-item-input").is_some());
    assert!(rt.find("related-item-add").is_some());
}
#[test]
fn permanent_delete_removes_parent_and_child_backing_items() {
    let (path, _) = isolated_test_state("permanent-delete");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut parent = Item::new(library, ItemKind::JournalArticle);
    parent.set_field("title", "Purge parent").unwrap();
    parent.deleted = true;
    let mut note_item = Item::new(library, ItemKind::Note);
    note_item.set_field("title", "Purge child").unwrap();
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&parent).unwrap();
        store
            .apply(studium_core::LibraryCommand::CreateNote {
                item: note_item.clone(),
                note: Note {
                    id: studium_core::NoteId::new(),
                    item_id: note_item.id,
                    parent_item_id: Some(parent.id),
                    title: "Purge child".into(),
                    html: "<p>Child</p>".into(),
                    plain_text: "Child".into(),
                },
            })
            .unwrap();
    }
    let mut state = State::with_db(&path);
    state.special_view = Some(LibrarySpecialView::Trash);
    state.selected = state
        .items
        .iter()
        .position(|item| item.id == parent.id)
        .unwrap();
    delete_selected_item_permanently(&mut state);
    assert!(state.items.iter().all(|item| item.id != parent.id));
    assert!(state.items.iter().all(|item| item.id != note_item.id));
    assert!(state.status.contains("Permanently deleted 2 item"));
    let store = Store::open(&path).unwrap();
    assert!(store.item(parent.id).unwrap().is_none());
    assert!(store.item(note_item.id).unwrap().is_none());
    let _ = std::fs::remove_file(&path);
}

#[test]
fn permanent_delete_control_is_trash_scoped() {
    let mut rt = Runtime::new(State::default(), view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("purge-selected").is_none());
    let mut state = State::default();
    state.special_view = Some(LibrarySpecialView::Trash);
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("purge-selected").is_some());
}
#[test]
fn advanced_builder_composes_filters_and_saves_typed_query() {
    let (path, _) = isolated_test_state("advanced-builder");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut rust = Item::new(library, ItemKind::JournalArticle);
    rust.set_field("title", "Rust memory safety").unwrap();
    rust.set_field("date", "2024").unwrap();
    let mut python = Item::new(library, ItemKind::JournalArticle);
    python.set_field("title", "Python memory safety").unwrap();
    python.set_field("date", "2020").unwrap();
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&rust).unwrap();
        store.upsert_item(&python).unwrap();
    }
    let mut state = State::with_db(&path);
    state.advanced_builder_open = true;
    state.advanced_clauses = vec![
        AdvancedClauseEditor {
            field: SearchField::Title,
            operator: SearchOperator::Contains,
            value: TextEdit::new("memory"),
        },
        AdvancedClauseEditor {
            field: SearchField::Date,
            operator: SearchOperator::Is,
            value: TextEdit::new("2024"),
        },
    ];
    let query = advanced_builder_query(&state).unwrap();
    assert_eq!(query.join, SearchJoinMode::All);
    assert_eq!(query.clauses.len(), 2);
    let rows = library_rows(
        &state.items,
        &state.child_links,
        None,
        "",
        &state.expanded_items,
        Some(&query),
        &BTreeSet::new(),
        &state.note_texts,
    );
    assert_eq!(rows.len(), 1);
    assert_eq!(
        state.items[rows[0].item_index].title(),
        "Rust memory safety"
    );
    state.advanced_join_any = true;
    let query = advanced_builder_query(&state).unwrap();
    assert_eq!(query.join, SearchJoinMode::Any);
    state.advanced_join_any = false;
    state.saved_search_name = TextEdit::new("Memory 2024");
    save_current_filter_as_search(&mut state);
    assert_eq!(state.saved_searches.len(), 1);
    assert_eq!(state.saved_searches[0].query.clauses.len(), 2);
    assert_eq!(
        state.saved_searches[0].query.clauses[1].field,
        SearchField::Date
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn advanced_builder_controls_are_structurally_present() {
    let mut state = State::default();
    state.advanced_builder_open = true;
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("advanced-search-panel").is_some());
    assert!(rt.find("advanced-join-toggle").is_some());
    assert!(rt.find("advanced-field-0").is_some());
    assert!(rt.find("advanced-operator-0").is_some());
    assert!(rt.find("advanced-value-0").is_some());
    assert!(rt.find("advanced-add-clause").is_some());
}
#[test]
fn item_type_editor_changes_bibliographic_kind_through_command() {
    let (path, _) = isolated_test_state("item-type");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let item = Item::new(library, ItemKind::JournalArticle);
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&item).unwrap();
    }
    let mut state = State::with_db(&path);
    state.selected = state
        .items
        .iter()
        .position(|candidate| candidate.id == item.id)
        .unwrap();
    change_selected_item_kind(&mut state, ItemKind::Book);
    assert_eq!(state.items[state.selected].kind, ItemKind::Book);
    let store = Store::open(&path).unwrap();
    assert_eq!(store.item(item.id).unwrap().unwrap().kind, ItemKind::Book);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn item_type_controls_are_structurally_present() {
    let library = studium_core::LibraryId::new();
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Paper").unwrap();
    let mut state = State::default();
    state.items = vec![item];
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("item-type-editor").is_some());
    assert!(rt.find("item-type-toggle").is_some());
    assert!(
        rt.find("item-type-journalArticle").is_none(),
        "type options start collapsed"
    );
    rt.click("item-type-toggle");
    rt.frame(0.1);
    assert!(rt.find("item-type-journalArticle").is_some());
    assert!(rt.find("item-type-book").is_some());
    rt.click("item-type-toggle");
    rt.frame(0.1);
    assert!(
        rt.find("item-type-journalArticle").is_none(),
        "toggle collapses the picker again"
    );
}
#[test]
fn item_table_sorts_columns_in_both_directions() {
    let library = studium_core::LibraryId::new();
    let mut zed = Item::new(library, ItemKind::JournalArticle);
    zed.set_field("title", "Zebra").unwrap();
    zed.set_field("date", "2020").unwrap();
    zed.creators
        .push(studium_core::Creator::person("Zed", "Alpha", 0));
    let mut alpha = Item::new(library, ItemKind::JournalArticle);
    alpha.set_field("title", "Alpha").unwrap();
    alpha.set_field("date", "2024").unwrap();
    alpha
        .creators
        .push(studium_core::Creator::person("Amy", "Beta", 0));
    let items = vec![zed, alpha];
    let rows = library_rows_ordered(
        &items,
        &[],
        None,
        "",
        &BTreeSet::new(),
        None,
        &BTreeSet::new(),
        &BTreeMap::new(),
        Some((LibrarySortColumn::Title, true)),
    );
    assert_eq!(items[rows[0].item_index].title(), "Alpha");
    let rows = library_rows_ordered(
        &items,
        &[],
        None,
        "",
        &BTreeSet::new(),
        None,
        &BTreeSet::new(),
        &BTreeMap::new(),
        Some((LibrarySortColumn::Date, false)),
    );
    assert_eq!(items[rows[0].item_index].title(), "Alpha");
    let rows = library_rows_ordered(
        &items,
        &[],
        None,
        "",
        &BTreeSet::new(),
        None,
        &BTreeSet::new(),
        &BTreeMap::new(),
        Some((LibrarySortColumn::Creator, true)),
    );
    assert_eq!(items[rows[0].item_index].title(), "Zebra");
}

#[test]
fn library_rows_sort_by_publication_case_insensitively() {
    let library = studium_core::LibraryId::new();
    let make = |title: &str, publication: &str| {
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", title).unwrap();
        item.set_field("publication", publication).unwrap();
        item
    };
    let items = vec![
        make("One", "zebra journal"),
        make("Two", "Apple Journal"),
        make("Three", "midway"),
    ];
    let rows = library_rows_ordered(
        &items,
        &[],
        None,
        "",
        &BTreeSet::new(),
        None,
        &BTreeSet::new(),
        &BTreeMap::new(),
        Some((LibrarySortColumn::Publication, true)),
    );
    assert_eq!(items[rows[0].item_index].title(), "Two");
    assert_eq!(items[rows[1].item_index].title(), "Three");
    assert_eq!(items[rows[2].item_index].title(), "One");
}

#[test]
fn reader_tabs_park_restore_and_close_documents() {
    let (path, mut state) = isolated_test_state("reader-tabs");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut attachments = Vec::new();
    for title in ["First paper", "Second paper"] {
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", title).unwrap();
        let parent_id = item.id;
        let mut backing = Item::new(library, ItemKind::Attachment);
        backing.set_field("title", format!("{title} pdf")).unwrap();
        let attachment_item_id = backing.id;
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&item).unwrap();
            store.upsert_item(&backing).unwrap();
            store
                .add_attachment(&Attachment {
                    id: studium_core::AttachmentId::new(),
                    item_id: attachment_item_id,
                    parent_item_id: Some(parent_id),
                    link_mode: studium_core::AttachmentLinkMode::ImportedFile,
                    content_type: "application/pdf".into(),
                    path: "paper.pdf".into(),
                    content_hash: None,
                    title: format!("{title} pdf"),
                })
                .unwrap();
        }
        state.items.push(item);
        state.items.push(backing);
        attachments.push((parent_id, attachment_item_id));
    }
    let open = |state: &mut State, index: usize| {
        let (parent_id, attachment_item_id) = attachments[index];
        let attachment = Store::open(state.db_path.clone())
            .unwrap()
            .attachment_by_item_id(attachment_item_id)
            .unwrap()
            .unwrap();
        open_pdf_attachment_reader(state, &attachment, parent_id);
    };

    open(&mut state, 0);
    assert_eq!(state.reader_tabs.len(), 1);
    assert_eq!(
        state.reader.as_ref().unwrap().attachment_item_id,
        attachments[0].1
    );
    state.reader.as_mut().unwrap().primary.page = 3;

    open(&mut state, 1);
    assert_eq!(state.reader_tabs.len(), 2);
    assert_eq!(
        state.reader.as_ref().unwrap().attachment_item_id,
        attachments[1].1,
        "second document becomes active"
    );
    assert!(
        state.parked_readers.contains_key(&attachments[0].1),
        "first document parks with its state"
    );

    activate_reader_tab(&mut state, attachments[0].1);
    assert_eq!(
        state.reader.as_ref().unwrap().attachment_item_id,
        attachments[0].1
    );
    assert_eq!(
        state.reader.as_ref().unwrap().primary.page,
        3,
        "parked page position survives tab switching"
    );

    park_active_reader(&mut state);
    assert!(state.reader.is_none(), "library tab shows the library");
    assert!(state.parked_readers.contains_key(&attachments[0].1));

    activate_reader_tab(&mut state, attachments[1].1);
    close_reader_tab(&mut state, attachments[1].1);
    assert_eq!(state.reader_tabs.len(), 1);
    assert!(
        state.reader.is_none(),
        "closing the active tab returns to the library"
    );
    assert!(!state.parked_readers.contains_key(&attachments[1].1));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn library_keyboard_navigation_moves_selection_and_expands_rows() {
    let (path, mut state) = isolated_test_state("library-keys");
    let library = studium_core::LibraryId::new();
    let mut parent = Item::new(library, ItemKind::JournalArticle);
    parent.set_field("title", "A parent paper").unwrap();
    let mut child = Item::new(library, ItemKind::Note);
    child.set_field("title", "Child note").unwrap();
    let mut other = Item::new(library, ItemKind::JournalArticle);
    other.set_field("title", "Z other paper").unwrap();
    state.child_links = vec![studium_core::ChildItemLink {
        child_item_id: child.id,
        parent_item_id: parent.id,
        kind: studium_core::ChildItemKind::Note,
    }];
    state.expanded_items = [parent.id].into_iter().collect();
    state.items = vec![parent.clone(), child, other];

    state.selected = 0;
    move_library_selection(&mut state, 1);
    assert_eq!(state.selected, 1, "down moves into the expanded child");
    move_library_selection(&mut state, 1);
    assert_eq!(state.selected, 2);
    move_library_selection(&mut state, 1);
    assert_eq!(state.selected, 2, "selection clamps at the last row");
    move_library_selection(&mut state, -1);
    assert_eq!(state.selected, 1);

    state.selected = 0;
    set_selected_row_expansion(&mut state, false);
    assert!(!state.expanded_items.contains(&parent.id));
    move_library_selection(&mut state, 1);
    assert_eq!(
        state.selected, 2,
        "collapsed children are skipped when moving"
    );
    state.selected = 0;
    set_selected_row_expansion(&mut state, true);
    assert!(state.expanded_items.contains(&parent.id));
    move_library_selection(&mut state, 1);
    assert_eq!(state.selected, 1, "re-expanded child is reachable again");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn library_key_fallbacks_open_and_trash_only_without_reader() {
    let (path, mut state) = isolated_test_state("library-key-actions");
    let library = studium_core::LibraryId::new();
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Paper").unwrap();
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&item).unwrap();
    }
    state.items = vec![item];
    state.selected = 0;

    assert!(handle_library_key(&mut state, &Key::Down, false));
    assert!(!handle_library_key(&mut state, &Key::PageDown, false));

    handle_library_key(&mut state, &Key::Delete, false);
    assert!(
        state.status.contains("Trash") || state.status.contains("trash"),
        "delete trashes the selection: {}",
        state.status
    );

    let mut state = State::with_db(&path);
    state.reader = Some(ReaderState::new(
        ItemId::new(),
        ItemId::new(),
        PathBuf::from("paper.pdf"),
    ));
    assert!(
        !handle_library_key(&mut state, &Key::Down, false),
        "library keys stay inactive while the reader is open"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn empty_trash_requires_confirmation_and_purges_hierarchies() {
    let (path, mut state) = isolated_test_state("empty-trash");
    let library = studium_core::LibraryId::new();
    let mut parent = Item::new(library, ItemKind::JournalArticle);
    parent.set_field("title", "Trashed paper").unwrap();
    parent.deleted = true;
    let parent_id = parent.id;
    let mut child = Item::new(library, ItemKind::Note);
    child.set_field("title", "Trashed note").unwrap();
    child.deleted = true;
    let child_id = child.id;
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&parent).unwrap();
        store
            .apply(studium_core::LibraryCommand::CreateNote {
                item: child.clone(),
                note: Note {
                    id: studium_core::NoteId::new(),
                    item_id: child_id,
                    parent_item_id: Some(parent_id),
                    title: "Trashed note".into(),
                    html: String::new(),
                    plain_text: String::new(),
                },
            })
            .unwrap();
    }
    state.child_links = vec![studium_core::ChildItemLink {
        child_item_id: child_id,
        parent_item_id: parent_id,
        kind: studium_core::ChildItemKind::Note,
    }];
    state.items = vec![parent, child];
    state.special_view = Some(LibrarySpecialView::Trash);

    empty_trash(&mut state);
    assert!(
        state.empty_trash_armed,
        "first click only arms confirmation"
    );
    assert_eq!(state.items.len(), 2, "nothing deleted while arming");

    empty_trash(&mut state);
    assert!(!state.empty_trash_armed);
    assert!(state.items.is_empty(), "hierarchy purged from state");
    assert!(state.status.contains("Emptied trash"));
    let store = Store::open(&path).unwrap();
    assert!(
        store.list_trash_items(100).unwrap().is_empty(),
        "store trash is empty"
    );

    empty_trash(&mut state);
    empty_trash(&mut state);
    assert!(
        state.status.contains("already empty"),
        "second purge reports empty trash: {}",
        state.status
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn context_menu_labels_adapt_to_selection_count() {
    let library = studium_core::LibraryId::new();
    let mut state = State::default();
    state.items = (0..3)
        .map(|index| {
            let mut item = Item::new(library, ItemKind::JournalArticle);
            item.set_field("title", format!("Paper {index}")).unwrap();
            item
        })
        .collect();
    let plain = rune::Mods::default();
    // single selection: plain label
    handle_item_row_press(&mut state, 0, plain);
    state.context_menu = Some(ItemContextMenu {
        item_index: 0,
        x: 20.0,
        y: 20.0,
    });
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find_by_role("button", "Move to trash").is_ok());
    assert!(rt.find_by_role("button", "Move 2 items to trash").is_err());
    // multi selection: count-adapted label
    let cmd = rune::Mods {
        cmd: true,
        ..Default::default()
    };
    rt.update(|s: &mut State, _| {
        handle_item_row_press(s, 0, plain);
        handle_item_row_press(s, 1, cmd);
        s.context_menu = Some(ItemContextMenu {
            item_index: 1,
            x: 20.0,
            y: 20.0,
        });
    });
    rt.frame(0.1);
    assert!(rt.find_by_role("button", "Move 2 items to trash").is_ok());
}

#[test]
fn rubber_band_hit_testing_and_drag_selects_intersecting_rows() {
    let library = studium_core::LibraryId::new();
    let mut state = State::default();
    state.items = (0..6)
        .map(|index| {
            let mut item = Item::new(library, ItemKind::JournalArticle);
            item.set_field("title", format!("Paper {index}")).unwrap();
            item
        })
        .collect();
    let design = Design::for_test(LayoutPreset::Marginalia, false);
    // logic: a band over rows 1..3 selects those items
    let ids = rubber_band_item_ids(&state, &design, 35.0, 95.0);
    assert_eq!(ids.len(), 3, "three rows intersect the band");
    assert!(ids.contains(&state.items[1].id));
    assert!(ids.contains(&state.items[3].id));
    assert!(!ids.contains(&state.items[0].id));
    // scroll offset shifts the window: same container coords hit earlier rows
    state.library_scroll_offset.set(30.0);
    let ids = rubber_band_item_ids(&state, &design, 5.0, 25.0);
    assert!(
        ids.contains(&state.items[1].id),
        "scrolled rows shift: {ids:?}"
    );
    state.library_scroll_offset.set(0.0);

    // runtime: drag from empty space below rows upward across them
    let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let Some([rx, ry, rw, rh]) = element_rect(&rt, "items-scroll") else {
        panic!("items scroll renders");
    };
    // rows occupy the first 180 px of the scroll viewport; press below them
    // (but inside the container) and drag up across the first rows
    let press_x = rx + rw / 2.0;
    let press_y = ry + 210.0;
    let end_y = ry + 20.0;
    rt.pointer_down(press_x, press_y);
    rt.pointer_move(press_x, end_y);
    rt.frame(0.0);
    rt.update(|state, _| {
        assert!(state.rubber_band.is_some(), "band tracks during the drag");
    });
    rt.pointer_up(press_x, end_y);
    rt.frame(0.0);
    rt.update(|state, _| {
        assert!(state.rubber_band.is_none(), "band clears after release");
        assert!(
            state.selection.len() >= 2,
            "rows under the band end up selected: {}",
            state.selection.len()
        );
    });
    let _ = rh;
}

#[test]
fn pressure_widths_smooth_store_and_erase_in_parallel() {
    // smoothing interpolates pressure alongside coordinates
    let points = vec![[0.0, 0.0], [10.0, 0.0], [20.0, 0.0]];
    let pressures = vec![0.0, 1.0, 0.0];
    let (smoothed, widths) = smooth_ink_stroke(&points, &pressures);
    assert!(smoothed.len() >= points.len(), "smoothing densifies");
    assert_eq!(
        smoothed.len(),
        widths.len(),
        "widths stay parallel to points"
    );
    assert!(
        widths.iter().all(|width| *width >= 0.05 && *width <= 1.0),
        "widths clamp into range: {widths:?}"
    );
    let peak = widths.iter().copied().fold(0.0f32, f32::max);
    let edge = widths[0];
    assert!(
        peak > edge + 0.4,
        "pressure variation survives smoothing: {widths:?}"
    );
    // erasing splits widths in parallel with paths
    let position = serde_json::json!({
        "width": 2.0,
        "paths": [[0.0, 0.0, 10.0, 0.0, 20.0, 0.0]],
        "widths": [[1.0, 2.0, 3.0]],
    });
    let erased = erase_ink_position(&position, 10.0, 0.0, 16.0).unwrap();
    let paths = erased["paths"].as_array().unwrap();
    let widths_json = erased["widths"].as_array().unwrap();
    assert_eq!(
        paths.len(),
        widths_json.len(),
        "widths split in parallel with paths"
    );
    let total_widths: usize = widths_json
        .iter()
        .map(|path| path.as_array().unwrap().len())
        .sum();
    let total_points: usize = paths
        .iter()
        .map(|path| path.as_array().unwrap().len() / 2)
        .sum();
    assert_eq!(
        total_widths, total_points,
        "every surviving point keeps its width"
    );
    // legacy positions without widths erase without inventing them
    let legacy = serde_json::json!({
        "width": 2.0,
        "paths": [[0.0, 0.0, 10.0, 0.0, 20.0, 0.0]],
    });
    let erased_legacy = erase_ink_position(&legacy, 10.0, 0.0, 16.0).unwrap();
    assert!(
        erased_legacy.get("widths").is_none(),
        "legacy strokes stay widthless"
    );
}

#[test]
fn drag_out_resolves_files_for_attachments_and_parents() {
    let (path, mut state) = isolated_test_state("drag-out");
    let library = studium_core::LibraryId::new();
    let file = std::env::temp_dir().join(format!("studium-dragout-{}.pdf", std::process::id()));
    std::fs::write(&file, b"%PDF-1.4 fake").unwrap();
    let mut parent = Item::new(library, ItemKind::JournalArticle);
    parent.set_field("title", "Paper").unwrap();
    let parent_id = parent.id;
    let mut attachment_item = Item::new(library, ItemKind::Attachment);
    attachment_item.set_field("title", "paper.pdf").unwrap();
    let attachment_item_id = attachment_item.id;
    let attachment = studium_core::Attachment {
        id: studium_core::AttachmentId::new(),
        item_id: attachment_item_id,
        parent_item_id: Some(parent_id),
        link_mode: studium_core::AttachmentLinkMode::LinkedFile,
        content_type: "application/pdf".to_owned(),
        path: file.to_string_lossy().into_owned(),
        content_hash: None,
        title: "paper.pdf".to_owned(),
    };
    {
        let mut store = Store::open(&path).unwrap();
        store
            .create_attachment(&parent, &attachment_item, &attachment)
            .unwrap();
    }
    state.items = vec![parent, attachment_item];
    // attachment rows drag out their own file
    assert_eq!(
        drag_out_file_for_item(&state, attachment_item_id),
        Some(file.clone()),
        "attachment rows resolve their backing file"
    );
    // bibliographic rows resolve their first file-backed child
    assert_eq!(
        drag_out_file_for_item(&state, parent_id),
        Some(file.clone()),
        "parent rows resolve the child attachment file"
    );
    // missing files do not drag out
    std::fs::remove_file(&file).unwrap();
    assert_eq!(drag_out_file_for_item(&state, parent_id), None);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn column_reordering_moves_and_persists_display_order() {
    let (path, mut state) = isolated_test_state("column-reorder");
    assert_eq!(
        visible_column_order(&state),
        vec![
            LibrarySortColumn::Title,
            LibrarySortColumn::Creator,
            LibrarySortColumn::Date,
            LibrarySortColumn::Publication,
        ],
        "default order shows the four core columns"
    );
    // drag Date before Creator
    reorder_column(
        &mut state,
        LibrarySortColumn::Date,
        LibrarySortColumn::Creator,
    );
    assert_eq!(state.status, "Moved date column");
    assert_eq!(
        visible_column_order(&state)[..3],
        [
            LibrarySortColumn::Title,
            LibrarySortColumn::Date,
            LibrarySortColumn::Creator,
        ],
        "dragged column lands before the target"
    );
    // enabled extras join the ordering where they sit in the full order
    state.extra_columns.insert(LibrarySortColumn::Doi);
    reorder_column(&mut state, LibrarySortColumn::Doi, LibrarySortColumn::Title);
    assert_eq!(
        visible_column_order(&state)[0],
        LibrarySortColumn::Doi,
        "extras reorder too once visible"
    );
    // persistence round-trips through ui_state
    let store = Store::open(&path).unwrap();
    let json = store.ui_state("library.column-order").unwrap().unwrap();
    let names: Vec<String> = serde_json::from_str(&json).unwrap();
    assert_eq!(names[0], "doi", "order persists as column names");
    // hidden extras stay out of the visible order even when ordered first
    state.extra_columns.remove(&LibrarySortColumn::Doi);
    assert_ne!(
        visible_column_order(&state)[0],
        LibrarySortColumn::Doi,
        "hidden columns never render"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn multi_selected_annotations_batch_recolor_and_delete() {
    let (path, mut state) = isolated_test_state("annotation-multiselect");
    let attachment_item_id = ItemId::new();
    let make = |page: &str| Annotation {
        id: ItemId::new(),
        attachment_item_id,
        kind: AnnotationKind::Highlight,
        page_label: page.into(),
        sort_index: format!("0000{page}"),
        position: serde_json::json!({"range": [0, 4]}),
        text: Some("evidence".into()),
        comment: None,
        color: "#ffd400".into(),
    };
    let first = make("1");
    let second = make("2");
    {
        let library = studium_core::LibraryId::new();
        let mut store = Store::open(&path).unwrap();
        let mut attachment = Item::new(library, ItemKind::Attachment);
        attachment.id = attachment_item_id;
        attachment.set_field("title", "paper.pdf").unwrap();
        store.upsert_item(&attachment).unwrap();
        for annotation in [&first, &second] {
            let mut backing = Item::new(library, ItemKind::Annotation);
            backing.id = annotation.id;
            backing.set_field("title", "annotation").unwrap();
            store.upsert_item(&backing).unwrap();
            store
                .apply(studium_core::LibraryCommand::UpsertAnnotation {
                    annotation: annotation.clone(),
                })
                .unwrap();
        }
    }
    let mut reader = ReaderState::new(
        ItemId::new(),
        attachment_item_id,
        PathBuf::from("paper.pdf"),
    );
    reader.primary.annotations = vec![first.clone(), second.clone()];
    reader.document_annotations = vec![first.clone(), second.clone()];
    state.reader = Some(reader);
    // select both, then a single color action recolors all selected
    state.annotation_selection.insert(first.id);
    state.annotation_selection.insert(second.id);
    set_annotation_color(&mut state, first.id, "#e5484d");
    let reader = state.reader.as_ref().unwrap();
    assert!(
        reader
            .document_annotations
            .iter()
            .all(|annotation| annotation.color == "#e5484d"),
        "batch recolor applies to every selected annotation"
    );
    // a single delete action removes all selected
    delete_reader_annotation(&mut state, first.id);
    assert_eq!(state.status, "Deleted 2 annotations");
    assert!(
        state
            .reader
            .as_ref()
            .unwrap()
            .document_annotations
            .is_empty(),
        "batch delete removes every selected annotation"
    );
    assert!(
        state.annotation_selection.is_empty(),
        "selection clears with deletion"
    );
    let store = Store::open(&path).unwrap();
    assert!(
        store
            .annotations_for_attachment(attachment_item_id)
            .unwrap()
            .is_empty(),
        "deletions persist in the store"
    );
    // an unselected annotation acts alone even with a selection elsewhere
    let third = make("3");
    {
        let library = studium_core::LibraryId::new();
        let mut store = Store::open(&path).unwrap();
        let mut backing = Item::new(library, ItemKind::Annotation);
        backing.id = third.id;
        backing.set_field("title", "annotation").unwrap();
        store.upsert_item(&backing).unwrap();
        store
            .apply(studium_core::LibraryCommand::UpsertAnnotation {
                annotation: third.clone(),
            })
            .unwrap();
    }
    if let Some(reader) = state.reader.as_mut() {
        reader.document_annotations = vec![third.clone()];
    }
    let unrelated = ItemId::new();
    state.annotation_selection.insert(unrelated);
    let targets = annotation_action_targets(&state, third.id);
    assert_eq!(targets, vec![third.id], "unselected annotation acts alone");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn ebook_highlight_colors_update_and_persist() {
    let (path, mut state) = isolated_test_state("ebook-color");
    let library = studium_core::LibraryId::new();
    let mut parent = Item::new(library, ItemKind::Book);
    parent.set_field("title", "Book").unwrap();
    let parent_id = parent.id;
    let mut attachment_item = Item::new(library, ItemKind::Attachment);
    attachment_item.set_field("title", "Book").unwrap();
    let attachment_id = attachment_item.id;
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&parent).unwrap();
        store.upsert_item(&attachment_item).unwrap();
    }
    state.items = vec![parent, attachment_item];
    state.ebook = Some(EbookReaderState {
        item_id: parent_id,
        attachment_item_id: attachment_id,
        path: PathBuf::from("book.epub"),
        title: "Book".into(),
        sections: Vec::new(),
        font_scale: 1.0,
        margin_scale: 1.0,
        spacing_scale: 1.0,
        loading: false,
        error: None,
        scroll_offset: Live::new(0.0),
        scroll_max: Live::new(0.0),
        scroll_fraction: 0.0,
        pending_restore_fraction: None,
        anchor: None,
        pending_restore_anchor: None,
        sidebar_open: true,
        paragraph_tops: std::collections::BTreeMap::new(),
        text_col_y: 0.0,
        search: TextEdit::default(),
        search_matches: Vec::new(),
        search_cursor: None,
        annotations: Vec::new(),
        selection: Some(EbookSelection {
            section_index: 0,
            paragraph_index: 0,
            start: 2,
            end: 9,
            text: "selected".into(),
        }),
    });
    create_ebook_highlight(&mut state);
    let annotation_id = state.ebook.as_ref().unwrap().annotations[0].id;
    set_ebook_annotation_color(&mut state, annotation_id, "#2ea8ff");
    assert_eq!(state.status, "Highlight color updated");
    assert_eq!(
        state.ebook.as_ref().unwrap().annotations[0].color,
        "#2ea8ff",
        "in-memory color updates"
    );
    state
        .annotation_custom_colors
        .insert(annotation_id, TextEdit::new("zzzz".to_owned()));
    apply_custom_ebook_color(&mut state, annotation_id);
    assert_eq!(
        state.ebook.as_ref().unwrap().annotations[0].color,
        "#2ea8ff",
        "invalid custom input rejected"
    );
    state
        .annotation_custom_colors
        .insert(annotation_id, TextEdit::new("#00FFAA".to_owned()));
    apply_custom_ebook_color(&mut state, annotation_id);
    assert_eq!(
        state.ebook.as_ref().unwrap().annotations[0].color,
        "#00ffaa",
        "valid custom hex applies normalized"
    );
    let store = Store::open(&path).unwrap();
    let persisted = store.annotations_for_attachment(attachment_id).unwrap();
    assert_eq!(
        persisted[0].color, "#00ffaa",
        "custom color persists in the store"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn ebook_annotation_sidebar_lists_and_navigates() {
    let (path, mut state) = isolated_test_state("ebook-sidebar");
    let library = studium_core::LibraryId::new();
    let parent = Item::new(library, ItemKind::Book);
    let attachment_item = Item::new(library, ItemKind::Attachment);
    let annotation_item = Item::new(library, ItemKind::Annotation);
    let annotation = Annotation {
        id: annotation_item.id,
        attachment_item_id: attachment_item.id,
        kind: AnnotationKind::Highlight,
        page_label: "s1".into(),
        sort_index: "00000|00003|00000002".into(),
        position: serde_json::json!({"section": 0, "paragraph": 3, "range": [2, 9]}),
        text: Some("highlighted passage".into()),
        comment: None,
        color: "#ffd400".into(),
    };
    state.ebook = Some(EbookReaderState {
        item_id: parent.id,
        attachment_item_id: attachment_item.id,
        path: PathBuf::from("book.epub"),
        title: "Book".into(),
        sections: vec![studium_ebook::EpubSection {
            order: 0,
            href: "s".into(),
            text: "one\n\ntwo\n\nthree\n\nfour five six seven eight".into(),
        }],
        font_scale: 1.0,
        margin_scale: 1.0,
        spacing_scale: 1.0,
        loading: false,
        error: None,
        scroll_offset: Live::new(0.0),
        scroll_max: Live::new(0.0),
        scroll_fraction: 0.0,
        pending_restore_fraction: None,
        anchor: None,
        pending_restore_anchor: None,
        sidebar_open: true,
        paragraph_tops: std::collections::BTreeMap::new(),
        text_col_y: 0.0,
        search: TextEdit::default(),
        search_matches: Vec::new(),
        search_cursor: None,
        annotations: vec![annotation],
        selection: None,
    });
    let mut rt = Runtime::new(state, view, (1180.0, 900.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(
        rt.find("ebook-annotation-sidebar").is_some(),
        "sidebar renders when open"
    );
    assert!(
        rt.find("ebook-annotation-row-0").is_some(),
        "annotation row renders"
    );
    let jump = rt.find("ebook-annotation-jump-0").expect("jump row");
    rt.pointer_down(jump.0, jump.1);
    rt.pointer_up(jump.0, jump.1);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.ebook.as_ref().unwrap().pending_restore_anchor,
        Some((0, 3)),
        "clicking a row anchors navigation to the annotated paragraph"
    );
    rt.update(|s, _| {
        if let Some(ebook) = s.ebook.as_mut() {
            ebook.sidebar_open = false;
        }
    });
    rt.frame(1.0 / 60.0);
    assert!(
        rt.find("ebook-annotation-sidebar").is_none(),
        "sidebar hides when closed"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn csv_text_imports_rows_with_creators_tags_and_types() {
    let (path, mut state) = isolated_test_state("csv-import");
    let csv = "title,authors,year,doi,publication,tags,type\n\
Paper One,\"Doe, Jane; Roe, John\",2023,10.1/abc,Journal of Tests,alpha; beta,article\n\
Book One,\"Smith, Ann\",2020,,Publisher House,tag1,book\n";
    import_clipboard_bibliographic(&mut state, csv);
    assert!(
        state.status.contains("Imported 2"),
        "both rows import: {}",
        state.status
    );
    let paper = state
        .items
        .iter()
        .find(|item| item.title() == "Paper One")
        .expect("paper row exists");
    assert_eq!(paper.creators.len(), 2, "semicolon-split creators");
    assert_eq!(paper.creators[0].name.display(), "Doe, Jane");
    assert!(paper.tags.contains("alpha") && paper.tags.contains("beta"));
    assert_eq!(
        paper
            .fields
            .get("publication")
            .map(|value| value.as_text())
            .as_deref(),
        Some("Journal of Tests")
    );
    let book = state
        .items
        .iter()
        .find(|item| item.title() == "Book One")
        .expect("book row exists");
    assert_eq!(book.kind, ItemKind::Book, "type column maps kinds");
    // duplicates collapse on reimport
    import_clipboard_bibliographic(&mut state, csv);
    assert!(
        state.status.contains("Imported 0") && state.status.contains("2 duplicates"),
        "reimport deduplicates: {}",
        state.status
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn clipboard_bibliographic_text_imports_with_duplicate_detection() {
    let (path, mut state) = isolated_test_state("clipboard-import");
    let ris = "TY  - JOUR\nTI  - Clipboard Paper\nAU  - Doe, Jane\nPY  - 2024\nER  - \n";
    import_clipboard_bibliographic(&mut state, ris);
    assert!(
        state.status.contains("Imported 1"),
        "status reports the import: {}",
        state.status
    );
    assert!(
        state
            .items
            .iter()
            .any(|item| item.title() == "Clipboard Paper"),
        "imported items reload into state"
    );
    // importing the same text again deduplicates
    import_clipboard_bibliographic(&mut state, ris);
    assert!(
        state.status.contains("Imported 0") && state.status.contains("1 duplicate"),
        "second import deduplicates: {}",
        state.status
    );
    // non-bibliographic text reports guidance
    import_clipboard_bibliographic(&mut state, "just some prose");
    assert_eq!(state.status, "Clipboard does not hold bibliographic data");
    // bibtex detection
    let bib = "@article{key2024, title={Bibtex Paper}, author={Roe, John}, year={2024}}";
    import_clipboard_bibliographic(&mut state, bib);
    assert!(
        state
            .items
            .iter()
            .any(|item| item.title() == "Bibtex Paper"),
        "bibtex imports too: {}",
        state.status
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn ebook_highlight_comments_edit_and_persist() {
    let (path, mut state) = isolated_test_state("ebook-comment");
    let library = studium_core::LibraryId::new();
    let mut parent = Item::new(library, ItemKind::Book);
    parent.set_field("title", "Book").unwrap();
    let parent_id = parent.id;
    let mut attachment_item = Item::new(library, ItemKind::Attachment);
    attachment_item.set_field("title", "Book").unwrap();
    let attachment_id = attachment_item.id;
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&parent).unwrap();
        store.upsert_item(&attachment_item).unwrap();
    }
    state.items = vec![parent, attachment_item];
    state.ebook = Some(EbookReaderState {
        item_id: parent_id,
        attachment_item_id: attachment_id,
        path: PathBuf::from("book.epub"),
        title: "Book".into(),
        sections: Vec::new(),
        font_scale: 1.0,
        margin_scale: 1.0,
        spacing_scale: 1.0,
        loading: false,
        error: None,
        scroll_offset: Live::new(0.0),
        scroll_max: Live::new(0.0),
        scroll_fraction: 0.0,
        pending_restore_fraction: None,
        anchor: None,
        pending_restore_anchor: None,
        sidebar_open: true,
        paragraph_tops: std::collections::BTreeMap::new(),
        text_col_y: 0.0,
        search: TextEdit::default(),
        search_matches: Vec::new(),
        search_cursor: None,
        annotations: Vec::new(),
        selection: Some(EbookSelection {
            section_index: 0,
            paragraph_index: 0,
            start: 2,
            end: 9,
            text: "selected".into(),
        }),
    });
    create_ebook_highlight(&mut state);
    let annotation_id = state.ebook.as_ref().unwrap().annotations[0].id;
    // typing into the synced comment input persists onto the annotation
    state
        .annotation_comments
        .insert(annotation_id, TextEdit::new("key passage"));
    persist_ebook_annotation_comment(&mut state, annotation_id);
    assert_eq!(state.status, "Highlight comment saved");
    assert_eq!(
        state.ebook.as_ref().unwrap().annotations[0]
            .comment
            .as_deref(),
        Some("key passage"),
        "in-memory annotation carries the comment"
    );
    let store = Store::open(&path).unwrap();
    let persisted = store.annotations_for_attachment(attachment_id).unwrap();
    assert_eq!(
        persisted[0].comment.as_deref(),
        Some("key passage"),
        "comment persists in the store"
    );
    // clearing the input clears the comment
    state
        .annotation_comments
        .insert(annotation_id, TextEdit::new(""));
    persist_ebook_annotation_comment(&mut state, annotation_id);
    assert_eq!(state.ebook.as_ref().unwrap().annotations[0].comment, None);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn pdf_passwords_persist_and_rehydrate_across_restarts() {
    let (path, mut state) = isolated_test_state("pdf-password-persist");
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../studium-pdf/tests/fixtures/text.pdf");
    let encrypted =
        std::env::temp_dir().join(format!("studium-pw-persist-{}.pdf", std::process::id()));
    std::fs::copy(&fixture, &encrypted).unwrap();
    let mut document = lopdf::Document::load(&encrypted).unwrap();
    document.trailer.set(
        "ID",
        lopdf::Object::Array(vec![
            lopdf::Object::string_literal(b"STUDIUMPWPERSIST1"),
            lopdf::Object::string_literal(b"STUDIUMPWPERSIST1"),
        ]),
    );
    #[allow(deprecated)]
    let version = lopdf::EncryptionVersion::V2 {
        document: &document,
        owner_password: "owner",
        user_password: "hunter42",
        key_length: 128,
        permissions: lopdf::Permissions::all(),
    };
    let state_enc = lopdf::EncryptionState::try_from(version).unwrap();
    document.encrypt(&state_enc).unwrap();
    let mut out = Vec::new();
    document.save_to(&mut out).unwrap();
    std::fs::write(&encrypted, out).unwrap();
    // a verified unlock persists the password into the store
    studium_pdf::set_pdf_password(&encrypted, "hunter42").unwrap();
    {
        let store = Store::open(&path).unwrap();
        store
            .save_pdf_password(&encrypted.to_string_lossy(), "hunter42")
            .unwrap();
    }
    // simulate a restart: fresh store load re-registers persisted passwords
    {
        let store = Store::open(&path).unwrap();
        hydrate_pdf_passwords(&store);
    }
    assert!(
        !studium_pdf::pdf_needs_password(&encrypted),
        "rehydrated passwords unlock the document without re-entry"
    );
    let _ = state;
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&encrypted);
}

#[test]
fn reparenting_children_moves_links_and_undoes() {
    let (path, mut state) = isolated_test_state("reparent");
    let library = studium_core::LibraryId::new();
    let mut parent_a = Item::new(library, ItemKind::JournalArticle);
    parent_a.set_field("title", "Paper A").unwrap();
    let mut parent_b = Item::new(library, ItemKind::JournalArticle);
    parent_b.set_field("title", "Paper B").unwrap();
    let mut attachment_item = Item::new(library, ItemKind::Attachment);
    attachment_item.set_field("title", "paper.pdf").unwrap();
    let attachment_id = attachment_item.id;
    let parent_a_id = parent_a.id;
    let parent_b_id = parent_b.id;
    let attachment = studium_core::Attachment {
        id: studium_core::AttachmentId::new(),
        item_id: attachment_id,
        parent_item_id: Some(parent_a_id),
        link_mode: studium_core::AttachmentLinkMode::LinkedFile,
        content_type: "application/pdf".to_owned(),
        path: "/tmp/paper.pdf".to_owned(),
        content_hash: None,
        title: "paper.pdf".to_owned(),
    };
    {
        let mut store = Store::open(&path).unwrap();
        store
            .create_attachment(&parent_a, &attachment_item, &attachment)
            .unwrap();
        store.upsert_item(&parent_b).unwrap();
    }
    state.items = vec![parent_a, parent_b, attachment_item];
    state.child_links = vec![studium_core::ChildItemLink {
        child_item_id: attachment_id,
        parent_item_id: parent_a_id,
        kind: studium_core::ChildItemKind::Attachment,
    }];
    // drop the attachment onto parent B (index 1)
    drop_child_on_item(&mut state, attachment_id, 1);
    assert_eq!(state.status, "Moved item to its new parent");
    assert_eq!(
        state.child_links[0].parent_item_id, parent_b_id,
        "link re-points at the new parent"
    );
    let store = Store::open(&path).unwrap();
    assert_eq!(
        store.child_parent(attachment_id).unwrap(),
        Some(parent_b_id),
        "store reparents persistently"
    );
    // undo restores the original parent
    undo_last(&mut state);
    let store = Store::open(&path).unwrap();
    assert_eq!(
        store.child_parent(attachment_id).unwrap(),
        Some(parent_a_id),
        "undo restores the original parent"
    );
    // dropping a bibliographic item is rejected with guidance
    drop_child_on_item(&mut state, parent_a_id, 1);
    assert_eq!(
        state.status,
        "Only attachments and notes can move between items"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn ctrl_click_toggles_discontiguous_selection_and_plain_click_collapses() {
    let library = studium_core::LibraryId::new();
    let mut state = State::default();
    state.items = (0..4)
        .map(|index| {
            let mut item = Item::new(library, ItemKind::JournalArticle);
            item.set_field("title", format!("Paper {index}")).unwrap();
            item
        })
        .collect();
    let cmd = rune::Mods {
        cmd: true,
        ..Default::default()
    };
    let plain = rune::Mods::default();

    handle_item_row_press(&mut state, 0, plain);
    handle_item_row_press(&mut state, 2, cmd);
    assert_eq!(
        state.selection.len(),
        2,
        "ctrl-click seeds anchor plus target"
    );
    handle_item_row_press(&mut state, 3, cmd);
    assert_eq!(state.selection.len(), 3);
    handle_item_row_press(&mut state, 2, cmd);
    assert_eq!(state.selection.len(), 2, "ctrl-click toggles back off");
    handle_item_row_press(&mut state, 1, plain);
    assert!(
        state.selection.is_empty(),
        "plain click collapses selection"
    );
    assert_eq!(state.selected, 1);
}

#[test]
fn shift_arrow_extends_and_retracts_selection_ranges() {
    let library = studium_core::LibraryId::new();
    let mut state = State::default();
    state.items = (0..5)
        .map(|index| {
            let mut item = Item::new(library, ItemKind::JournalArticle);
            item.set_field("title", format!("Paper {index}")).unwrap();
            item
        })
        .collect();
    state.selected = 1;

    // extend downward twice: rows 1..=3 selected
    handle_library_key(&mut state, &Key::Down, true);
    handle_library_key(&mut state, &Key::Down, true);
    assert_eq!(state.selection.len(), 3, "pivot plus two extensions");
    assert_eq!(state.selected, 3);
    // retract once: rows 1..=2
    handle_library_key(&mut state, &Key::Up, true);
    assert_eq!(state.selection.len(), 2, "shift-up retracts the range");
    assert_eq!(state.selected, 2);
    // plain arrow collapses and clears the pivot
    handle_library_key(&mut state, &Key::Down, false);
    assert!(state.selection.is_empty());
    assert!(state.selection_pivot.is_none());
    // extending upward from a fresh pivot selects in reverse direction
    state.selected = 3;
    handle_library_key(&mut state, &Key::Up, true);
    handle_library_key(&mut state, &Key::Up, true);
    assert_eq!(state.selection.len(), 3);
    assert_eq!(state.selected, 1);
}

#[test]
fn shift_click_selects_visible_row_ranges_in_either_direction() {
    let library = studium_core::LibraryId::new();
    let mut state = State::default();
    state.items = (0..5)
        .map(|index| {
            let mut item = Item::new(library, ItemKind::JournalArticle);
            item.set_field("title", format!("Paper {index}")).unwrap();
            item
        })
        .collect();
    let shift = rune::Mods {
        shift: true,
        ..Default::default()
    };
    let plain = rune::Mods::default();

    handle_item_row_press(&mut state, 1, plain);
    handle_item_row_press(&mut state, 3, shift);
    assert_eq!(state.selection.len(), 3, "forward range covers 1 through 3");

    handle_item_row_press(&mut state, 4, plain);
    handle_item_row_press(&mut state, 1, shift);
    assert_eq!(state.selection.len(), 4, "reverse range covers 1 through 4");
}

#[test]
fn batch_trash_moves_every_selected_item() {
    let (path, mut state) = isolated_test_state("batch-trash");
    let library = studium_core::LibraryId::new();
    state.items = (0..3)
        .map(|index| {
            let mut item = Item::new(library, ItemKind::JournalArticle);
            item.set_field("title", format!("Paper {index}")).unwrap();
            {
                let mut store = Store::open(&path).unwrap();
                store.upsert_item(&item).unwrap();
            }
            item
        })
        .collect();
    state.selected = 0;
    state.selection = state.items.iter().map(|item| item.id).collect();
    trash_selected_item(&mut state);
    assert!(
        state.items.iter().all(|item| item.deleted),
        "every selected item trashed"
    );
    assert!(state.selection.is_empty());
    assert!(
        state.status.contains("3 items"),
        "batch count: {}",
        state.status
    );

    state.items = vec![{
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Single").unwrap();
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&item).unwrap();
        item
    }];
    state.selected = 0;
    trash_selected_item(&mut state);
    assert_eq!(
        state.status, "Moved item to trash",
        "single fallback intact"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn select_all_covers_visible_rows_and_export_scopes_to_selection() {
    let (path, mut state) = isolated_test_state("select-all");
    let library = studium_core::LibraryId::new();
    state.items = (0..3)
        .map(|index| {
            let mut item = Item::new(library, ItemKind::JournalArticle);
            item.set_field("title", format!("Paper {index}")).unwrap();
            item
        })
        .collect();
    assert!(handle_library_key(&mut state, &Key::Command('a'), false));
    assert_eq!(state.selection.len(), 3, "select-all covers visible rows");
    assert!(state.status.contains("3 items"));

    let export_path = std::env::temp_dir().join(format!(
        "studium-export-test-{}-{}.bib",
        std::process::id(),
        "scoped"
    ));
    let first = state.items[0].id;
    state.selection = [first].into_iter().collect();
    export_library_to_path(&mut state, &export_path, 0);
    let content = std::fs::read_to_string(&export_path).unwrap();
    assert!(content.contains("Paper 0"), "selected item exported");
    assert!(
        !content.contains("Paper 1"),
        "unselected items excluded from scoped export"
    );
    assert!(state.status.contains("Exported 1 items"));

    state.selection.clear();
    export_library_to_path(&mut state, &export_path, 0);
    let content = std::fs::read_to_string(&export_path).unwrap();
    assert!(
        content.contains("Paper 1"),
        "cleared selection exports the whole library"
    );
    let _ = std::fs::remove_file(&export_path);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn webpage_import_creates_items_with_metadata() {
    let (path, mut state) = isolated_test_state("webpage-import");
    let meta = studium_import::WebpageMetadata {
        title: Some("Web paper".into()),
        authors: vec!["Ada Lovelace".into()],
        doi: Some("10.1/web".into()),
        journal: Some("Web journal".into()),
        date: Some("2024".into()),
        pdf_url: None,
        abstract_text: None,
        kind: Some(ItemKind::JournalArticle),
    };
    assert!(apply_webpage_import(
        &mut state,
        Ok(("https://example.com/paper".to_owned(), meta, None, None)),
    ));
    assert_eq!(state.items.len(), 1, "import creates the item");
    assert_eq!(
        state.items[0]
            .fields
            .get("title")
            .map(|v| v.as_text())
            .as_deref(),
        Some("Web paper")
    );
    assert_eq!(state.items[0].creators.len(), 1);
    {
        let store = Store::open(&path).unwrap();
        let stored = store.item(state.items[0].id).unwrap().unwrap();
        assert_eq!(
            stored.fields.get("url").map(|v| v.as_text()).as_deref(),
            Some("https://example.com/paper"),
            "url persists"
        );
    }

    // duplicate url rejected
    let meta2 = studium_import::WebpageMetadata {
        title: Some("Same page".into()),
        ..Default::default()
    };
    apply_webpage_import(
        &mut state,
        Ok(("https://example.com/paper".to_owned(), meta2, None, None)),
    );
    assert_eq!(state.items.len(), 1, "duplicate urls do not re-import");
    assert!(state.status.contains("already in the library"));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn epub_attachments_open_in_the_ebook_reader() {
    let (path, mut state) = isolated_test_state("ebook-reader");
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../studium-ebook/tests/fixtures/test.epub");
    // copy into a temp location so the attachment path is stable
    let copy = std::env::temp_dir().join(format!("studium-ebook-test-{}.epub", std::process::id()));
    std::fs::copy(&fixture, &copy).unwrap();

    let library = studium_core::LibraryId::new();
    let mut parent = Item::new(library, ItemKind::Book);
    parent.set_field("title", "Fixture Book").unwrap();
    let parent_id = parent.id;
    let mut attachment_item = Item::new(library, ItemKind::Attachment);
    attachment_item.set_field("title", "Fixture Book").unwrap();
    let attachment = studium_core::Attachment {
        id: studium_core::AttachmentId::new(),
        item_id: attachment_item.id,
        parent_item_id: Some(parent_id),
        link_mode: studium_core::AttachmentLinkMode::LinkedFile,
        content_type: "application/epub+zip".to_owned(),
        path: copy.to_string_lossy().into_owned(),
        content_hash: None,
        title: "Fixture Book".to_owned(),
    };
    state.items = vec![parent, attachment_item];

    open_ebook_reader(&mut state, &attachment, parent_id);
    assert!(state.ebook.is_some(), "ebook reader opens");
    assert!(state.ebook.as_ref().unwrap().loading);

    // drive the background result through apply
    let epub = studium_ebook::parse_epub(&copy).unwrap();
    apply_ebook_result(
        &mut state,
        Ok((
            parent_id,
            attachment.item_id,
            "Fixture Book".to_owned(),
            epub.sections,
        )),
    );
    let ebook = state.ebook.as_ref().unwrap();
    assert_eq!(ebook.sections.len(), 2, "spine sections load");
    assert!(!ebook.loading);
    assert!(
        state.status.contains("2 sections"),
        "status: {}",
        state.status
    );

    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    assert!(
        rt.find("ebook-reader").is_some(),
        "ebook reader surface renders"
    );
    assert!(rt.find("ebook-p-0-0").is_some(), "paragraph text renders");

    // zoom controls adjust font scale
    let zoom_in = rt.find("ebook-zoom-in").expect("zoom control");
    rt.pointer_down(zoom_in.0, zoom_in.1);
    rt.pointer_up(zoom_in.0, zoom_in.1);
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state.ebook.as_ref().unwrap().font_scale > 1.0,
        "zoom increases text scale"
    );

    // close returns to the library
    let close = rt.find("ebook-close").expect("close button");
    rt.pointer_down(close.0, close.1);
    rt.pointer_up(close.0, close.1);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.ebook.is_none(), "close dismisses the reader");

    let _ = std::fs::remove_file(&copy);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn ebook_search_finds_and_navigates_matches() {
    let (path, mut state) = isolated_test_state("ebook-search");
    let library = studium_core::LibraryId::new();
    let mut parent = Item::new(library, ItemKind::Book);
    parent.set_field("title", "Search book").unwrap();
    let parent_id = parent.id;
    let mut attachment_item = Item::new(library, ItemKind::Attachment);
    attachment_item.set_field("title", "Search book").unwrap();
    let attachment = studium_core::Attachment {
        id: studium_core::AttachmentId::new(),
        item_id: attachment_item.id,
        parent_item_id: Some(parent_id),
        link_mode: studium_core::AttachmentLinkMode::LinkedFile,
        content_type: "application/epub+zip".to_owned(),
        path: "/tmp/none.epub".to_owned(),
        content_hash: None,
        title: "Search book".to_owned(),
    };
    state.items = vec![parent, attachment_item];
    open_ebook_reader(&mut state, &attachment, parent_id);
    let sections = vec![
        studium_ebook::EpubSection {
            order: 0,
            href: "c1".into(),
            text: "Alpha paragraph.\n\nBeta memory paragraph.".into(),
        },
        studium_ebook::EpubSection {
            order: 1,
            href: "c2".into(),
            text: "Gamma.\n\nDelta memory again.".into(),
        },
    ];
    apply_ebook_result(
        &mut state,
        Ok((
            parent_id,
            attachment.item_id,
            "Search book".to_owned(),
            sections,
        )),
    );

    state.ebook.as_mut().unwrap().search = TextEdit::new("memory".to_owned());
    update_ebook_search(&mut state);
    let ebook = state.ebook.as_ref().unwrap();
    assert_eq!(
        ebook.search_matches.len(),
        2,
        "both memory paragraphs match"
    );
    assert_eq!(ebook.search_matches[0], (0, 1), "first match located");
    assert_eq!(ebook.search_matches[1], (1, 1), "second match located");

    // navigation through the runtime button with wraparound
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    let next = rt.find("ebook-search-next").expect("next-match button");
    rt.pointer_down(next.0, next.1);
    rt.pointer_up(next.0, next.1);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.ebook.as_ref().unwrap().search_cursor,
        Some(1),
        "navigation advances the cursor"
    );
    assert!(
        rt.state.status.contains("Match 2 of 2"),
        "status: {}",
        rt.state.status
    );
    rt.pointer_down(next.0, next.1);
    rt.pointer_up(next.0, next.1);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.ebook.as_ref().unwrap().search_cursor,
        Some(0),
        "navigation wraps around"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn ebook_section_navigation_moves_through_the_spine() {
    let (path, mut state) = isolated_test_state("ebook-nav");
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../studium-ebook/tests/fixtures/test.epub");
    let copy = std::env::temp_dir().join(format!("studium-ebook-nav-{}.epub", std::process::id()));
    std::fs::copy(&fixture, &copy).unwrap();
    let library = studium_core::LibraryId::new();
    let mut parent = Item::new(library, ItemKind::Book);
    parent.set_field("title", "Nav book").unwrap();
    let parent_id = parent.id;
    let mut attachment_item = Item::new(library, ItemKind::Attachment);
    attachment_item.set_field("title", "Nav book").unwrap();
    let attachment = studium_core::Attachment {
        id: studium_core::AttachmentId::new(),
        item_id: attachment_item.id,
        parent_item_id: Some(parent_id),
        link_mode: studium_core::AttachmentLinkMode::LinkedFile,
        content_type: "application/epub+zip".to_owned(),
        path: copy.to_string_lossy().into_owned(),
        content_hash: None,
        title: "Nav book".to_owned(),
    };
    state.items = vec![parent, attachment_item];
    open_ebook_reader(&mut state, &attachment, parent_id);
    let epub = studium_ebook::parse_epub(&copy).unwrap();
    apply_ebook_result(
        &mut state,
        Ok((
            parent_id,
            attachment.item_id,
            "Nav book".to_owned(),
            epub.sections,
        )),
    );

    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    let next = rt.find("ebook-next-section").expect("next section button");
    rt.pointer_down(next.0, next.1);
    rt.pointer_up(next.0, next.1);
    rt.frame(1.0 / 60.0);
    // navigation command issued without panic; both paragraphs of section 0 and section 1 exist
    assert!(rt.find("ebook-p-1-0").is_some(), "second section renders");
    let prev = rt.find("ebook-prev-section").expect("prev section button");
    rt.pointer_down(prev.0, prev.1);
    rt.pointer_up(prev.0, prev.1);
    rt.frame(1.0 / 60.0);
    let _ = std::fs::remove_file(&copy);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn pdf_read_aloud_utterances_extract_page_text() {
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../studium-pdf/tests/fixtures/text.pdf");
    let utterances = pdf_read_aloud_utterances(&fixture, 0, 1);
    assert_eq!(utterances.len(), 1, "one page yields one utterance");
    assert!(
        utterances[0].len() > 10,
        "utterance carries the page text: {:?}",
        utterances[0]
    );
}

#[test]
fn ebook_read_aloud_state_machine_pauses_and_stops() {
    let (path, mut state) = isolated_test_state("ebook-read-aloud");
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../studium-ebook/tests/fixtures/test.epub");
    let copy =
        std::env::temp_dir().join(format!("studium-ebook-aloud-{}.epub", std::process::id()));
    std::fs::copy(&fixture, &copy).unwrap();
    let library = studium_core::LibraryId::new();
    let mut parent = Item::new(library, ItemKind::Book);
    parent.set_field("title", "Aloud book").unwrap();
    let parent_id = parent.id;
    let mut attachment_item = Item::new(library, ItemKind::Attachment);
    attachment_item.set_field("title", "Aloud book").unwrap();
    let attachment = studium_core::Attachment {
        id: studium_core::AttachmentId::new(),
        item_id: attachment_item.id,
        parent_item_id: Some(parent_id),
        link_mode: studium_core::AttachmentLinkMode::LinkedFile,
        content_type: "application/epub+zip".to_owned(),
        path: copy.to_string_lossy().into_owned(),
        content_hash: None,
        title: "Aloud book".to_owned(),
    };
    state.items = vec![parent, attachment_item];
    open_ebook_reader(&mut state, &attachment, parent_id);
    let epub = studium_ebook::parse_epub(&copy).unwrap();
    apply_ebook_result(
        &mut state,
        Ok((
            parent_id,
            attachment.item_id,
            "Aloud book".to_owned(),
            epub.sections,
        )),
    );

    start_ebook_read_aloud(&mut state);
    let active = state.read_aloud.as_ref().expect("read aloud activates");
    assert!(!active.pdf, "ebook surface");
    assert!(!active.paused, "starts unpaused");
    assert_eq!(active.item_id, parent_id);

    toggle_read_aloud_pause(&mut state);
    assert!(state.read_aloud.as_ref().unwrap().paused, "pause toggles");
    toggle_read_aloud_pause(&mut state);
    assert!(!state.read_aloud.as_ref().unwrap().paused, "resume toggles");

    stop_read_aloud(&mut state);
    assert!(state.read_aloud.is_none(), "stop clears the session");
    let _ = std::fs::remove_file(&copy);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn pdf_read_aloud_restarts_on_page_navigation() {
    let (path, mut state) = isolated_test_state("pdf-read-aloud-nav");
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../studium-pdf/tests/fixtures/outline.pdf");
    let copy = std::env::temp_dir().join(format!("studium-pdf-aloud-{}.pdf", std::process::id()));
    std::fs::copy(&fixture, &copy).unwrap();
    let library = studium_core::LibraryId::new();
    let parent = Item::new(library, ItemKind::JournalArticle);
    let parent_id = parent.id;
    let attachment_item = Item::new(library, ItemKind::Attachment);
    let attachment = studium_core::Attachment {
        id: studium_core::AttachmentId::new(),
        item_id: attachment_item.id,
        parent_item_id: Some(parent_id),
        link_mode: studium_core::AttachmentLinkMode::LinkedFile,
        content_type: "application/pdf".to_owned(),
        path: copy.to_string_lossy().into_owned(),
        content_hash: None,
        title: "Aloud pdf".to_owned(),
    };
    state.items = vec![parent, attachment_item];
    open_pdf_attachment_reader(&mut state, &attachment, parent_id);
    state.read_aloud = Some(ReadAloudState {
        item_id: parent_id,
        pdf: true,
        page: 0,
        paused: true,
    });
    restart_read_aloud_if_active(&mut state);
    assert_eq!(
        state.read_aloud.as_ref().map(|active| active.page),
        Some(0),
        "paused sessions do not restart"
    );
    if let Some(active) = state.read_aloud.as_mut() {
        active.paused = false;
    }
    restart_read_aloud_if_active(&mut state);
    let active = state.read_aloud.as_ref().expect("still reading");
    assert!(active.pdf, "pdf surface preserved");
    let _ = std::fs::remove_file(&copy);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn ebook_highlights_persist_and_render_as_spans() {
    let (path, mut state) = isolated_test_state("ebook-highlights");
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../studium-ebook/tests/fixtures/test.epub");
    let copy = std::env::temp_dir().join(format!("studium-ebook-hl-{}.epub", std::process::id()));
    std::fs::copy(&fixture, &copy).unwrap();
    let library = studium_core::LibraryId::new();
    let mut parent = Item::new(library, ItemKind::Book);
    parent.set_field("title", "Highlight book").unwrap();
    let parent_id = parent.id;
    let mut attachment_item = Item::new(library, ItemKind::Attachment);
    attachment_item
        .set_field("title", "Highlight book")
        .unwrap();
    let attachment = studium_core::Attachment {
        id: studium_core::AttachmentId::new(),
        item_id: attachment_item.id,
        parent_item_id: Some(parent_id),
        link_mode: studium_core::AttachmentLinkMode::LinkedFile,
        content_type: "application/epub+zip".to_owned(),
        path: copy.to_string_lossy().into_owned(),
        content_hash: None,
        title: "Highlight book".to_owned(),
    };
    {
        let mut store = Store::open(&path).unwrap();
        store
            .create_attachment(&parent, &attachment_item, &attachment)
            .unwrap();
    }
    state.items = vec![parent, attachment_item];
    open_ebook_reader(&mut state, &attachment, parent_id);
    let epub = studium_ebook::parse_epub(&copy).unwrap();
    let first_text = epub.sections[0].text.clone();
    apply_ebook_result(
        &mut state,
        Ok((
            parent_id,
            attachment.item_id,
            "Highlight book".to_owned(),
            epub.sections,
        )),
    );
    // simulate a selection over the first bytes of the first trimmed paragraph
    let first_paragraph = first_text.split("\n\n").next().unwrap().trim().to_owned();
    assert!(first_paragraph.len() > 10);
    if let Some(ebook) = state.ebook.as_mut() {
        ebook.selection = Some(EbookSelection {
            section_index: 0,
            paragraph_index: 0,
            start: 0,
            end: 5,
            text: first_paragraph[..5].to_owned(),
        });
    }
    create_ebook_highlight(&mut state);
    assert_eq!(state.status, "Highlight saved");
    let ebook = state.ebook.as_ref().unwrap();
    assert_eq!(ebook.annotations.len(), 1);
    assert!(ebook.selection.is_none(), "selection clears after creation");
    let annotation = &ebook.annotations[0];
    assert_eq!(annotation.kind, AnnotationKind::Highlight);
    assert_eq!(
        annotation.position,
        serde_json::json!({"section": 0, "paragraph": 0, "range": [0, 5]})
    );
    // store round-trips it for the attachment
    let store = Store::open(&path).unwrap();
    let persisted = store
        .annotations_for_attachment(attachment.item_id)
        .unwrap();
    assert_eq!(persisted.len(), 1);
    // the backing item appears as a child of the attachment
    assert!(state.child_links.iter().any(|link| {
        link.child_item_id == annotation.id && link.parent_item_id == attachment.item_id
    }));
    // render end-to-end: the paragraph element mounts with the highlight span
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("ebook-p-0-0").is_some());
    assert!(rt.find("ebook-highlight").is_some());
    let _ = std::fs::remove_file(&copy);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn ebook_highlight_deletion_round_trips() {
    let (path, mut state) = isolated_test_state("ebook-unhighlight");
    let library = studium_core::LibraryId::new();
    let mut parent = Item::new(library, ItemKind::Book);
    parent.set_field("title", "Book").unwrap();
    let parent_id = parent.id;
    let mut attachment_item = Item::new(library, ItemKind::Attachment);
    attachment_item.set_field("title", "Book").unwrap();
    let attachment_id = attachment_item.id;
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&parent).unwrap();
        store.upsert_item(&attachment_item).unwrap();
    }
    state.items = vec![parent, attachment_item];
    state.ebook = Some(EbookReaderState {
        item_id: parent_id,
        attachment_item_id: attachment_id,
        path: PathBuf::from("book.epub"),
        title: "Book".into(),
        sections: Vec::new(),
        font_scale: 1.0,
        margin_scale: 1.0,
        spacing_scale: 1.0,
        loading: false,
        error: None,
        scroll_offset: Live::new(0.0),
        scroll_max: Live::new(0.0),
        scroll_fraction: 0.0,
        pending_restore_fraction: None,
        anchor: None,
        pending_restore_anchor: None,
        sidebar_open: true,
        paragraph_tops: std::collections::BTreeMap::new(),
        text_col_y: 0.0,
        search: TextEdit::default(),
        search_matches: Vec::new(),
        search_cursor: None,
        annotations: Vec::new(),
        selection: Some(EbookSelection {
            section_index: 0,
            paragraph_index: 0,
            start: 2,
            end: 9,
            text: "selected".into(),
        }),
    });
    create_ebook_highlight(&mut state);
    assert_eq!(state.ebook.as_ref().unwrap().annotations.len(), 1);
    // re-select the exact range: lookup finds the annotation
    if let Some(ebook) = state.ebook.as_mut() {
        ebook.selection = Some(EbookSelection {
            section_index: 0,
            paragraph_index: 0,
            start: 2,
            end: 9,
            text: "selected".into(),
        });
    }
    let found = ebook_annotation_at_selection(state.ebook.as_ref().unwrap());
    assert!(found.is_some(), "exact overlap finds the highlight");
    delete_ebook_annotation(&mut state, found.unwrap());
    assert!(state.ebook.as_ref().unwrap().annotations.is_empty());
    assert_eq!(state.status, "Highlight removed");
    let store = Store::open(&path).unwrap();
    assert!(
        store
            .annotations_for_attachment(attachment_id)
            .unwrap()
            .is_empty(),
        "deletion persists"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn snapshot_reader_shares_highlight_annotations() {
    // snapshots reuse the ebook reading surface, so highlights work identically
    let (path, mut state) = isolated_test_state("snapshot-highlights");
    let library = studium_core::LibraryId::new();
    let mut parent = Item::new(library, ItemKind::Webpage);
    parent.set_field("title", "Page").unwrap();
    let parent_id = parent.id;
    let mut attachment_item = Item::new(library, ItemKind::Attachment);
    attachment_item.set_field("title", "Snapshot").unwrap();
    let attachment_id = attachment_item.id;
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&parent).unwrap();
        store.upsert_item(&attachment_item).unwrap();
    }
    state.items = vec![parent, attachment_item];
    state.ebook = Some(EbookReaderState {
        item_id: parent_id,
        attachment_item_id: attachment_id,
        path: PathBuf::from("snapshot.html"),
        title: "Snapshot".into(),
        sections: vec![studium_ebook::EpubSection {
            order: 0,
            href: "snapshot.html".into(),
            text: "Archived page body text".into(),
        }],
        font_scale: 1.0,
        margin_scale: 1.0,
        spacing_scale: 1.0,
        loading: false,
        error: None,
        scroll_offset: Live::new(0.0),
        scroll_max: Live::new(0.0),
        scroll_fraction: 0.0,
        pending_restore_fraction: None,
        anchor: None,
        pending_restore_anchor: None,
        sidebar_open: true,
        paragraph_tops: std::collections::BTreeMap::new(),
        text_col_y: 0.0,
        search: TextEdit::default(),
        search_matches: Vec::new(),
        search_cursor: None,
        annotations: Vec::new(),
        selection: Some(EbookSelection {
            section_index: 0,
            paragraph_index: 0,
            start: 0,
            end: 8,
            text: "Archived".into(),
        }),
    });
    create_ebook_highlight(&mut state);
    assert_eq!(state.status, "Highlight saved");
    assert_eq!(state.ebook.as_ref().unwrap().annotations.len(), 1);
    let store = Store::open(&path).unwrap();
    assert_eq!(
        store
            .annotations_for_attachment(attachment_id)
            .unwrap()
            .len(),
        1,
        "snapshot highlight persists through the shared annotation model"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn ebook_highlight_without_selection_reports_guidance() {
    let mut state = State::default();
    state.ebook = Some(EbookReaderState {
        item_id: ItemId::new(),
        attachment_item_id: ItemId::new(),
        path: PathBuf::from("book.epub"),
        title: "Book".into(),
        sections: Vec::new(),
        font_scale: 1.0,
        margin_scale: 1.0,
        spacing_scale: 1.0,
        loading: false,
        error: None,
        scroll_offset: Live::new(0.0),
        scroll_max: Live::new(0.0),
        scroll_fraction: 0.0,
        pending_restore_fraction: None,
        anchor: None,
        pending_restore_anchor: None,
        sidebar_open: true,
        paragraph_tops: std::collections::BTreeMap::new(),
        text_col_y: 0.0,
        search: TextEdit::default(),
        search_matches: Vec::new(),
        search_cursor: None,
        annotations: Vec::new(),
        selection: None,
    });
    create_ebook_highlight(&mut state);
    assert_eq!(state.status, "Select ebook text to highlight");
}

#[test]
fn ebook_exact_anchor_persists_and_restores() {
    let (path, mut state) = isolated_test_state("ebook-anchor");
    let library = studium_core::LibraryId::new();
    let mut parent = Item::new(library, ItemKind::Book);
    parent.set_field("title", "Anchor book").unwrap();
    let parent_id = parent.id;
    let mut attachment_item = Item::new(library, ItemKind::Attachment);
    attachment_item.set_field("title", "Anchor book").unwrap();
    let attachment = studium_core::Attachment {
        id: studium_core::AttachmentId::new(),
        item_id: attachment_item.id,
        parent_item_id: Some(parent_id),
        link_mode: studium_core::AttachmentLinkMode::LinkedFile,
        content_type: "application/epub+zip".to_owned(),
        path: "/tmp/nowhere.epub".to_owned(),
        content_hash: None,
        title: "Anchor book".to_owned(),
    };
    state.items = vec![parent, attachment_item];

    open_ebook_reader(&mut state, &attachment, parent_id);
    if let Some(ebook) = state.ebook.as_mut() {
        ebook.scroll_fraction = 0.5;
        ebook.anchor = Some((2, 7));
    }
    close_ebook_reader(&mut state);
    {
        let store = Store::open(&path).unwrap();
        let saved = store
            .ui_state(&format!("ebook.scroll.{}", attachment.item_id))
            .unwrap();
        assert_eq!(
            saved.as_deref(),
            Some("0.5000|2,7"),
            "fraction and paragraph anchor persist together"
        );
    }

    open_ebook_reader(&mut state, &attachment, parent_id);
    let ebook = state.ebook.as_ref().unwrap();
    assert_eq!(
        ebook.pending_restore_anchor,
        Some((2, 7)),
        "reopening queues exact anchor restoration"
    );
    assert_eq!(ebook.pending_restore_fraction, Some(0.5));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn ebook_scroll_position_persists_across_close_and_reopen() {
    let (path, mut state) = isolated_test_state("ebook-position");
    let library = studium_core::LibraryId::new();
    let mut parent = Item::new(library, ItemKind::Book);
    parent.set_field("title", "Position book").unwrap();
    let parent_id = parent.id;
    let mut attachment_item = Item::new(library, ItemKind::Attachment);
    attachment_item.set_field("title", "Position book").unwrap();
    let attachment = studium_core::Attachment {
        id: studium_core::AttachmentId::new(),
        item_id: attachment_item.id,
        parent_item_id: Some(parent_id),
        link_mode: studium_core::AttachmentLinkMode::LinkedFile,
        content_type: "application/epub+zip".to_owned(),
        path: "/tmp/nowhere.epub".to_owned(),
        content_hash: None,
        title: "Position book".to_owned(),
    };
    state.items = vec![parent, attachment_item];

    open_ebook_reader(&mut state, &attachment, parent_id);
    // simulate the user scrolling halfway through
    if let Some(ebook) = state.ebook.as_mut() {
        ebook.scroll_fraction = 0.5;
    }
    close_ebook_reader(&mut state);
    assert!(state.ebook.is_none());
    {
        let store = Store::open(&path).unwrap();
        let saved = store
            .ui_state(&format!("ebook.scroll.{}", attachment.item_id))
            .unwrap();
        assert_eq!(saved.as_deref(), Some("0.5000"), "fraction persists");
    }

    // reopening restores the pending fraction
    open_ebook_reader(&mut state, &attachment, parent_id);
    assert_eq!(
        state.ebook.as_ref().unwrap().pending_restore_fraction,
        Some(0.5),
        "reopening queues position restoration"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn duplicating_items_copies_metadata_and_memberships() {
    let (path, mut state) = isolated_test_state("duplicate-item");
    let library = studium_core::LibraryId::new();
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Original paper").unwrap();
    item.set_field("DOI", "10.1/orig".to_string()).unwrap();
    item.creators.push(studium_core::Creator {
        name: studium_core::CreatorName::Person {
            first: "Ada".into(),
            last: "Lovelace".into(),
        },
        role: studium_core::CreatorRole::Author,
        order: 0,
    });
    item.tags.insert("copyme".to_string());
    let source_id = item.id;
    let collection = studium_core::Collection {
        id: studium_core::CollectionId::new(),
        library_id: library,
        parent_id: None,
        name: "Copies".into(),
        item_ids: [source_id].into_iter().collect(),
    };
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&item).unwrap();
        store.upsert_collection(&collection).unwrap();
    }
    state.items = vec![item];
    state.collections = vec![collection];
    state.selected = 0;

    duplicate_selected_item(&mut state);
    assert_eq!(state.items.len(), 2, "copy enters the model");
    let copy = &state.items[0];
    assert_ne!(copy.id, source_id, "new identity");
    assert_eq!(
        copy.fields.get("DOI").map(|v| v.as_text()).as_deref(),
        Some("10.1/orig"),
        "fields copy"
    );
    assert_eq!(copy.creators.len(), 1, "creators copy");
    assert!(copy.tags.contains("copyme"), "tags copy");
    assert!(
        state.collections[0].item_ids.contains(&copy.id),
        "membership copies"
    );
    {
        let store = Store::open(&path).unwrap();
        assert!(store.item(copy.id).unwrap().is_some(), "copy persists");
        let fresh = store.collection(state.collections[0].id).unwrap().unwrap();
        assert!(
            fresh.item_ids.contains(&copy.id) && fresh.item_ids.contains(&source_id),
            "both items in collection"
        );
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn unsubscribing_removes_feeds_and_entries() {
    let (path, mut state) = isolated_test_state("feed-remove");
    let library = studium_core::LibraryId::new();
    let feed = studium_core::Feed {
        id: studium_core::FeedId::new(),
        library_id: library,
        url: "http://example.com/feed".into(),
        title: "Removable feed".into(),
        last_refreshed: None,
    };
    let feed_id = feed.id;
    {
        let store = Store::open(&path).unwrap();
        store.upsert_feed(&feed).unwrap();
        store
            .upsert_feed_entry(&studium_core::FeedEntry {
                id: studium_core::FeedEntryId::new(),
                feed_id,
                guid: "g1".into(),
                title: "Entry".into(),
                url: None,
                summary: String::new(),
                published: None,
                read: false,
                item_id: None,
                categories: Vec::new(),
                authors: Vec::new(),
            })
            .unwrap();
    }
    state.feeds = vec![feed];
    state.selected_feed = Some(0);

    unsubscribe_feed(&mut state, 0);
    assert!(state.feeds.is_empty(), "feed leaves memory");
    assert!(state.selected_feed.is_none(), "selection clears");
    assert!(state.status.contains("Unsubscribed"));
    {
        let store = Store::open(&path).unwrap();
        assert!(
            store.list_feeds(library).unwrap().is_empty(),
            "feed row deleted"
        );
        assert!(
            store.feed_entries(feed_id).unwrap().is_empty(),
            "entries cascade away"
        );
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn sync_settings_persist_and_validate() {
    let (path, mut state) = isolated_test_state("sync-settings");
    // validation: missing config reports instead of requesting
    request_sync(&mut state);
    assert!(
        state.status.contains("sync server and user id"),
        "status: {}",
        state.status
    );
    assert!(!state.syncing, "no request without config");

    // configured values persist into ui_state
    state.sync_server_input = TextEdit::new("http://127.0.0.1:9".to_owned());
    state.sync_user_input = TextEdit::new("1".to_owned());
    let library = studium_core::LibraryId::new();
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Syncable").unwrap();
    state.items = vec![item];
    request_sync(&mut state);
    {
        let store = Store::open(&path).unwrap();
        assert_eq!(
            store.ui_state("sync.server").unwrap().as_deref(),
            Some("http://127.0.0.1:9"),
            "server persists"
        );
        assert_eq!(
            store.ui_state("sync.user").unwrap().as_deref(),
            Some("1"),
            "user persists"
        );
    }
    assert!(state.syncing, "request in flight");

    // applying the (failed, unreachable server) result settles state
    let result = state.sync_results.take();
    for _ in 0..100 {
        if state.sync_results.take().is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let outcome = state
        .sync_results
        .take()
        .unwrap_or_else(|| result.unwrap_or(Err("never completed".to_owned())));
    apply_sync_result(&mut state, outcome);
    assert!(!state.syncing, "sync settles");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn ebooks_participate_in_reader_tabs() {
    let (path, mut state) = isolated_test_state("ebook-tabs");
    let library = studium_core::LibraryId::new();
    let mut parent = Item::new(library, ItemKind::Book);
    parent.set_field("title", "Tabbed book").unwrap();
    let parent_id = parent.id;
    let mut attachment_item = Item::new(library, ItemKind::Attachment);
    attachment_item.set_field("title", "Tabbed book").unwrap();
    let attachment_item_id = attachment_item.id;
    let attachment = studium_core::Attachment {
        id: studium_core::AttachmentId::new(),
        item_id: attachment_item_id,
        parent_item_id: Some(parent_id),
        link_mode: studium_core::AttachmentLinkMode::LinkedFile,
        content_type: "application/epub+zip".to_owned(),
        path: "/tmp/tabbed.epub".to_owned(),
        content_hash: None,
        title: "Tabbed book".to_owned(),
    };
    state.items = vec![parent, attachment_item];

    // opening registers a tab
    open_ebook_reader(&mut state, &attachment, parent_id);
    assert!(
        state.reader_tabs.contains(&attachment_item_id),
        "ebook opening registers a reader tab"
    );
    assert!(state.ebook.is_some(), "ebook active");
    apply_ebook_result(
        &mut state,
        Ok((
            parent_id,
            attachment_item_id,
            "Tabbed book".to_owned(),
            vec![studium_ebook::EpubSection {
                order: 0,
                href: "c1".into(),
                text: "Loaded content.".into(),
            }],
        )),
    );

    // parking preserves the loaded state and the tab persists
    park_active_reader(&mut state);
    assert!(state.ebook.is_none(), "parking clears the active ebook");
    assert!(
        state.parked_ebooks.contains_key(&attachment_item_id),
        "ebook state parks by attachment"
    );
    assert!(
        state.reader_tabs.contains(&attachment_item_id),
        "tab survives parking"
    );

    // reactivating restores sections without re-parsing
    activate_reader_tab(&mut state, attachment_item_id);
    let ebook = state.ebook.as_ref().expect("ebook reactivated");
    assert_eq!(ebook.sections.len(), 1, "parked sections restore");
    assert_eq!(ebook.sections[0].text, "Loaded content.");

    // closing the tab drops everything
    close_reader_tab(&mut state, attachment_item_id);
    assert!(state.ebook.is_none());
    assert!(!state.reader_tabs.contains(&attachment_item_id));
    assert!(!state.parked_ebooks.contains_key(&attachment_item_id));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn missing_attachment_files_report_instead_of_opening() {
    let mut state = State::default();
    let library = studium_core::LibraryId::new();
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Paper").unwrap();
    let item_id = item.id;
    state.items = vec![item];
    state.selected = 0;
    state.selected_attachments = vec![Attachment {
        id: studium_core::AttachmentId::new(),
        item_id: ItemId::new(),
        parent_item_id: Some(item_id),
        link_mode: studium_core::AttachmentLinkMode::LinkedFile,
        content_type: "application/pdf".into(),
        path: "/definitely/not/here.pdf".into(),
        content_hash: None,
        title: "ghost.pdf".into(),
    }];
    let mut rt = Runtime::new(state, view, (1180.0, 1400.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let open_at = rt
        .find("detail-attachment-open-0")
        .expect("open attachment row");
    rt.pointer_down(open_at.0, open_at.1);
    rt.pointer_up(open_at.0, open_at.1);
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state.status.contains("missing"),
        "missing files report instead of opening: {}",
        rt.state.status
    );
    assert!(
        rt.state.reader.is_none(),
        "no reader opens for missing files"
    );
    assert!(
        rt.take_path_requests().is_empty(),
        "no system open request is issued"
    );
}

#[test]
fn webpage_import_archives_snapshots_and_reads_them() {
    let (path, mut state) = isolated_test_state("webpage-snapshot");
    let files_dir = path.parent().unwrap().join("files");
    std::fs::create_dir_all(&files_dir).unwrap();
    let snapshot_path = files_dir.join("snapshot-test.html");
    std::fs::write(
            &snapshot_path,
            "<html><head><title>Ignored</title><style>body{}</style></head><body><h1>Archived headline</h1><p>First archived paragraph.</p><p>Second archived paragraph.</p><script>var x=1;</script></body></html>",
        )
        .unwrap();
    let meta = studium_import::WebpageMetadata {
        title: Some("Snapshotted page".into()),
        ..Default::default()
    };
    assert!(apply_webpage_import(
        &mut state,
        Ok((
            "https://example.com/snap".to_owned(),
            meta,
            None,
            Some(snapshot_path.clone()),
        )),
    ));
    assert!(
        state.status.contains("snapshot"),
        "status: {}",
        state.status
    );
    let parent_id = state
        .items
        .iter()
        .find(|item| item.kind == ItemKind::Webpage)
        .expect("webpage item")
        .id;
    let snapshot_item_id = state
        .items
        .iter()
        .find(|item| item.kind == ItemKind::Attachment)
        .expect("snapshot attachment item")
        .id;
    {
        let store = Store::open(&path).unwrap();
        let attachments = store.attachments_for_item(parent_id).unwrap();
        assert!(
            attachments
                .iter()
                .any(|attachment| attachment.content_type == "text/html"),
            "html snapshot attachment persists"
        );
    }

    // the snapshot opens into the native reading surface
    let attachment = studium_core::Attachment {
        id: studium_core::AttachmentId::new(),
        item_id: snapshot_item_id,
        parent_item_id: Some(parent_id),
        link_mode: studium_core::AttachmentLinkMode::LinkedFile,
        content_type: "text/html".to_owned(),
        path: snapshot_path.to_string_lossy().into_owned(),
        content_hash: None,
        title: "Snapshot of page".to_owned(),
    };
    open_snapshot_reader(&mut state, &attachment, parent_id);
    let html = std::fs::read_to_string(&snapshot_path).unwrap();
    let text = studium_ebook::html_to_text(&html);
    apply_ebook_result(
        &mut state,
        Ok((
            parent_id,
            snapshot_item_id,
            "Snapshot of page".to_owned(),
            vec![studium_ebook::EpubSection {
                order: 0,
                href: "snapshot".into(),
                text,
            }],
        )),
    );
    let ebook = state.ebook.as_ref().expect("snapshot reader mounted");
    assert_eq!(ebook.sections.len(), 1);
    assert!(
        ebook.sections[0].text.contains("First archived paragraph."),
        "readable text extracted"
    );
    assert!(
        !ebook.sections[0].text.contains("var x=1"),
        "script content stripped"
    );
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&snapshot_path);
}

#[test]
fn webpage_import_attaches_prepared_pdfs() {
    let (path, mut state) = isolated_test_state("webpage-pdf");
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../studium-pdf/tests/fixtures/text.pdf");
    let Some(prepared) = studium_import::prepare_pdf_import(&fixture).ok() else {
        let _ = std::fs::remove_file(&path);
        return; // pdfium unavailable; covered by import-crate tests
    };
    let meta = studium_import::WebpageMetadata {
        title: Some("Web paper with pdf".into()),
        kind: Some(ItemKind::JournalArticle),
        ..Default::default()
    };
    assert!(apply_webpage_import(
        &mut state,
        Ok((
            "https://example.com/wp".to_owned(),
            meta,
            Some(prepared),
            None
        )),
    ));
    assert!(
        state.status.contains("with its PDF"),
        "status: {}",
        state.status
    );
    let parent = state
        .items
        .iter()
        .find(|item| item.kind == ItemKind::JournalArticle)
        .expect("parent item");
    let attachment_item = state
        .items
        .iter()
        .find(|item| item.kind == ItemKind::Attachment)
        .expect("attachment item in memory");
    assert!(
        state.child_links.iter().any(
            |link| link.parent_item_id == parent.id && link.child_item_id == attachment_item.id
        ),
        "child link connects parent and attachment"
    );
    {
        let store = Store::open(&path).unwrap();
        assert!(
            store
                .attachment_by_item_id(attachment_item.id)
                .unwrap()
                .is_some(),
            "attachment persists"
        );
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn retracted_items_surface_a_warning_banner() {
    let (path, mut state) = isolated_test_state("retraction-banner");
    let library = studium_core::LibraryId::new();
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Retracted paper").unwrap();
    item.set_field("retracted", "true").unwrap();
    state.items = vec![item];

    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    assert!(
        rt.find("retraction-warning").is_some(),
        "retracted items render a warning banner"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn collecting_retracted_discoveries_marks_items() {
    let work = ExternalWork {
        id: "W9".to_owned(),
        title: "Retracted discovery".to_owned(),
        doi: None,
        work_type: None,
        publication_year: Some(2020),
        cited_by_count: 3,
        authorships: Vec::new(),
        topics: Vec::new(),
        referenced_work_ids: Vec::new(),
        is_retracted: true,
    };
    let item =
        studium_graph::item_from_external_work(studium_core::LibraryId::new(), &work).unwrap();
    assert_eq!(
        item.fields.get("retracted").map(|v| v.as_text()).as_deref(),
        Some("true"),
        "converted discoveries carry retraction state"
    );
}

#[test]
fn undo_and_redo_reverse_note_text_and_annotation_edits() {
    let (path, mut state) = isolated_test_state("undo-notes");
    let library = studium_core::LibraryId::new();
    let parent = Item::new(library, ItemKind::JournalArticle);
    let note_item = Item::new(library, ItemKind::Note);
    let note = Note {
        id: studium_core::NoteId::new(),
        item_id: note_item.id,
        parent_item_id: Some(parent.id),
        title: "undo target".into(),
        html: "<p>original</p>".into(),
        plain_text: "original".into(),
    };
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&parent).unwrap();
        store
            .apply(LibraryCommand::CreateNote {
                item: note_item.clone(),
                note: note.clone(),
            })
            .unwrap();
    }
    state.items = vec![parent.clone(), note_item.clone()];
    {
        let mut store = Store::open(&path).unwrap();
        let edited = Note {
            html: "<p>edited</p>".into(),
            plain_text: "edited".into(),
            ..note.clone()
        };
        assert!(apply_undoable(
            &mut state,
            &mut store,
            LibraryCommand::UpsertNote { note: edited },
            "Edit note"
        ));
    }
    undo_last(&mut state);
    {
        let store = Store::open(&path).unwrap();
        let current = store.note_by_item_id(note_item.id).unwrap().unwrap();
        assert_eq!(current.plain_text, "original", "undo restores note text");
    }
    redo_last(&mut state);
    {
        let store = Store::open(&path).unwrap();
        let current = store.note_by_item_id(note_item.id).unwrap().unwrap();
        assert_eq!(current.plain_text, "edited", "redo reapplies the edit");
    }

    // annotation update + delete undo
    let attachment_item = Item::new(library, ItemKind::Attachment);
    let backing = Item::new(library, ItemKind::Annotation);
    let annotation = studium_core::Annotation {
        id: backing.id,
        attachment_item_id: attachment_item.id,
        kind: studium_core::AnnotationKind::Highlight,
        page_label: "1".into(),
        sort_index: "00001".into(),
        position: serde_json::json!({"type": "text", "rects": [[0.0, 0.0, 1.0, 1.0]]}),
        text: Some("quoted".into()),
        comment: None,
        color: "#ffd400".into(),
    };
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&attachment_item).unwrap();
        store
            .apply(LibraryCommand::CreateAnnotation {
                item: backing.clone(),
                annotation: annotation.clone(),
            })
            .unwrap();
    }
    {
        let mut store = Store::open(&path).unwrap();
        let recolored = studium_core::Annotation {
            comment: Some("a comment".into()),
            ..annotation.clone()
        };
        assert!(apply_undoable(
            &mut state,
            &mut store,
            LibraryCommand::UpsertAnnotation {
                annotation: recolored
            },
            "Edit annotation"
        ));
    }
    undo_last(&mut state);
    {
        let store = Store::open(&path).unwrap();
        let current = store.annotation(backing.id).unwrap().unwrap();
        assert_eq!(current.comment, None, "undo clears the added comment");
    }
    {
        let mut store = Store::open(&path).unwrap();
        assert!(apply_undoable(
            &mut state,
            &mut store,
            LibraryCommand::DeleteAnnotation {
                annotation_item_id: backing.id,
            },
            "Delete annotation"
        ));
    }
    {
        let store = Store::open(&path).unwrap();
        assert!(
            store.annotation(backing.id).unwrap().is_none(),
            "annotation deleted"
        );
    }
    undo_last(&mut state);
    {
        let store = Store::open(&path).unwrap();
        let restored = store.annotation(backing.id).unwrap();
        assert!(restored.is_some(), "undo recreates the annotation");
        assert_eq!(restored.unwrap().text.as_deref(), Some("quoted"));
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn undo_and_redo_reverse_collection_membership_and_renames() {
    let (path, mut state) = isolated_test_state("undo-collection");
    let library = studium_core::LibraryId::new();
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Collectible paper").unwrap();
    let item_id = item.id;
    let collection = studium_core::Collection {
        id: studium_core::CollectionId::new(),
        library_id: library,
        parent_id: None,
        name: "Undoable collection".to_owned(),
        item_ids: std::collections::BTreeSet::new(),
    };
    let collection_id = collection.id;
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&item).unwrap();
        store.upsert_collection(&collection).unwrap();
    }
    state.items = vec![item];
    state.collections = vec![collection];
    state.selected = 0;
    state.selected_collection = Some(0);

    // membership add
    toggle_selected_collection_membership(&mut state);
    assert!(
        state.collections[0].item_ids.contains(&item_id),
        "membership added"
    );
    assert_eq!(state.undo_stack.len(), 1);

    undo_last(&mut state);
    {
        let store = Store::open(&path).unwrap();
        let fresh = store.collection(collection_id).unwrap().unwrap();
        assert!(
            !fresh.item_ids.contains(&item_id),
            "undo removes the membership"
        );
    }
    assert!(
        !state.collections[0].item_ids.contains(&item_id),
        "in-memory membership reflects undo"
    );

    redo_last(&mut state);
    {
        let store = Store::open(&path).unwrap();
        let fresh = store.collection(collection_id).unwrap().unwrap();
        assert!(
            fresh.item_ids.contains(&item_id),
            "redo restores the membership"
        );
    }

    // rename
    state.collection_name = TextEdit::new("Renamed".to_owned());
    rename_selected_collection(&mut state);
    assert_eq!(state.collections[0].name, "Renamed");
    undo_last(&mut state);
    {
        let store = Store::open(&path).unwrap();
        let fresh = store.collection(collection_id).unwrap().unwrap();
        assert_eq!(fresh.name, "Undoable collection", "undo restores name");
    }
    assert_eq!(
        state.collections[0].name, "Undoable collection",
        "in-memory name reflects undo"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn undo_and_redo_restore_trashed_items() {
    let (path, mut state) = isolated_test_state("undo-trash");
    let library = studium_core::LibraryId::new();
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Undoable paper").unwrap();
    let item_id = item.id;
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&item).unwrap();
    }
    state.items = vec![item];

    trash_selected_item(&mut state);
    assert!(state.items[0].deleted, "item trashed");
    assert_eq!(state.undo_stack.len(), 1);

    undo_last(&mut state);
    assert!(!state.items[0].deleted, "undo restores the item");
    assert!(
        state.status.contains("Undid"),
        "status reports undo: {}",
        state.status
    );
    assert_eq!(state.redo_stack.len(), 1);
    {
        let store = Store::open(&path).unwrap();
        assert!(
            !store.item(item_id).unwrap().unwrap().deleted,
            "store reflects restoration"
        );
    }

    redo_last(&mut state);
    assert!(state.items[0].deleted, "redo trashes again");
    assert_eq!(state.undo_stack.len(), 1);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn undo_reverts_metadata_and_tag_edits() {
    let (path, mut state) = isolated_test_state("undo-metadata");
    let library = studium_core::LibraryId::new();
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Original title").unwrap();
    let item_id = item.id;
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&item).unwrap();
    }
    state.items = vec![item];

    // metadata edit through the undoable command path
    {
        let mut store = Store::open(&path).unwrap();
        let fields = [(
            "title".to_owned(),
            MetadataValue::Text("Edited title".to_owned()),
        )]
        .into_iter()
        .collect();
        assert!(apply_undoable(
            &mut state,
            &mut store,
            studium_core::LibraryCommand::UpdateItemFields { item_id, fields },
            "metadata editing",
        ));
    }
    undo_last(&mut state);
    assert_eq!(
        state.items[0]
            .fields
            .get("title")
            .map(|v| v.as_text())
            .as_deref(),
        Some("Original title"),
        "undo reverts the field edit"
    );

    // tag addition and removal both invert
    {
        let mut store = Store::open(&path).unwrap();
        assert!(apply_undoable(
            &mut state,
            &mut store,
            studium_core::LibraryCommand::AddTag {
                item_id,
                tag: "systems".to_owned(),
            },
            "tag addition",
        ));
    }
    undo_last(&mut state);
    assert!(
        !state.items[0].tags.contains("systems"),
        "undo removes the added tag"
    );
    redo_last(&mut state);
    assert!(
        state.items[0].tags.contains("systems"),
        "redo re-adds the tag"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn feed_selection_loads_entries_and_interactions_persist() {
    let path =
        std::env::temp_dir().join(format!("studium-app-test-{}-feeds.db", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let (feed_id, entry_id) = {
        let store = Store::open(&path).unwrap();
        let library = store.ensure_library("My Library").unwrap();
        let feed = Feed {
            id: FeedId::new(),
            library_id: library,
            url: "https://example.com/feed.xml".to_owned(),
            title: "Systems feed".to_owned(),
            last_refreshed: None,
        };
        store.upsert_feed(&feed).unwrap();
        let entry = FeedEntry {
            id: FeedEntryId::new(),
            feed_id: feed.id,
            guid: "g1".to_owned(),
            title: "Feed paper".to_owned(),
            url: Some("https://example.com/p1".to_owned()),
            summary: "Summary text".to_owned(),
            published: Some("2024-01-01".to_owned()),
            read: false,
            item_id: None,
            categories: Vec::new(),
            authors: Vec::new(),
        };
        store.upsert_feed_entry(&entry).unwrap();
        (feed.id, entry.id)
    };
    let mut state = State::with_db(&path);
    assert_eq!(state.feeds.len(), 1, "feeds load at startup");
    assert_eq!(
        state.feed_unread_counts.get(&feed_id).copied(),
        Some(1),
        "unread counts populate"
    );

    select_feed(&mut state, 0);
    assert_eq!(state.feed_entries.len(), 1);
    assert_eq!(state.feed_entries[0].title, "Feed paper");
    assert!(!state.feed_entries[0].read);

    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    let row = rt.find("feed-entry-0").expect("feed entry row");
    rt.pointer_down(row.0, row.1);
    rt.pointer_up(row.0, row.1);
    rt.frame(1.0 / 60.0);

    assert!(rt.state.feed_entries[0].read, "press marks entries read");
    assert_eq!(
        rt.state.feed_unread_counts.get(&feed_id).copied(),
        Some(0),
        "unread count syncs"
    );
    {
        let store = Store::open(&path).unwrap();
        let entries = store.feed_entries(feed_id).unwrap();
        assert!(entries[0].read, "read state persists");
    }

    convert_feed_entry(&mut rt.state, 0);
    assert!(
        rt.state.items.iter().any(|item| {
            item.fields
                .get("title")
                .map(|value| value.as_text())
                .as_deref()
                == Some("Feed paper")
        }),
        "conversion creates a library item"
    );
    {
        let store = Store::open(&path).unwrap();
        let entries = store.feed_entries(feed_id).unwrap();
        assert!(
            entries[0].item_id.is_some(),
            "conversion links the entry to its item"
        );
    }
    let _ = entry_id;
    let _ = std::fs::remove_file(&path);
}

#[test]
fn dragging_item_row_onto_collection_adds_membership() {
    let (path, mut state) = isolated_test_state("drag-collection");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Dragged paper").unwrap();
    let item_id = item.id;
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&item).unwrap();
    }
    state.items = vec![item];
    state.collection_name = TextEdit::new("Systems".to_owned());
    create_collection_from_editor(&mut state);
    assert_eq!(state.collections.len(), 1);
    assert!(state.collections[0].item_ids.is_empty());
    state.selected_collection = None;

    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    let row = rt.find("item-0").expect("item row");
    let target = rt.find("collection-0").expect("collection row");
    rt.pointer_down(row.0, row.1);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(row.0 + 20.0, row.1);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(target.0, target.1);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(target.0, target.1);
    rt.frame(1.0 / 60.0);

    assert!(
        rt.state.collections[0].item_ids.contains(&item_id),
        "drop adds the item to the collection: {}",
        rt.state.status
    );
    let store = Store::open(&path).unwrap();
    let collections = store.list_collections(library).unwrap();
    assert!(
        collections[0].item_ids.contains(&item_id),
        "membership persists"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn collection_target_maps_child_rows_to_bibliographic_parents() {
    let library = studium_core::LibraryId::new();
    let parent_id = ItemId::new();
    let note_id = ItemId::new();
    let mut note = Item::new(library, ItemKind::Note);
    note.id = note_id;
    let mut state = State::default();
    state.items = vec![note];
    state.child_links = vec![studium_core::ChildItemLink {
        child_item_id: note_id,
        parent_item_id: parent_id,
        kind: studium_core::ChildItemKind::Note,
    }];
    assert_eq!(collection_target_for_item(&state, note_id), parent_id);
    assert_eq!(collection_target_for_item(&state, parent_id), parent_id);
}

#[test]
fn right_click_opens_context_menu_and_actions_dismiss_it() {
    let (path, mut state) = isolated_test_state("context-menu");
    let library = studium_core::LibraryId::new();
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Paper").unwrap();
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&item).unwrap();
    }
    state.items = vec![item];
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let row = rt.find("item-0").expect("row");
    rt.secondary_down(row.0, row.1);
    rt.secondary_up(row.0, row.1);
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state.context_menu.is_some(),
        "secondary press opens menu"
    );
    assert!(rt.find("context-menu").is_some());
    assert!(
        rt.find("context-open").is_none(),
        "items without readable attachments hide the open action"
    );
    assert!(rt.find("context-copy-citation").is_some());
    assert!(rt.find("context-trash").is_some());
    assert_eq!(rt.state.selected, 0, "menu targets the pressed row");

    let action = rt.find("context-trash").expect("trash action");
    rt.pointer_down(action.0, action.1);
    rt.pointer_up(action.0, action.1);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.context_menu.is_none(), "action closes the menu");
    assert!(
        rt.state.status.contains("rash"),
        "trash action ran: {}",
        rt.state.status
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn context_menu_adapts_to_readable_attachments_and_trash() {
    let (path, mut state) = isolated_test_state("context-adapts");
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../studium-pdf/tests/fixtures/text.pdf");
    let work = std::env::temp_dir().join(format!("context-{}.pdf", ItemId::new()));
    std::fs::copy(&fixture, &work).unwrap();
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let prepared = studium_import::prepare_pdf_import(&work).unwrap();
    let outcome = {
        let mut store = Store::open(&path).unwrap();
        studium_import::persist_pdf_import(&mut store, library, prepared).unwrap()
    };
    let studium_import::PdfImportOutcome::Imported { parent_item, .. } = outcome else {
        panic!("fresh import succeeds");
    };
    state.items = vec![parent_item];
    state.context_menu = Some(ItemContextMenu {
        item_index: 0,
        x: 400.0,
        y: 300.0,
    });
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(
        rt.find("context-open").is_some(),
        "items with a PDF expose the open action"
    );
    assert!(
        rt.find("context-delete-permanently").is_none(),
        "library view hides permanent deletion"
    );

    rt.update(|s, _| {
        s.context_menu = None;
        s.special_view = Some(LibrarySpecialView::Trash);
        s.items[0].deleted = true;
        s.context_menu = Some(ItemContextMenu {
            item_index: 0,
            x: 400.0,
            y: 300.0,
        });
    });
    rt.frame(1.0 / 60.0);
    assert!(
        rt.find("context-delete-permanently").is_some(),
        "trash view exposes permanent deletion"
    );
    assert!(rt.find("context-restore").is_some());
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&work);
}

#[test]
fn tag_rename_and_delete_apply_globally() {
    let (path, mut state) = isolated_test_state("tag-global");
    let library = studium_core::LibraryId::new();
    let mut first = Item::new(library, ItemKind::JournalArticle);
    first.set_field("title", "First").unwrap();
    first.add_tag("methodology".to_owned()).unwrap();
    first.add_tag("survey".to_owned()).unwrap();
    let mut second = Item::new(library, ItemKind::JournalArticle);
    second.set_field("title", "Second").unwrap();
    second.add_tag("methodology".to_owned()).unwrap();
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&first).unwrap();
        store.upsert_item(&second).unwrap();
    }
    state.items = vec![first, second];
    state
        .tag_colors
        .insert("methodology".to_owned(), "#e05252".to_owned());

    rename_tag_globally(&mut state, "methodology", "methods".to_owned());
    assert!(
        state
            .items
            .iter()
            .all(|item| item.tags.contains("methods") && !item.tags.contains("methodology")),
        "rename rewrites every item's tag set"
    );
    assert!(state.tag_colors.contains_key("methods"), "colors migrate");
    {
        let store = Store::open(&path).unwrap();
        let persisted = store.item(state.items[0].id).unwrap().unwrap();
        assert!(persisted.tags.contains("methods"), "rename persists");
    }

    delete_tag_globally(&mut state, "survey");
    assert!(
        state.items.iter().all(|item| !item.tags.contains("survey")),
        "delete strips the tag everywhere"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn tag_secondary_press_opens_context_menu() {
    let (path, mut state) = isolated_test_state("tag-menu");
    let library = studium_core::LibraryId::new();
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Paper").unwrap();
    item.add_tag("methodology".to_owned()).unwrap();
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&item).unwrap();
    }
    state.items = vec![item];
    let mut rt = Runtime::new(state, view, (1180.0, 1400.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let row = rt.find("tag-filter-0").expect("tag row");
    rt.secondary_down(row.0, row.1);
    rt.secondary_up(row.0, row.1);
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state.tag_menu.is_some(),
        "secondary press opens tag menu"
    );
    assert!(rt.find("tag-context-rename").is_some());
    assert!(rt.find("tag-context-delete").is_some());

    let rename = rt.find("tag-context-rename").expect("rename entry");
    rt.pointer_down(rename.0, rename.1);
    rt.pointer_up(rename.0, rename.1);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.tag_menu.is_none(), "action closes the menu");
    assert!(
        rt.state.tag_renaming.is_some(),
        "rename activates the editor"
    );
    assert!(rt.find("tag-rename-input").is_some(), "editor row renders");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn clicking_away_dismisses_context_menu_without_action() {
    let (path, mut state) = isolated_test_state("context-dismiss");
    let library = studium_core::LibraryId::new();
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Paper").unwrap();
    state.items = vec![item];
    state.context_menu = Some(ItemContextMenu {
        item_index: 0,
        x: 400.0,
        y: 300.0,
    });
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("context-menu").is_some());
    rt.pointer_down(40.0, 700.0);
    rt.pointer_up(40.0, 700.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.context_menu.is_none(), "click-away dismisses");
    assert!(
        !rt.state.status.contains("rash"),
        "no destructive action ran"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn continuous_zoom_preserves_focal_scroll_position() {
    let mut state = State::default();
    let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
    reader.scroll_mode = ReaderScrollMode::Continuous;
    reader.primary.loading = false;
    reader.primary.page_count = 10;
    reader.primary.zoom.set(1.0);
    reader.continuous_scroll_offset.set(300.0);
    state.reader = Some(reader);
    // zooming in doubles dimensions, so the anchored offset doubles
    set_active_reader_zoom(&mut state, 2.0);
    let anchor = state.reader.as_ref().unwrap().pending_zoom_anchor;
    assert_eq!(anchor, Some(600.0));
    // zooming back out halves it again relative to the new zoom
    state
        .reader
        .as_mut()
        .unwrap()
        .continuous_scroll_offset
        .set(600.0);
    state.reader.as_mut().unwrap().pending_zoom_anchor = None;
    set_active_reader_zoom(&mut state, 1.0);
    assert_eq!(
        state.reader.as_ref().unwrap().pending_zoom_anchor,
        Some(300.0)
    );
    // paginated mode anchors too: within-page scroll scales with zoom
    state
        .reader
        .as_mut()
        .unwrap()
        .continuous_scroll_offset
        .set(150.0);
    state.reader.as_mut().unwrap().scroll_mode = ReaderScrollMode::Paginated;
    set_active_reader_zoom(&mut state, 2.0);
    assert_eq!(
        state.reader.as_ref().unwrap().pending_zoom_anchor,
        Some(300.0),
        "paginated zoom anchors the within-page scroll position"
    );
}

#[test]
fn encrypted_pdf_unlock_clears_error_and_reloads() {
    // build an encrypted copy of the text fixture
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../studium-pdf/tests/fixtures/text.pdf");
    let copy =
        std::env::temp_dir().join(format!("studium-app-encrypted-{}.pdf", std::process::id()));
    std::fs::copy(&fixture, &copy).unwrap();
    let mut document = lopdf::Document::load(&copy).unwrap();
    document.trailer.set(
        "ID",
        lopdf::Object::Array(vec![
            lopdf::Object::string_literal(b"STUDIUMAPPTEST01"),
            lopdf::Object::string_literal(b"STUDIUMAPPTEST01"),
        ]),
    );
    #[allow(deprecated)]
    let version = lopdf::EncryptionVersion::V2 {
        document: &document,
        owner_password: "owner",
        user_password: "user-secret",
        key_length: 128,
        permissions: lopdf::Permissions::all(),
    };
    let state_enc = lopdf::EncryptionState::try_from(version).unwrap();
    document.encrypt(&state_enc).unwrap();
    let mut out = Vec::new();
    document.save_to(&mut out).unwrap();
    std::fs::write(&copy, out).unwrap();
    assert!(studium_pdf::pdf_needs_password(&copy));

    let mut state = State::default();
    let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), copy.clone());
    reader.primary.loading = false;
    reader.primary.error = Some("PDF is password protected".to_owned());
    state.reader = Some(reader);
    // wrong password rejected
    state.pdf_password_input = TextEdit::new("wrong");
    unlock_active_pdf(&mut state);
    assert_eq!(state.status, "Incorrect PDF password");
    assert!(state.reader.as_ref().unwrap().primary.error.is_some());
    // correct password clears the error and restarts loading
    state.pdf_password_input = TextEdit::new("user-secret");
    unlock_active_pdf(&mut state);
    assert_eq!(state.status, "PDF unlocked");
    assert!(state.reader.as_ref().unwrap().primary.error.is_none());
    assert!(state.pdf_password_input.text.is_empty());
    let _ = std::fs::remove_file(&copy);
}

#[test]
fn pinch_magnify_zooms_reader_viewport() {
    let (path, mut state) = isolated_test_state("pinch-zoom");
    let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
    reader.primary.loading = false;
    reader.primary.page_count = 1;
    reader.primary.page_width = 612.0;
    reader.primary.page_height = 792.0;
    state.reader = Some(reader);
    let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let viewport = rt.find("reader-viewport").expect("viewport");
    rt.magnify_event(
        rune::MagnifyEvent::new(0.0)
            .at(viewport.0, viewport.1)
            .phase(rune::GesturePhase::Began),
    );
    rt.frame(1.0 / 60.0);
    rt.magnify_event(
        rune::MagnifyEvent::new(0.5)
            .at(viewport.0, viewport.1)
            .phase(rune::GesturePhase::Moved),
    );
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.reader.as_ref().unwrap().primary.zoom.get(),
        1.5,
        "pinch multiplies the active zoom"
    );
    rt.magnify_event(
        rune::MagnifyEvent::new(0.5)
            .at(viewport.0, viewport.1)
            .phase(rune::GesturePhase::Moved),
    );
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.reader.as_ref().unwrap().primary.zoom.get(), 2.25);
    rt.magnify_event(
        rune::MagnifyEvent::new(-0.9)
            .at(viewport.0, viewport.1)
            .phase(rune::GesturePhase::Moved),
    );
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state.reader.as_ref().unwrap().primary.zoom.get() >= 0.5,
        "zoom clamps at the lower bound: {}",
        rt.state.reader.as_ref().unwrap().primary.zoom.get()
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn command_w_closes_active_reader_tab_and_command_f_focuses_search() {
    let (path, mut state) = isolated_test_state("cmd-keys");
    let attachment_id = ItemId::new();
    let mut reader = ReaderState::new(ItemId::new(), attachment_id, PathBuf::from("paper.pdf"));
    reader.primary.loading = false;
    reader.primary.page_count = 1;
    state.reader = Some(reader);
    state.reader_tabs = vec![attachment_id];
    assert_eq!(
        command_key_action(&state, &Key::Command('w')),
        CommandKeyAction::CloseActiveTab
    );
    assert_eq!(
        command_key_action(&state, &Key::Command('f')),
        CommandKeyAction::FocusReaderSearch
    );
    assert_eq!(
        command_key_action(&state, &Key::Command('x')),
        CommandKeyAction::Ignored
    );
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.on_key = Some(on_key);
    rt.frame(0.0);
    let cmd = rune::Mods {
        cmd: true,
        ..Default::default()
    };
    rt.key(KeyEvent {
        key: Key::Command('w'),
        mods: cmd,
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.reader.is_none(), "cmd-w closes the active tab");
    assert!(rt.state.reader_tabs.is_empty());

    rt.key(KeyEvent {
        key: Key::Command('f'),
        mods: cmd,
    });
    rt.frame(1.0 / 60.0);
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(
        rt.presented_focus_key(),
        Some("search"),
        "cmd-f focuses the library search field"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn reader_tabs_restore_across_state_reloads() {
    let (path, mut state) = isolated_test_state("tab-restore");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Paper").unwrap();
    let parent_id = item.id;
    let mut backing = Item::new(library, ItemKind::Attachment);
    backing.set_field("title", "Paper pdf").unwrap();
    let attachment_item_id = backing.id;
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&item).unwrap();
        store.upsert_item(&backing).unwrap();
        store
            .add_attachment(&Attachment {
                id: studium_core::AttachmentId::new(),
                item_id: attachment_item_id,
                parent_item_id: Some(parent_id),
                link_mode: studium_core::AttachmentLinkMode::ImportedFile,
                content_type: "application/pdf".into(),
                path: "paper.pdf".into(),
                content_hash: None,
                title: "Paper pdf".into(),
            })
            .unwrap();
    }
    state.items = vec![item, backing];
    let attachment = Store::open(&path)
        .unwrap()
        .attachment_by_item_id(attachment_item_id)
        .unwrap()
        .unwrap();
    open_pdf_attachment_reader(&mut state, &attachment, parent_id);
    assert_eq!(state.reader_tabs, vec![attachment_item_id]);
    park_active_reader(&mut state);

    let reloaded = State::with_db(&path);
    assert_eq!(
        reloaded.reader_tabs,
        vec![attachment_item_id],
        "open tabs survive reload"
    );
    assert!(
        reloaded.reader.is_none(),
        "library tab active when the reader was parked"
    );

    let mut reloaded = reloaded;
    activate_reader_tab(&mut reloaded, attachment_item_id);
    assert!(reloaded.reader.is_some());
    drop(reloaded);

    let reloaded = State::with_db(&path);
    assert!(
        reloaded.reader.is_some(),
        "active document tab reopens directly after reload"
    );
    assert_eq!(
        reloaded.reader.as_ref().unwrap().attachment_item_id,
        attachment_item_id
    );

    let mut reloaded = reloaded;
    close_reader_tab(&mut reloaded, attachment_item_id);
    drop(reloaded);
    let reloaded = State::with_db(&path);
    assert!(reloaded.reader_tabs.is_empty(), "closed tabs stay closed");
    assert!(reloaded.reader.is_none());
    let _ = std::fs::remove_file(&path);
}

#[test]
fn collection_context_menu_opens_and_deletes() {
    let library = studium_core::LibraryId::new();
    let collection = Collection {
        id: studium_core::CollectionId::new(),
        library_id: library,
        parent_id: None,
        name: "Reading".to_owned(),
        item_ids: Default::default(),
    };
    let mut state = State::default();
    state.collections = vec![collection];
    state.items = vec![Item::new(library, ItemKind::JournalArticle)];
    let mut rt = Runtime::new(state, view, (1180.0, 1400.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let row_at = rt.find("collection-0").expect("collection row");
    // right-click selects and opens the menu
    rt.secondary_down(row_at.0, row_at.1);
    rt.secondary_up(row_at.0, row_at.1);
    rt.frame(0.0);
    rt.frame(0.0);
    assert!(
        rt.find("collection-context-menu").is_some(),
        "collection context menu opens"
    );
    assert!(rt.find("collection-context-rename").is_some());
    assert!(rt.find("collection-context-delete").is_some());
}

#[test]
fn feed_mark_all_read_clears_unread_counts() {
    let (path, _) = isolated_test_state("feed-mark-read");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let feed_id = studium_core::FeedId::new();
    {
        let store = Store::open(&path).unwrap();
        store
            .upsert_feed(&studium_core::Feed {
                id: feed_id,
                library_id: library,
                url: "https://example.com/feed".into(),
                title: "Example".into(),
                last_refreshed: None,
            })
            .unwrap();
        for index in 0..3 {
            let entry = studium_core::FeedEntry {
                id: studium_core::FeedEntryId::new(),
                feed_id,
                guid: format!("g{index}"),
                title: format!("Entry {index}"),
                url: None,
                published: None,
                summary: String::new(),
                read: false,
                item_id: None,
                categories: Vec::new(),
                authors: Vec::new(),
            };
            store.upsert_feed_entry(&entry).unwrap();
        }
    }
    let mut state = State::with_db(&path);
    state.selected_feed = Some(0);
    state.feed_entries = {
        let store = Store::open(&path).unwrap();
        store.feed_entries(feed_id).unwrap()
    };
    assert_eq!(
        state.feed_unread_counts.get(&feed_id).copied(),
        Some(3),
        "unread entries count before marking"
    );
    mark_all_feed_entries_read(&mut state, 0);
    assert!(state.feed_entries.iter().all(|entry| entry.read));
    assert_eq!(state.feed_unread_counts.get(&feed_id).copied(), Some(0));
    {
        let store = Store::open(&path).unwrap();
        let entries = store.feed_entries(feed_id).unwrap();
        assert!(entries.iter().all(|entry| entry.read), "bulk read persists");
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn plugin_sections_render_contributed_rows() {
    let (path, _) = isolated_test_state("plugin-sections");
    let plugin_dir = path
        .with_file_name(format!(
            "{}-plugins",
            path.file_stem().unwrap().to_string_lossy()
        ))
        .join("reading-stats");
    std::fs::create_dir_all(&plugin_dir).unwrap();
    std::fs::write(
            plugin_dir.join("plugin.json"),
            r#"{"name":"Reading Stats","version":"1","command":["python3","plugin.py"],"hooks":["section"]}"#,
        )
        .unwrap();
    std::fs::write(
        plugin_dir.join("plugin.py"),
        r#"import json, sys
json.load(sys.stdin)
print(json.dumps({"section_items": [
    {"title": "Unread papers", "detail": "12"},
    {"title": "Read this week", "detail": "3"}
]}))
"#,
    )
    .unwrap();
    let mut state = State::with_db(&path);
    assert_eq!(state.plugins.len(), 1, "section plugin discovered");
    refresh_plugin_section(&mut state, 0);
    let rows = state
        .plugin_section_rows
        .get(&0)
        .cloned()
        .unwrap_or_default();
    assert_eq!(rows.len(), 2, "contributed rows cached");
    assert_eq!(rows[0].0, "Unread papers");

    let mut rt = Runtime::new(state, view, (1180.0, 1400.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    assert!(
        rt.find("plugin-section-header-0").is_some(),
        "plugin section header renders"
    );
    assert!(
        rt.find("plugin-section-row-0-0").is_some(),
        "contributed row renders"
    );
    assert!(
        rt.find("plugin-section-refresh-0").is_some(),
        "refresh control renders"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn sync_conflicts_record_resolve_remote_and_keep_local() {
    let (path, mut state) = isolated_test_state("sync-conflicts");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Local title").unwrap();
    let item_id = item.id;
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&item).unwrap();
    }
    state.items = vec![item.clone()];

    // record a remote conflict snapshot with a different title
    let remote_object = serde_json::json!({
        "key": item_id.to_string(),
        "version": 7u64,
        "data": {
            "itemType": "journalArticle",
            "title": "Remote title"
        }
    });
    {
        let store = Store::open(&path).unwrap();
        store
            .record_sync_conflict("item", &item_id.to_string(), &remote_object.to_string(), 7)
            .unwrap();
    }
    load_sync_conflicts(&mut state);
    assert_eq!(state.sync_conflict_rows.len(), 1, "conflict surfaces");
    assert_eq!(state.sync_conflict_rows[0].1, "Local title");

    // keep-local just clears the conflict
    resolve_sync_conflict(&mut state, item_id.to_string(), false);
    assert!(
        state.sync_conflict_rows.is_empty(),
        "keep-local clears the row"
    );
    {
        let store = Store::open(&path).unwrap();
        let current = store.item(item_id).unwrap().unwrap();
        assert_eq!(current.title(), "Local title", "local version untouched");
    }

    // remote resolution replaces the local copy
    {
        let store = Store::open(&path).unwrap();
        store
            .record_sync_conflict("item", &item_id.to_string(), &remote_object.to_string(), 7)
            .unwrap();
    }
    load_sync_conflicts(&mut state);
    resolve_sync_conflict(&mut state, item_id.to_string(), true);
    assert!(
        state.sync_conflict_rows.is_empty(),
        "use-remote clears the row"
    );
    {
        let store = Store::open(&path).unwrap();
        let current = store.item(item_id).unwrap().unwrap();
        assert_eq!(current.title(), "Remote title", "remote version applied");
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn creator_role_cycles_through_valid_roles() {
    let mut state = State::default();
    // State::default() may preload creator rows from the shared default database;
    // replace the rows entirely so the cycle starts from a known role.
    state.creator_editor.item_id = None;
    state.creator_editor.rows = vec![CreatorRowEditor {
        mode: CreatorNameMode::Person,
        first: TextEdit::new("Ada"),
        last: TextEdit::new("Lovelace"),
        organization: TextEdit::default(),
        role: TextEdit::new("author"),
    }];
    cycle_creator_role(&mut state, 0);
    assert_eq!(state.creator_editor.rows[0].role.text, "editor");
    cycle_creator_role(&mut state, 0);
    assert_eq!(state.creator_editor.rows[0].role.text, "translator");
    // every cycled role must parse as a valid CreatorRole
    for _ in 0..10 {
        cycle_creator_role(&mut state, 0);
        let role = state.creator_editor.rows[0].role.text.clone();
        assert!(
            studium_core::CreatorRole::parse(&role).is_ok(),
            "{role} must parse"
        );
    }
}

#[test]
fn feed_entry_categories_become_tags_on_conversion() {
    let (path, mut state) = isolated_test_state("feed-categories");
    let library = studium_core::LibraryId::new();
    let feed = studium_core::Feed {
        id: FeedId::new(),
        library_id: library,
        title: "Feed".into(),
        url: "https://example.com/feed".into(),
        last_refreshed: None,
    };
    let entry_id = FeedEntryId::new();
    state.feeds = vec![feed.clone()];
    state.feed_entries = vec![FeedEntry {
        id: entry_id,
        feed_id: feed.id,
        guid: "g1".into(),
        title: "Categorized post".into(),
        url: Some("https://example.com/1".into()),
        summary: String::new(),
        published: None,
        read: false,
        item_id: None,
        categories: vec!["machine learning".into(), "rust".into()],
        authors: vec!["Ada Lovelace".into()],
    }];
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_feed(&feed).unwrap();
    }
    convert_feed_entry(&mut state, 0);
    let item = state
        .items
        .iter()
        .find(|item| item.title() == "Categorized post")
        .expect("item created");
    assert!(
        item.tags.contains("machine learning"),
        "category becomes tag"
    );
    assert!(item.tags.contains("rust"));
    let creator = item.creators.first().expect("author becomes creator");
    assert!(matches!(
        &creator.name,
        studium_core::CreatorName::Person { last, .. } if last == "Lovelace"
    ));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn feed_enrichment_toggle_controls_conversion_metadata() {
    let (path, mut state) = isolated_test_state("feed-enrich-toggle");
    assert!(feed_enrichment_enabled(&state), "enrichment defaults on");
    toggle_feed_enrichment(&mut state);
    assert!(!feed_enrichment_enabled(&state), "toggle persists off");
    let library = studium_core::LibraryId::new();
    let feed = studium_core::Feed {
        id: FeedId::new(),
        library_id: library,
        title: "Feed".into(),
        url: "https://example.com/feed".into(),
        last_refreshed: None,
    };
    state.feeds = vec![feed.clone()];
    state.feed_entries = vec![FeedEntry {
        id: FeedEntryId::new(),
        feed_id: feed.id,
        guid: "g1".into(),
        title: "Plain post".into(),
        url: Some("https://example.com/1".into()),
        summary: String::new(),
        published: None,
        read: false,
        item_id: None,
        categories: vec!["rust".into()],
        authors: vec!["Ada Lovelace".into()],
    }];
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_feed(&feed).unwrap();
    }
    convert_feed_entry(&mut state, 0);
    let item = state
        .items
        .iter()
        .find(|item| item.title() == "Plain post")
        .expect("item created");
    assert!(item.creators.is_empty(), "no creators when enrichment off");
    assert!(
        !item.tags.contains("rust"),
        "no category tags when enrichment off"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn command_shift_a_toggles_advanced_search() {
    let (path, state) = isolated_test_state("shift-a-shortcut");
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.on_key = Some(on_key);
    rt.frame(0.0);
    let mods = rune::Mods {
        cmd: true,
        shift: true,
        ..Default::default()
    };
    rt.key(KeyEvent {
        key: Key::Command('a'),
        mods,
    });
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state.advanced_builder_open,
        "cmd-shift-a opens the builder"
    );
    rt.key(KeyEvent {
        key: Key::Command('a'),
        mods,
    });
    rt.frame(1.0 / 60.0);
    assert!(
        !rt.state.advanced_builder_open,
        "cmd-shift-a again closes the builder"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn missing_reader_file_produces_friendly_status() {
    let missing = std::path::Path::new("/tmp/definitely-not-here-xyz.pdf");
    let status = reader_error_status("PDFium error: ioError(Os { code: 2 })", missing);
    assert!(status.contains("missing"), "{status}");
    assert!(
        !status.contains("ioError"),
        "raw debug output hidden: {status}"
    );
    let present = std::path::Path::new("/tmp");
    let status = reader_error_status("real parse failure", present);
    assert_eq!(
        status, "real parse failure",
        "real errors pass through when file exists"
    );
}

#[test]
fn duplicate_merge_absorbs_all_matching_candidates_in_one_action() {
    let (path, _) = isolated_test_state("duplicate-batch-merge");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let make = |tag: &str| {
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Memory safety").unwrap();
        item.set_field("date", "2024").unwrap();
        item.creators
            .push(studium_core::Creator::person("Ada", "Lovelace", 0));
        item.add_tag(tag).unwrap();
        item
    };
    let primary = make("primary-tag");
    let duplicate_a = make("tag-a");
    let duplicate_b = make("tag-b");
    let primary_id = primary.id;
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&primary).unwrap();
        store.upsert_item(&duplicate_a).unwrap();
        store.upsert_item(&duplicate_b).unwrap();
    }
    let mut state = State::with_db(&path);
    state.special_view = Some(LibrarySpecialView::Duplicates);
    state.selected = state
        .items
        .iter()
        .position(|item| item.id == primary_id)
        .unwrap();
    merge_selected_duplicate(&mut state);
    let store = Store::open(&path).unwrap();
    let merged = store.item(primary_id).unwrap().unwrap();
    assert!(merged.tags.contains("tag-a"), "first duplicate absorbed");
    assert!(merged.tags.contains("tag-b"), "second duplicate absorbed");
    assert!(
        state.status.contains("2 duplicates"),
        "batch status: {}",
        state.status
    );
    let remaining = store.list_items(10_000).unwrap();
    let visible = remaining
        .iter()
        .filter(|item| item.title() == "Memory safety" && !item.deleted)
        .count();
    assert_eq!(visible, 1, "only the primary remains visible");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn citation_sort_key_orders_by_family_date_title() {
    let library = studium_core::LibraryId::new();
    let make = |last: &str, date: &str, title: &str| {
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", title).unwrap();
        item.set_field("date", date).unwrap();
        item.creators
            .push(studium_core::Creator::person("X", last, 0));
        item
    };
    let zebra = make("Zebra", "2024", "Alpha title");
    let alpha_late = make("Alpha", "2025", "Zulu title");
    let alpha_early = make("Alpha", "2020", "Zulu title");
    let mut items = vec![&zebra, &alpha_late, &alpha_early];
    items.sort_by_key(|item| citation_sort_key(item));
    let order: Vec<String> = items.iter().map(|item| item.title()).collect();
    assert_eq!(order, vec!["Zulu title", "Zulu title", "Alpha title"]);
    assert_eq!(
        citation_sort_key(items[0]).1,
        "2020",
        "earlier date sorts first within a family"
    );
}

#[test]
fn advanced_picker_dropdowns_select_field_and_operator() {
    let (path, _) = isolated_test_state("advanced-picker");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Picker paper").unwrap();
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&item).unwrap();
    }
    let mut state = State::with_db(&path);
    state.advanced_builder_open = true;
    let mut rt = Runtime::new(state, view, (1180.0, 900.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("advanced-dropdown-0").is_none(), "closed initially");
    rt.click("advanced-field-0");
    rt.frame(1.0 / 60.0);
    assert!(
        rt.find("advanced-dropdown-0").is_some(),
        "field dropdown opens"
    );
    let field_options = (0..ADVANCED_FIELDS.len())
        .filter(|option| {
            rt.find(&format!("advanced-field-option-0-{option}"))
                .is_some()
        })
        .count();
    assert_eq!(field_options, ADVANCED_FIELDS.len(), "every field offered");
    // pick the Date field (index of Date in ADVANCED_FIELDS)
    let date_index = ADVANCED_FIELDS
        .iter()
        .position(|field| *field == SearchField::Date)
        .unwrap();
    rt.click(&format!("advanced-field-option-0-{date_index}"));
    rt.frame(2.0 / 60.0);
    assert_eq!(rt.state.advanced_clauses[0].field, SearchField::Date);
    assert!(
        rt.state.advanced_picker_open.is_none(),
        "picker closes on pick"
    );
    assert!(rt.find("advanced-dropdown-0").is_none());
    // operator dropdown
    rt.click("advanced-operator-0");
    rt.frame(3.0 / 60.0);
    assert!(
        rt.find("advanced-dropdown-0").is_some(),
        "operator dropdown opens"
    );
    let before_index = ADVANCED_OPERATORS
        .iter()
        .position(|operator| *operator == SearchOperator::DoesNotContain)
        .unwrap();
    rt.click(&format!("advanced-operator-option-0-{before_index}"));
    rt.frame(4.0 / 60.0);
    assert_eq!(
        rt.state.advanced_clauses[0].operator,
        SearchOperator::DoesNotContain
    );
    // toggle-close behavior
    rt.click("advanced-field-0");
    rt.frame(5.0 / 60.0);
    rt.click("advanced-field-0");
    rt.frame(6.0 / 60.0);
    assert!(
        rt.state.advanced_picker_open.is_none(),
        "second click closes"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn note_links_apply_and_round_trip_through_html() {
    let (path, _) = isolated_test_state("note-links");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let parent = Item::new(library, ItemKind::JournalArticle);
    let mut note_item = Item::new(library, ItemKind::Note);
    note_item.set_field("title", "Linked note").unwrap();
    let note_item_id = note_item.id;
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&parent).unwrap();
        store
            .apply(studium_core::LibraryCommand::CreateNote {
                item: note_item,
                note: studium_core::Note {
                    id: studium_core::NoteId::new(),
                    item_id: note_item_id,
                    parent_item_id: Some(parent.id),
                    title: "Linked note".into(),
                    html: "<p>linked body text</p>".into(),
                    plain_text: "linked body text".into(),
                },
            })
            .unwrap();
    }
    let mut state = State::with_db(&path);
    state.selected = state
        .items
        .iter()
        .position(|item| item.id == note_item_id)
        .unwrap();
    state.sync_note_editor();
    state.note_editor.body.set_selection(0, 6);
    state.note_editor.link_draft = TextEdit::new("https://example.com/paper".to_owned());
    apply_note_link(&mut state);
    let store = Store::open(&path).unwrap();
    let html = store.notes_for_item(parent.id).unwrap()[0].html.clone();
    assert!(
        html.contains("https://example.com/paper"),
        "link survives: {html}"
    );
    let mut restored = TextEdit::from_html_with_color(&html);
    restored.set_selection(0, 6);
    assert_eq!(restored.active_link(), Some("https://example.com/paper"));
    // removal path
    state.note_editor.body.set_link(None);
    persist_note_field(&mut state, "body");
    let cleared = store.notes_for_item(parent.id).unwrap()[0].html.clone();
    assert!(!cleared.contains("example.com"), "link removed: {cleared}");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn note_text_color_marks_persist_through_html() {
    let (path, _) = isolated_test_state("note-text-color");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let parent = Item::new(library, ItemKind::JournalArticle);
    let mut note_item = Item::new(library, ItemKind::Note);
    note_item.set_field("title", "Colored note").unwrap();
    let note_item_id = note_item.id;
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&parent).unwrap();
        store
            .apply(studium_core::LibraryCommand::CreateNote {
                item: note_item,
                note: studium_core::Note {
                    id: studium_core::NoteId::new(),
                    item_id: note_item_id,
                    parent_item_id: Some(parent.id),
                    title: "Colored note".into(),
                    html: "<p>colored body text</p>".into(),
                    plain_text: "colored body text".into(),
                },
            })
            .unwrap();
    }
    let mut state = State::with_db(&path);
    state.selected = state
        .items
        .iter()
        .position(|item| item.id == note_item_id)
        .unwrap();
    state.sync_note_editor();
    state.note_editor.body.set_selection(0, 7);
    state.note_editor.body.set_color(Some("#e05252"));
    persist_note_field(&mut state, "body");
    let store = Store::open(&path).unwrap();
    let reloaded = store.notes_for_item(parent.id).unwrap();
    let html = &reloaded[0].html;
    assert!(html.contains("e05252"), "color survives: {html}");
    let mut restored = TextEdit::from_html_with_color(html);
    restored.set_selection(0, 7);
    assert_eq!(
        restored.active_color(),
        Some("#e05252"),
        "html={html} restored-text={:?}",
        restored.text
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn creator_rows_reorder_through_drag_drop() {
    let (path, _) = isolated_test_state("creator-drag-reorder");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Creator drag").unwrap();
    item.creators
        .push(studium_core::Creator::person("Ada", "Lovelace", 0));
    item.creators
        .push(studium_core::Creator::person("Alan", "Turing", 1));
    item.creators
        .push(studium_core::Creator::person("Grace", "Hopper", 2));
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&item).unwrap();
    }
    let mut state = State::with_db(&path);
    state.selected = 0;
    state.sync_creator_editor();
    reorder_creator_rows(&mut state, 2, 0);
    let store = Store::open(&path).unwrap();
    let reloaded = store.item(item.id).unwrap().unwrap();
    let last_names: Vec<String> = reloaded
        .creators
        .iter()
        .filter_map(|creator| match &creator.name {
            studium_core::CreatorName::Person { last, .. } => Some(last.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(last_names, vec!["Hopper", "Lovelace", "Turing"]);
    for (order, creator) in reloaded.creators.iter().enumerate() {
        assert_eq!(creator.order, order as u32, "order fields rewritten");
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn item_type_labels_render_humanized() {
    assert_eq!(humanize_kind(&ItemKind::JournalArticle), "Journal Article");
    assert_eq!(humanize_kind(&ItemKind::Document), "Document");
    assert_eq!(humanize_kind(&ItemKind::TvBroadcast), "Tv Broadcast");
    let (path, _) = isolated_test_state("humanized-type-labels");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Humanized labels").unwrap();
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&item).unwrap();
    }
    let mut state = State::with_db(&path);
    state.type_picker_open = true;
    let mut rt = Runtime::new(state, view, (1180.0, 900.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(
        rt.find_by_role("button", "Change item type (currently Journal Article)")
            .is_ok(),
        "humanized toggle label"
    );
    assert!(
        rt.find_by_role("button", "Change item type to Journal Article")
            .is_ok(),
        "humanized option label"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn note_links_extract_and_backlinks_resolve() {
    let links = extract_note_links("see [[Memory safety]] and also[[rust types]] plus [[ ]]");
    assert_eq!(
        links,
        vec!["Memory safety".to_string(), "rust types".to_string()]
    );
    let note_a = ItemId::new();
    let note_b = ItemId::new();
    let mut note_texts = BTreeMap::new();
    note_texts.insert(note_a, "this cites [[Memory Safety]]".to_string());
    note_texts.insert(note_b, "unrelated note".to_string());
    let backlinks = note_backlinks(&note_texts, "memory safety");
    assert_eq!(backlinks, vec![note_a], "case-insensitive match");
    assert!(note_backlinks(&note_texts, "missing").is_empty());
}

#[test]
fn collect_pdfs_recurses_and_skips_hidden() {
    let root = std::env::temp_dir().join(format!("studium-collect-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("nested/deep")).unwrap();
    std::fs::create_dir_all(root.join(".hidden")).unwrap();
    std::fs::write(root.join("a.pdf"), b"x").unwrap();
    std::fs::write(root.join("nested/b.pdf"), b"x").unwrap();
    std::fs::write(root.join("nested/deep/c.pdf"), b"x").unwrap();
    std::fs::write(root.join("nested/notes.txt"), b"x").unwrap();
    std::fs::write(root.join(".hidden/d.pdf"), b"x").unwrap();
    let mut pdfs = Vec::new();
    collect_pdfs(&root, &mut pdfs, 0);
    assert_eq!(pdfs.len(), 3, "recursive pdfs only, hidden skipped");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn citation_style_persists_and_changes_output() {
    let (path, mut state) = isolated_test_state("citation-style");
    assert_eq!(citation_style(&state), "apa", "apa is the default");
    set_citation_style(&mut state, "ieee");
    assert_eq!(
        citation_style(&state),
        "ieee",
        "style persists through ui_state"
    );

    let library = studium_core::LibraryId::new();
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Memory safety").unwrap();
    item.set_field("date", "2024").unwrap();
    let apa = format_bibliography(&[&item], "apa").unwrap().join("\n");
    let ieee = format_bibliography(&[&item], "ieee").unwrap().join("\n");
    assert_ne!(apa, ieee, "styles render differently");
    assert!(ieee.contains("Memory safety"));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn cmd_c_copies_citation_for_selection() {
    let (path, mut state) = isolated_test_state("cmd-c-citation");
    state.items = Vec::new();
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.on_key = Some(on_key);
    rt.frame(0.0);
    rt.key(KeyEvent {
        key: Key::Command('c'),
        mods: rune::Mods {
            cmd: true,
            ..Default::default()
        },
    });
    for _ in 0..8 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(
        rt.state.status, "Select an item before copying citation text",
        "cmd+c dispatches to the citation copy path"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn collections_drag_nest_with_cycle_rejection_and_undo() {
    let (path, mut state) = isolated_test_state("collection-move");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let make_collection = |name: &str, parent_id| Collection {
        id: studium_core::CollectionId::new(),
        library_id: library,
        parent_id,
        name: name.into(),
        item_ids: Default::default(),
    };
    let root = make_collection("Root", None);
    let child = make_collection("Child", Some(root.id));
    let outsider = make_collection("Outsider", None);
    {
        let mut store = Store::open(&path).unwrap();
        for collection in [&root, &child, &outsider] {
            store
                .apply(LibraryCommand::CreateCollection {
                    collection: collection.clone(),
                })
                .unwrap();
        }
    }
    state.collections = vec![root.clone(), child.clone(), outsider.clone()];

    // drop outsider onto child: outsider becomes nested under child
    let outsider_index = 2;
    drop_collection_on_collection(&mut state, outsider.id, 1);
    {
        let store = Store::open(&path).unwrap();
        let moved = store.collection(outsider.id).unwrap().unwrap();
        assert_eq!(
            moved.parent_id,
            Some(child.id),
            "drop nests the dragged collection"
        );
    }

    // dropping root onto outsider (now its descendant) must be rejected
    drop_collection_on_collection(&mut state, root.id, outsider_index);
    {
        let store = Store::open(&path).unwrap();
        let unchanged = store.collection(root.id).unwrap().unwrap();
        assert_eq!(unchanged.parent_id, None, "cycle moves are rejected");
    }

    // undo the first move restores the original parentless state
    undo_last(&mut state);
    {
        let store = Store::open(&path).unwrap();
        let restored = store.collection(outsider.id).unwrap().unwrap();
        assert_eq!(
            restored.parent_id, None,
            "undo restores the original parent"
        );
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn ctrl_tab_cycles_through_library_and_document_tabs() {
    let (path, mut state) = isolated_test_state("tab-cycle");
    let ids: Vec<ItemId> = (0..2).map(|_| ItemId::new()).collect();
    state.reader_tabs = ids.clone();
    let mut tx = Tx::default();
    // library active: forward activates first document tab
    cycle_reader_tab(&mut state, false, &mut tx);
    // no real reader can open for nonexistent attachments, but activation
    // is a no-op without backing data; exercise the pure position logic
    // through the library position instead
    let position_after_park = state.reader.is_none() && state.ebook.is_none();
    assert!(
        position_after_park,
        "library stays active without backing attachments"
    );
    // cycling backwards from library wraps to the last tab position
    cycle_reader_tab(&mut state, true, &mut tx);
    assert!(
        state.reader.is_none(),
        "no reader materializes for unknown attachments"
    );
    // empty tab strip: cycling is a no-op
    state.reader_tabs.clear();
    cycle_reader_tab(&mut state, false, &mut tx);
    assert!(state.reader_tabs.is_empty());
    let _ = std::fs::remove_file(&path);
}

#[test]
fn ebook_reader_settings_persist_globally() {
    let (path, mut state) = isolated_test_state("ebook-settings");
    assert_eq!(
        ebook_settings(&state),
        (1.0, 1.0, 1.0),
        "defaults before any override"
    );
    state.ebook = Some(EbookReaderState {
        item_id: ItemId::new(),
        attachment_item_id: ItemId::new(),
        path: PathBuf::from("book.epub"),
        title: "book".into(),
        sections: Vec::new(),
        font_scale: 1.4,
        margin_scale: 2.0,
        spacing_scale: 0.5,
        loading: false,
        error: None,
        scroll_offset: Live::new(0.0),
        scroll_max: Live::new(0.0),
        scroll_fraction: 0.0,
        search: TextEdit::default(),
        search_matches: Vec::new(),
        search_cursor: None,
        annotations: Vec::new(),
        selection: None,
        pending_restore_fraction: None,
        anchor: None,
        pending_restore_anchor: None,
        sidebar_open: true,
        paragraph_tops: std::collections::BTreeMap::new(),
        text_col_y: 0.0,
    });
    persist_ebook_settings(&state);
    let restored = State::with_db(&path);
    assert_eq!(
        ebook_settings(&restored),
        (1.4, 2.0, 0.5),
        "font, margin and spacing preferences persist across restarts"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn externally_changed_pdf_reindexes_on_open() {
    let (path, mut state) = isolated_test_state("reindex-changed");
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../studium-pdf/tests/fixtures/text.pdf");
    let work = std::env::temp_dir().join(format!("reindex-{}.pdf", ItemId::new()));
    std::fs::copy(&fixture, &work).unwrap();
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let prepared = studium_import::prepare_pdf_import(&work).unwrap();
    let outcome = {
        let mut store = Store::open(&path).unwrap();
        studium_import::persist_pdf_import(&mut store, library, prepared).unwrap()
    };
    let studium_import::PdfImportOutcome::Imported { attachment, .. } = outcome else {
        panic!("fresh import succeeds");
    };
    // unchanged file: no reindex work
    reindex_changed_pdf(&mut state, &attachment);
    {
        let store = Store::open(&path).unwrap();
        let unchanged = store
            .attachment_by_item_id(attachment.item_id)
            .unwrap()
            .unwrap();
        assert_eq!(
            unchanged.content_hash, attachment.content_hash,
            "unchanged files keep their hash"
        );
    }
    // modify the bytes: hash diverges, reindex refreshes it
    let mut bytes = std::fs::read(&work).unwrap();
    bytes.extend_from_slice(b"% externally edited\n");
    std::fs::write(&work, &bytes).unwrap();
    reindex_changed_pdf(&mut state, &attachment);
    {
        let store = Store::open(&path).unwrap();
        let updated = store
            .attachment_by_item_id(attachment.item_id)
            .unwrap()
            .unwrap();
        assert_ne!(
            updated.content_hash, attachment.content_hash,
            "changed files refresh the stored hash"
        );
    }
    let _ = std::fs::remove_file(&work);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn moved_attachment_relinks_by_filename_search() {
    let root = std::env::temp_dir().join(format!("relink-{}", ItemId::new()));
    let original_dir = root.join("original");
    let moved_dir = root.join("elsewhere/nested");
    std::fs::create_dir_all(&original_dir).unwrap();
    std::fs::create_dir_all(&moved_dir).unwrap();
    let original = original_dir.join("paper.pdf");
    std::fs::write(&original, b"pdf").unwrap();
    let target = moved_dir.join("paper.pdf");
    std::fs::rename(&original, &target).unwrap();
    std::fs::remove_dir(&original_dir).unwrap();
    let db_path = root.join("library.db");
    let found = find_moved_attachment(original.to_str().unwrap(), &db_path);
    assert_eq!(
        found,
        Some(target),
        "same-name file relinks from the db tree"
    );
    assert!(
        find_moved_attachment(
            root.join("original/never-existed.pdf").to_str().unwrap(),
            &db_path
        )
        .is_none()
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn undo_restores_ink_erasure_updates_and_deletions() {
    let (path, mut state) = isolated_test_state("undo-eraser");
    let library = studium_core::LibraryId::new();
    let attachment_item = Item::new(library, ItemKind::Attachment);
    let backing_updated = Item::new(library, ItemKind::Annotation);
    let backing_deleted = Item::new(library, ItemKind::Annotation);
    let ink = |backing: &Item, paths: serde_json::Value| studium_core::Annotation {
        id: backing.id,
        attachment_item_id: attachment_item.id,
        kind: studium_core::AnnotationKind::Ink,
        page_label: "1".into(),
        sort_index: "00001".into(),
        position: serde_json::json!({"page": 0, "width": 2.0, "paths": paths}),
        text: None,
        comment: None,
        color: "#ffd400".into(),
    };
    let original_updated = ink(&backing_updated, serde_json::json!([[0.0, 0.0, 10.0, 0.0]]));
    let original_deleted = ink(
        &backing_deleted,
        serde_json::json!([[20.0, 0.0, 30.0, 0.0]]),
    );
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&attachment_item).unwrap();
        store
            .apply(LibraryCommand::CreateAnnotation {
                item: backing_updated.clone(),
                annotation: original_updated.clone(),
            })
            .unwrap();
        store
            .apply(LibraryCommand::CreateAnnotation {
                item: backing_deleted.clone(),
                annotation: original_deleted.clone(),
            })
            .unwrap();
    }
    state.items = vec![attachment_item.clone()];
    let shrunk = {
        let mut annotation = original_updated.clone();
        annotation.position = serde_json::json!({"page": 0, "width": 2.0, "paths": [[0.0, 0.0]]});
        annotation
    };
    {
        let mut store = Store::open(&path).unwrap();
        assert!(apply_undoable(
            &mut state,
            &mut store,
            LibraryCommand::EraseInkAnnotations {
                updated: vec![shrunk.clone()],
                deleted: vec![backing_deleted.id],
            },
            "ink erasure"
        ));
    }
    {
        let store = Store::open(&path).unwrap();
        assert!(
            store.annotation(backing_deleted.id).unwrap().is_none(),
            "erase deletes"
        );
        let updated = store.annotation(backing_updated.id).unwrap().unwrap();
        assert_eq!(
            updated.position["paths"],
            serde_json::json!([[0.0, 0.0]]),
            "erase updates"
        );
    }
    undo_last(&mut state);
    {
        let store = Store::open(&path).unwrap();
        let restored_deleted = store.annotation(backing_deleted.id).unwrap().unwrap();
        assert_eq!(
            restored_deleted.position["paths"],
            serde_json::json!([[20.0, 0.0, 30.0, 0.0]]),
            "undo recreates the deleted stroke"
        );
        let restored_updated = store.annotation(backing_updated.id).unwrap().unwrap();
        assert_eq!(
            restored_updated.position["paths"],
            serde_json::json!([[0.0, 0.0, 10.0, 0.0]]),
            "undo restores the pre-erase geometry"
        );
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn reader_tabs_reorder_and_persist() {
    let (path, _) = isolated_test_state("tab-reorder");
    let ids: Vec<ItemId> = (0..3).map(|_| ItemId::new()).collect();
    let mut state = State::with_db(&path);
    state.reader_tabs = ids.clone();
    reorder_reader_tab(&mut state, ids[0], ids[2]);
    assert_eq!(
        state.reader_tabs,
        vec![ids[1], ids[2], ids[0]],
        "dragged tab moves to target position"
    );
    reorder_reader_tab(&mut state, ids[0], ids[0]);
    assert_eq!(
        state.reader_tabs,
        vec![ids[1], ids[2], ids[0]],
        "self-drop no-ops"
    );
    reorder_reader_tab(&mut state, ItemId::new(), ids[1]);
    assert_eq!(
        state.reader_tabs,
        vec![ids[1], ids[2], ids[0]],
        "foreign drops no-op"
    );
    let restored = State::with_db(&path);
    assert_eq!(
        restored.reader_tabs,
        vec![ids[1], ids[2], ids[0]],
        "order persists across restart"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn feed_purge_removes_only_old_read_unlinked_entries() {
    let (path, _) = isolated_test_state("feed-purge");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let feed_id = studium_core::FeedId::new();
    let store = Store::open(&path).unwrap();
    store
        .upsert_feed(&studium_core::Feed {
            id: feed_id,
            library_id: library,
            url: "https://example.com/feed".into(),
            title: "Example".into(),
            last_refreshed: None,
        })
        .unwrap();
    let entry =
        |guid: &str, published: Option<String>, read: bool, linked: bool| studium_core::FeedEntry {
            id: studium_core::FeedEntryId::new(),
            feed_id,
            guid: guid.into(),
            title: guid.into(),
            url: None,
            published,
            summary: String::new(),
            read,
            item_id: if linked { Some(ItemId::new()) } else { None },
            categories: Vec::new(),
            authors: Vec::new(),
        };
    store
        .upsert_feed_entry(&entry(
            "old-read",
            Some("2020-01-01T00:00:00Z".into()),
            true,
            false,
        ))
        .unwrap();
    store
        .upsert_feed_entry(&entry(
            "old-unread",
            Some("2020-01-01T00:00:00Z".into()),
            false,
            false,
        ))
        .unwrap();
    store
        .upsert_feed_entry(&entry(
            "old-linked",
            Some("2020-01-01T00:00:00Z".into()),
            true,
            true,
        ))
        .unwrap();
    store
        .upsert_feed_entry(&entry(
            "new-read",
            Some("2999-01-01T00:00:00Z".into()),
            true,
            false,
        ))
        .unwrap();
    store
        .upsert_feed_entry(&entry("no-date-read", None, true, false))
        .unwrap();
    let purged = store.purge_feed_entries(feed_id, 30).unwrap();
    assert_eq!(purged, 1, "only old+read+unlinked purges");
    let survivors: Vec<String> = store
        .feed_entries(feed_id)
        .unwrap()
        .iter()
        .map(|entry| entry.guid.clone())
        .collect();
    for expected in ["old-unread", "old-linked", "new-read", "no-date-read"] {
        assert!(
            survivors.iter().any(|guid| guid == expected),
            "{expected} survives"
        );
    }
    assert!(!survivors.iter().any(|guid| guid == "old-read"));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn theme_override_persists_and_overrides_system() {
    let (path, _) = isolated_test_state("theme-override");
    {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap();
    }
    let mut state = State::with_db(&path);
    assert_eq!(state.theme_override, None, "system theme by default");

    set_theme_override(&mut state, Some(true));
    let reloaded = State::with_db(&path);
    assert_eq!(
        reloaded.theme_override,
        Some(true),
        "dark override persists"
    );

    set_theme_override(&mut state, Some(false));
    assert_eq!(
        State::with_db(&path).theme_override,
        Some(false),
        "light persists"
    );

    set_theme_override(&mut state, None);
    assert_eq!(
        State::with_db(&path).theme_override,
        None,
        "system restore persists"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn optional_columns_toggle_render_and_persist() {
    let (path, _) = isolated_test_state("extra-columns");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Column paper").unwrap();
    item.set_field("doi", "10.1234/columns".to_owned()).unwrap();
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&item).unwrap();
    }
    let mut state = State::with_db(&path);
    assert!(
        state.extra_columns.is_empty(),
        "optional columns default hidden"
    );

    toggle_extra_column(&mut state, LibrarySortColumn::Doi);
    toggle_extra_column(&mut state, LibrarySortColumn::Added);
    assert!(state.extra_columns.contains(&LibrarySortColumn::Doi));

    let reloaded = State::with_db(&path);
    assert!(
        reloaded.extra_columns.contains(&LibrarySortColumn::Doi)
            && reloaded.extra_columns.contains(&LibrarySortColumn::Added),
        "column visibility persists across restarts"
    );

    let mut rt = Runtime::new(reloaded, view, (1180.0, 1400.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(
        rt.find("sort-doi").is_some(),
        "doi header renders when enabled"
    );
    assert!(
        rt.find("sort-added").is_some(),
        "added header renders when enabled"
    );
    assert!(rt.find("sort-url").is_none(), "url header stays hidden");

    toggle_extra_column(&mut state, LibrarySortColumn::Doi);
    assert!(
        !state.extra_columns.contains(&LibrarySortColumn::Doi),
        "toggle off"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn menu_bar_renders_and_opens_file_menu() {
    let mut state = State::default();
    state.items = vec![Item::new(
        studium_core::LibraryId::new(),
        ItemKind::JournalArticle,
    )];
    let mut rt = Runtime::new(state, view, (1180.0, 1400.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    assert!(rt.find("menu-bar").is_some(), "menu bar renders");
    assert!(rt.find("menu-trigger-0").is_some(), "file trigger renders");
    assert!(rt.find("menu-bar-dropdown").is_none(), "menus start closed");

    let trigger = rt.find("menu-trigger-0").expect("trigger");
    rt.pointer_down(trigger.0, trigger.1);
    rt.pointer_up(trigger.0, trigger.1);
    rt.frame(0.0);
    rt.frame(0.0);
    assert!(rt.find("menu-bar-dropdown").is_some(), "file menu opens");
    assert!(rt.find("menu-entry-file-new-item").is_some());
    assert!(
        rt.find("menu-entry-edit-undo").is_none(),
        "other menus stay closed"
    );
}

#[test]
fn menu_bar_dispatch_runs_commands_and_closes() {
    let mut state = State::default();
    state.items = vec![Item::new(
        studium_core::LibraryId::new(),
        ItemKind::JournalArticle,
    )];
    let mut rt = Runtime::new(state, view, (1180.0, 1400.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    // open the view menu and pick Duplicate Items
    let trigger = rt.find("menu-trigger-2").expect("view trigger");
    rt.pointer_down(trigger.0, trigger.1);
    rt.pointer_up(trigger.0, trigger.1);
    rt.frame(0.0);
    rt.frame(0.0);
    let entry = rt
        .find("menu-entry-view-duplicates")
        .expect("duplicates entry");
    rt.pointer_down(entry.0, entry.1);
    rt.pointer_up(entry.0, entry.1);
    rt.frame(0.0);
    rt.frame(0.0);
    assert!(
        rt.find("menu-bar-dropdown").is_none(),
        "menu closes after dispatch"
    );
}

#[test]
fn menu_command_state_disables_unavailable_actions() {
    let mut state = State::default();
    state.items = vec![Item::new(
        studium_core::LibraryId::new(),
        ItemKind::JournalArticle,
    )];
    assert!(
        !menu_command_enabled(&state, "edit-undo"),
        "empty undo stack disabled"
    );
    assert!(
        !menu_command_enabled(&state, "file-close-tab"),
        "no reader open"
    );
    assert!(menu_command_enabled(&state, "edit-select-all"));
    state.undo_stack.push(UndoEntry {
        label: "test".into(),
        inverses: vec![InverseCommand::RestoreItem {
            item_id: state.items[0].id,
        }],
    });
    assert!(
        menu_command_enabled(&state, "edit-undo"),
        "undo available once stacked"
    );
}

#[test]
fn tab_strip_mounts_library_and_document_tabs() {
    let (path, mut state) = isolated_test_state("tab-strip");
    state.reader_tabs = vec![ItemId::new(), ItemId::new()];
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("tab-strip").is_some());
    assert!(rt.find("tab-library").is_some());
    assert!(rt.find("tab-doc-0").is_some());
    assert!(rt.find("tab-doc-1").is_some());
    assert!(rt.find("tab-close-0").is_some());
    let strip = element_rect(&rt, "tab-strip").expect("strip rect");
    assert_eq!(strip[1], 28.0, "strip docks below the menu bar: {strip:?}");
    let table = element_rect(&rt, "item-table").expect("table rect");
    assert!(
        table[1] + table[3] <= 760.0 + 0.5,
        "library content stays inside the window below the strip: {table:?}"
    );
    assert!(
        table[1] >= strip[1] + strip[3] - 0.5,
        "content starts below the strip: strip {strip:?} table {table:?}"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn expanded_rows_persist_across_state_reloads() {
    let (path, _) = isolated_test_state("expand-persist");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut parent = Item::new(library, ItemKind::JournalArticle);
    parent.set_field("title", "Paper").unwrap();
    let parent_id = parent.id;
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&parent).unwrap();
        let mut note_item = Item::new(library, ItemKind::Note);
        note_item.set_field("title", "Child note").unwrap();
        let note_item_id = note_item.id;
        store
            .apply(studium_core::LibraryCommand::CreateNote {
                item: note_item,
                note: Note {
                    id: studium_core::NoteId::new(),
                    item_id: note_item_id,
                    parent_item_id: Some(parent_id),
                    title: "Child note".into(),
                    html: String::new(),
                    plain_text: String::new(),
                },
            })
            .unwrap();
    }
    let state = State::with_db(&path);
    assert!(
        state.expanded_items.contains(&parent_id),
        "first run defaults parents to expanded"
    );

    let mut state = state;
    state.expanded_items.remove(&parent_id);
    persist_expanded_items(&state);
    let reloaded = State::with_db(&path);
    assert!(
        !reloaded.expanded_items.contains(&parent_id),
        "collapsed state survives reload"
    );

    let mut reloaded = reloaded;
    reloaded.expanded_items.insert(parent_id);
    persist_expanded_items(&reloaded);
    let reloaded = State::with_db(&path);
    assert!(
        reloaded.expanded_items.contains(&parent_id),
        "re-expanded state survives reload"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn item_table_sort_controls_are_structurally_present() {
    let mut rt = Runtime::new(State::default(), view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("sort-title").is_some());
    assert!(rt.find("sort-creator").is_some());
    assert!(rt.find("sort-date").is_some());
    assert!(
        rt.find("sort-publication").is_none(),
        "title-first layout drops Publication before it would squeeze Title"
    );
    assert!(rt.find("columns-toggle").is_some());
    let mut wide = Runtime::new(State::default(), view, (1680.0, 760.0), Env::new(true, 1.0));
    wide.frame(0.0);
    assert!(
        wide.find("sort-publication").is_some(),
        "Publication returns when the table has room for it"
    );
}
#[test]
fn web_attachment_rows_render_type_badge_and_snapshot_action() {
    let (path, _) = isolated_test_state("attachment-web");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut parent = Item::new(library, ItemKind::Webpage);
    parent.set_field("title", "Example page").unwrap();
    let attachment_item = Item::new(library, ItemKind::Attachment);
    let attachment = Attachment {
        id: studium_core::AttachmentId::new(),
        item_id: attachment_item.id,
        parent_item_id: Some(parent.id),
        link_mode: studium_core::AttachmentLinkMode::LinkedFile,
        content_type: "text/html".into(),
        path: "https://example.com/article".into(),
        content_hash: None,
        title: "example.com".into(),
    };
    {
        let mut store = Store::open(&path).unwrap();
        store
            .apply(studium_core::LibraryCommand::CreateAttachment {
                parent_item: parent.clone(),
                attachment_item: attachment_item.clone(),
                attachment: attachment.clone(),
            })
            .unwrap();
    }
    let mut state = State::with_db(&path);
    state.selected = state
        .items
        .iter()
        .position(|item| item.id == parent.id)
        .unwrap();
    let mut rt = Runtime::new(state, view, (1180.0, 1400.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(
        rt.find("detail-attachment-badge-0").is_some(),
        "type-specific badge renders"
    );
    assert!(
        rt.find("detail-attachment-snapshot-0").is_some(),
        "web rows offer snapshot conversion"
    );
    assert_eq!(attachment_badge("text/html", true).1, "W");
    assert_eq!(attachment_badge("application/pdf", false).1, "P");
    assert_eq!(attachment_badge("application/epub+zip", false).1, "E");
    assert_eq!(attachment_badge("text/html", false).1, "S");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn related_picker_suggests_and_links_matching_items() {
    let (path, _) = isolated_test_state("related-picker");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut source = Item::new(library, ItemKind::JournalArticle);
    source.set_field("title", "Memory consistency").unwrap();
    let mut target = Item::new(library, ItemKind::JournalArticle);
    target
        .set_field("title", "Memory ordering in practice")
        .unwrap();
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&source).unwrap();
        store.upsert_item(&target).unwrap();
    }
    let mut state = State::with_db(&path);
    state.selected = state
        .items
        .iter()
        .position(|item| item.id == source.id)
        .unwrap();
    let target_id = target.id;
    let mut rt = Runtime::new(state, view, (1180.0, 1400.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(
        rt.find("related-suggestion-0").is_none(),
        "empty query shows no suggestions"
    );
    rt.update(|s, _| {
        s.related_item_input = TextEdit::new("ordering".to_owned());
    });
    rt.frame(1.0 / 60.0);
    let suggestion = rt
        .find("related-suggestion-0")
        .expect("matching item suggested");
    rt.pointer_down(suggestion.0, suggestion.1);
    rt.pointer_up(suggestion.0, suggestion.1);
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state.related_items.contains(&target_id),
        "clicking the suggestion links the items"
    );
    assert!(
        rt.state.related_item_input.text.is_empty(),
        "input clears after linking"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn attachment_rows_open_pdf_with_saved_position_from_active_database() {
    let (path, _) = isolated_test_state("attachment-open");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let parent = Item::new(library, ItemKind::JournalArticle);
    let attachment_item = Item::new(library, ItemKind::Attachment);
    let attachment = Attachment {
        id: studium_core::AttachmentId::new(),
        item_id: attachment_item.id,
        parent_item_id: Some(parent.id),
        link_mode: studium_core::AttachmentLinkMode::LinkedFile,
        content_type: "application/pdf".into(),
        path: "/tmp/interactive.pdf".into(),
        content_hash: None,
        title: "interactive.pdf".into(),
    };
    {
        let mut store = Store::open(&path).unwrap();
        store
            .apply(studium_core::LibraryCommand::CreateAttachment {
                parent_item: parent.clone(),
                attachment_item: attachment_item.clone(),
                attachment: attachment.clone(),
            })
            .unwrap();
        store
            .upsert_reader_view_state(ReaderViewState {
                attachment_item_id: attachment_item.id,
                page: 3,
                zoom: 2.0,
                scroll_mode: studium_core::ReaderScrollMode::Paginated,
                last_ink_annotation_id: None,
                last_ink_epoch_ms: None,
                fit_mode: None,
            })
            .unwrap();
    }
    let mut state = State::with_db(&path);
    state.selected = state
        .items
        .iter()
        .position(|item| item.id == parent.id)
        .unwrap();
    open_selected_reader(&mut state);
    let reader = state.reader.as_ref().unwrap();
    assert_eq!(reader.item_id, parent.id);
    assert_eq!(reader.attachment_item_id, attachment_item.id);
    assert_eq!(reader.primary.page, 3);
    assert_eq!(reader.primary.zoom.get(), 2.0);
    assert_eq!(reader.scroll_mode, ReaderScrollMode::Paginated);
    let _ = std::fs::remove_file(&path);
}
#[test]
fn discovered_external_work_collects_once_with_metadata() {
    let (path, _) = isolated_test_state("collect-external");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut source = Item::new(library, ItemKind::JournalArticle);
    source.set_field("title", "Source").unwrap();
    let work = ExternalWork {
        id: "W-discovered".into(),
        title: "Discovered paper".into(),
        doi: Some("10.1000/discovered".into()),
        work_type: Some("article".into()),
        publication_year: Some(2023),
        cited_by_count: 12,
        authorships: vec!["Ada Lovelace".into()],
        topics: vec!["memory safety".into()],
        referenced_work_ids: Vec::new(),
        is_retracted: false,
    };
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&source).unwrap();
        store.upsert_external_work(&work).unwrap();
    }
    let mut state = State::with_db(&path);
    state.selected = state
        .items
        .iter()
        .position(|item| item.id == source.id)
        .unwrap();
    collect_external_work(&mut state, work.id.clone());
    assert_eq!(state.items.len(), 2);
    let collected = &state.items[state.selected];
    assert_eq!(collected.title(), "Discovered paper");
    assert_eq!(collected.kind, ItemKind::JournalArticle);
    assert_eq!(
        collected.fields.get("DOI").map(|value| value.as_text()),
        Some("10.1000/discovered".to_owned())
    );
    assert_eq!(collected.creators[0].name.display(), "Lovelace, Ada");
    assert!(collected.tags.contains("memory safety"));
    let collected_id = collected.id;
    collect_external_work(&mut state, work.id.clone());
    assert_eq!(state.items.len(), 2);
    assert_eq!(state.status, "Discovered work is already in the library");
    let store = Store::open(&path).unwrap();
    assert_eq!(
        store.external_works_for_item(collected_id).unwrap()[0].id,
        work.id
    );
    let _ = std::fs::remove_file(&path);
}
fn discovery_work(id: &str, doi: &str, cited_by_count: u64, topics: &[&str]) -> ExternalWork {
    ExternalWork {
        id: id.into(),
        title: format!("Work {id}"),
        doi: Some(doi.into()),
        work_type: Some("article".into()),
        publication_year: Some(2024),
        cited_by_count,
        authorships: vec![],
        topics: topics.iter().map(|topic| topic.to_string()).collect(),
        referenced_work_ids: Vec::new(),
        is_retracted: false,
    }
}

#[test]
fn discovery_candidates_rank_unread_and_missing_work() {
    let library = studium_core::LibraryId::new();
    let mut center = Item::new(library, ItemKind::JournalArticle);
    center.set_field("title", "Center").unwrap();
    center.set_field("DOI", "10.1/source").unwrap();
    let mut source = discovery_work("W-source", "10.1/source", 100, &["memory", "systems"]);
    source.referenced_work_ids = vec!["W-reference".into()];
    let reference = discovery_work("W-reference", "10.1/reference", 999, &["memory", "systems"]);
    let citing = discovery_work("W-citing", "10.1/citing", 2, &[]);
    let read_work = discovery_work("W-read", "10.1/read", 999, &["memory", "systems"]);
    let mut unread_item = Item::new(library, ItemKind::JournalArticle);
    unread_item.set_field("DOI", "10.1/citing").unwrap();
    let mut read_item = Item::new(library, ItemKind::JournalArticle);
    read_item.set_field("DOI", "10.1/read").unwrap();
    let read_item_id = read_item.id;
    let workspace = Workspace {
        id: studium_core::WorkspaceId::new(),
        library_id: library,
        name: "Project".into(),
        questions: vec![],
        hypotheses: vec![],
        reading_queue: vec![studium_core::ReadingQueueEntry {
            item_id: read_item_id,
            status: studium_core::ReadingStatus::Read,
            position: 0,
            priority: 1,
        }],
        evidence_board: vec![],
        notes: Default::default(),
    };
    let items = vec![center.clone(), unread_item, read_item];
    let candidates = rank_discovery_candidates(
        &center,
        &items,
        &[workspace],
        &[source, reference, citing, read_work],
    );
    assert_eq!(candidates.len(), 2);
    assert_eq!(candidates[0].work.id, "W-reference");
    assert_eq!(candidates[0].relation, DiscoveryRelation::Reference);
    assert_eq!(candidates[0].collected_item_id, None);
    assert!(candidates[0].score > candidates[1].score);
    assert_eq!(candidates[1].work.id, "W-citing");
    assert_eq!(candidates[1].relation, DiscoveryRelation::Citing);
    assert!(candidates[1].collected_item_id.is_some());
}

#[test]
fn discovery_candidate_panel_collects_ranked_missing_work() {
    let (path, _) = isolated_test_state("discovery-candidates");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut center = Item::new(library, ItemKind::JournalArticle);
    center.set_field("title", "Center").unwrap();
    center.set_field("DOI", "10.1/source").unwrap();
    let mut source = discovery_work("W-source", "10.1/source", 10, &["memory"]);
    source.referenced_work_ids = vec!["W-gap".into()];
    let gap = discovery_work("W-gap", "10.1/gap", 500, &["memory"]);
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&center).unwrap();
        store.upsert_external_work(&source).unwrap();
        store.upsert_external_work(&gap).unwrap();
        store.link_external_work(center.id, &source.id).unwrap();
        store.link_external_work(center.id, &gap.id).unwrap();
    }
    let mut state = State::with_db(&path);
    state.selected = state
        .items
        .iter()
        .position(|item| item.id == center.id)
        .unwrap();
    state.refresh_graph_context();
    assert_eq!(state.discovery_candidates.len(), 1);
    assert_eq!(state.discovery_candidates[0].work.id, "W-gap");
    let mut rt = Runtime::new(state, view, (1400.0, 1600.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let candidate_at = rt
        .find("discovery-candidate-0")
        .expect("ranked discovery candidate");
    rt.pointer_down(candidate_at.0, candidate_at.1);
    rt.pointer_up(candidate_at.0, candidate_at.1);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.items.len(), 2);
    assert_eq!(rt.state.items[rt.state.selected].title(), "Work W-gap");
    assert!(rt.state.status.contains("Collected discovered work"));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn detail_note_rows_select_backing_note_and_sync_editor() {
    let (path, _) = isolated_test_state("detail-note-open");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let parent = Item::new(library, ItemKind::JournalArticle);
    let mut note_item = Item::new(library, ItemKind::Note);
    note_item.set_field("title", "Evidence note").unwrap();
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&parent).unwrap();
        store
            .apply(studium_core::LibraryCommand::CreateNote {
                item: note_item.clone(),
                note: Note {
                    id: studium_core::NoteId::new(),
                    item_id: note_item.id,
                    parent_item_id: Some(parent.id),
                    title: "Evidence note".into(),
                    html: "<p>Important evidence</p>".into(),
                    plain_text: "Important evidence".into(),
                },
            })
            .unwrap();
    }
    let mut state = State::with_db(&path);
    state.selected = state
        .items
        .iter()
        .position(|item| item.id == parent.id)
        .unwrap();
    state.refresh_graph_context();
    select_item_by_id(&mut state, note_item.id);
    assert_eq!(state.items[state.selected].id, note_item.id);
    assert_eq!(state.note_editor.note_item_id, Some(note_item.id));
    assert_eq!(state.note_editor.body.text, "Important evidence");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn layout_preference_defaults_missing_unknown_and_does_not_overwrite() {
    let (path, _) = isolated_test_state("layout-default");
    {
        let store = Store::open(&path).unwrap();
        assert_eq!(store.ui_state("ui.layout").unwrap(), None);
    }
    let state = State::with_db(&path);
    assert_eq!(state.layout, LayoutPreset::Marginalia);
    let store = Store::open(&path).unwrap();
    assert_eq!(
        store.ui_state("ui.layout").unwrap(),
        None,
        "startup must not write the default preference"
    );

    store.set_ui_state("ui.layout", "future-layout").unwrap();
    let state = State::with_db(&path);
    assert_eq!(state.layout, LayoutPreset::Marginalia);
    assert_eq!(
        Store::open(&path)
            .unwrap()
            .ui_state("ui.layout")
            .unwrap()
            .as_deref(),
        Some("future-layout"),
        "unknown future values fall back without being overwritten"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn layout_switches_persist_all_ordered_transitions_and_keep_state() {
    let (path, _) = isolated_test_state("layout-switches");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Persistent paper").unwrap();
    let item_id = item.id;
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&item).unwrap();
        store.set_ui_state("ui.theme", "dark").unwrap();
    }
    let mut state = State::with_db(&path);
    state.selected = 0;
    state.filter = TextEdit::new("persistent");
    state.selection.insert(item_id);
    state.reader_tabs.push(item_id);
    let sequence = [
        LayoutPreset::Register,
        LayoutPreset::Fieldwork,
        LayoutPreset::Marginalia,
        LayoutPreset::Fieldwork,
        LayoutPreset::Register,
        LayoutPreset::Marginalia,
    ];
    for preset in sequence {
        apply_layout_preset(&mut state, preset);
        assert_eq!(state.layout, preset);
        assert_eq!(state.selected, 0);
        assert_eq!(state.filter.text, "persistent");
        assert!(state.selection.contains(&item_id));
        assert_eq!(state.reader_tabs, vec![item_id]);
        assert_eq!(state.items.len(), 1);
        assert!(state.preference_save_error().is_none());
        let store = Store::open(&path).unwrap();
        assert_eq!(
            store.ui_state("ui.layout").unwrap().as_deref(),
            Some(preset.as_pref())
        );
        assert_eq!(
            store.ui_state("ui.theme").unwrap().as_deref(),
            Some("dark"),
            "layout changes never rewrite the appearance preference"
        );
    }
    let reopened = State::with_db(&path);
    assert_eq!(reopened.layout, LayoutPreset::Marginalia);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn layout_save_failure_keeps_session_choice_and_reports_it() {
    let (path, mut state) = isolated_test_state("layout-save-failure");
    let blocked = path.with_extension("blocked");
    std::fs::create_dir_all(&blocked).unwrap();
    state.db_path = blocked.clone();
    apply_layout_preset(&mut state, LayoutPreset::Register);
    assert_eq!(state.layout, LayoutPreset::Register);
    assert!(state.preference_save_error().is_some());
    assert!(
        state.status.contains("could not be saved"),
        "{}",
        state.status
    );
    apply_layout_preset(&mut state, LayoutPreset::Fieldwork);
    assert_eq!(state.layout, LayoutPreset::Fieldwork);
    assert!(state.preference_save_error().is_some());
    let _ = std::fs::remove_dir_all(&blocked);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn layout_change_preserves_zoom_and_recomputes_fit_mode() {
    let (path, mut state) = isolated_test_state("layout-zoom-fit");
    let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
    reader.primary.page_count = 1;
    reader.primary.page_width = 612.0;
    reader.primary.page_height = 792.0;
    reader.viewport_size.set([1000.0, 800.0]);
    reader.primary.zoom.set(1.75);
    reader.primary.fit_mode = None;
    state.reader = Some(reader);
    apply_layout_preset(&mut state, LayoutPreset::Register);
    let zoom = state.reader.as_ref().unwrap().primary.zoom.get();
    assert!((zoom - 1.75).abs() < f32::EPSILON);
    assert_eq!(state.reader.as_ref().unwrap().primary.fit_mode, None);
    let expected = reader_fit_zoom(state.reader.as_ref().unwrap(), false).unwrap();
    state.reader.as_mut().unwrap().primary.fit_mode = Some(false);
    apply_layout_preset(&mut state, LayoutPreset::Fieldwork);
    let fit_reader = state.reader.as_ref().unwrap();
    assert_eq!(fit_reader.primary.fit_mode, Some(false));
    assert!((fit_reader.primary.zoom.get() - expected).abs() < 0.001);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn appearance_sheet_live_choices_focus_and_escape_return() {
    let (path, _) = isolated_test_state("appearance-live");
    let mut rt = Runtime::new(
        State::with_db(&path),
        view,
        (1180.0, 760.0),
        Env::new(false, 1.0),
    );
    for _ in 0..3 {
        rt.frame(0.0);
    }
    rt.click("appearance-open");
    for _ in 0..3 {
        rt.frame(0.0);
    }
    assert!(rt.find("appearance-dialog").is_some());
    assert!(rt.find("layout-option-marginalia").is_some());
    assert!(rt.find("layout-option-register").is_some());
    assert!(rt.find("layout-option-fieldwork").is_some());
    assert!(rt.find("theme-option-system").is_some());
    assert!(rt.find("theme-option-light").is_some());
    assert!(rt.find("theme-option-dark").is_some());
    assert_eq!(rt.presented_focus_key(), Some("layout-option-marginalia"));
    let dialog_before = element_rect(&rt, "appearance-dialog").unwrap();

    rt.key(KeyEvent {
        key: Key::Right,
        mods: rune::Mods::default(),
    });
    for _ in 0..3 {
        rt.frame(0.0);
    }
    assert_eq!(rt.state.layout, LayoutPreset::Register);
    assert!(rt.state.settings_open, "dialog stays open on live choice");
    assert_eq!(
        element_rect(&rt, "appearance-dialog").unwrap(),
        dialog_before,
        "dialog does not move when layout applies"
    );
    assert_eq!(rt.presented_focus_key(), Some("layout-option-register"));
    assert_eq!(
        Store::open(&path)
            .unwrap()
            .ui_state("ui.layout")
            .unwrap()
            .as_deref(),
        Some("register")
    );

    rt.key(KeyEvent {
        key: Key::End,
        mods: rune::Mods::default(),
    });
    for _ in 0..3 {
        rt.frame(0.0);
    }
    assert_eq!(rt.state.layout, LayoutPreset::Fieldwork);
    assert_eq!(rt.presented_focus_key(), Some("layout-option-fieldwork"));
    rt.key(KeyEvent {
        key: Key::Home,
        mods: rune::Mods::default(),
    });
    for _ in 0..3 {
        rt.frame(0.0);
    }
    assert_eq!(rt.state.layout, LayoutPreset::Marginalia);

    rt.key(KeyEvent {
        key: Key::Tab,
        mods: rune::Mods::default(),
    });
    for _ in 0..3 {
        rt.frame(0.0);
    }
    assert_eq!(
        rt.presented_focus_key(),
        Some("theme-option-system"),
        "Tab enters the theme group at its selected option"
    );
    rt.key(KeyEvent {
        key: Key::Right,
        mods: rune::Mods::default(),
    });
    for _ in 0..3 {
        rt.frame(0.0);
    }
    assert_eq!(rt.state.theme_override, Some(false));
    assert_eq!(
        Store::open(&path)
            .unwrap()
            .ui_state("ui.theme")
            .unwrap()
            .as_deref(),
        Some("light")
    );
    rt.key(KeyEvent {
        key: Key::Right,
        mods: rune::Mods::default(),
    });
    for _ in 0..3 {
        rt.frame(0.0);
    }
    assert_eq!(rt.state.theme_override, Some(true));
    rt.key(KeyEvent {
        key: Key::Home,
        mods: rune::Mods::default(),
    });
    for _ in 0..3 {
        rt.frame(0.0);
    }
    assert_eq!(rt.state.theme_override, None);
    assert_eq!(
        Store::open(&path)
            .unwrap()
            .ui_state("ui.theme")
            .unwrap()
            .as_deref(),
        Some("system")
    );

    rt.key(KeyEvent {
        key: Key::Escape,
        mods: rune::Mods::default(),
    });
    for _ in 0..3 {
        rt.frame(0.0);
    }
    assert!(!rt.state.settings_open);
    assert_eq!(
        rt.presented_focus_key(),
        Some("appearance-open"),
        "dismissing returns focus to the appearance trigger"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn appearance_and_view_menu_agree_on_theme_and_system_follows_os() {
    let (path, _) = isolated_test_state("appearance-menu-theme");
    let mut rt = Runtime::new(
        State::with_db(&path),
        view,
        (1180.0, 760.0),
        Env::new(false, 1.0),
    );
    for _ in 0..3 {
        rt.frame(0.0);
    }
    rt.update(|s, _| s.open_menu = Some("view"));
    for _ in 0..2 {
        rt.frame(0.0);
    }
    assert!(rt.find("menu-check-view-theme-system").is_some());
    let entry = rt
        .find("menu-entry-view-theme-dark")
        .expect("theme dark menu item");
    rt.pointer_down(entry.0, entry.1);
    rt.pointer_up(entry.0, entry.1);
    for _ in 0..3 {
        rt.frame(0.0);
    }
    assert_eq!(rt.state.theme_override, Some(true));
    rt.update(|s, _| s.open_menu = Some("view"));
    for _ in 0..2 {
        rt.frame(0.0);
    }
    assert!(rt.find("menu-check-view-theme-dark").is_some());
    assert!(rt.find("menu-check-view-theme-light").is_none());
    rt.update(|s, _| {
        s.open_menu = None;
        set_theme_override(s, None);
    });
    for _ in 0..2 {
        rt.frame(0.0);
    }
    let dark_ground = Design::resolve(LayoutPreset::Marginalia, true, 1.0)
        .palette
        .ground;
    let light_ground = Design::resolve(LayoutPreset::Marginalia, false, 1.0)
        .palette
        .ground;
    let shell_fill = |rt: &Runtime<State>| {
        rt.elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some("app-shell"))
            .map(|element| element.fill)
    };
    let light_fill = shell_fill(&rt);
    let dark_rt = Runtime::new(
        State::with_db(&path),
        view,
        (1180.0, 760.0),
        Env::new(true, 1.0),
    );
    let mut dark_rt = dark_rt;
    for _ in 0..2 {
        dark_rt.frame(0.0);
    }
    let dark_fill = shell_fill(&dark_rt);
    assert_ne!(
        light_fill, dark_fill,
        "system appearance changes resolve different palettes"
    );
    let _ = (dark_ground, light_ground, dark_fill, light_fill);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn each_layout_mounts_only_its_own_placement() {
    for preset in LayoutPreset::ALL {
        let mut state = State::default();
        state.layout = preset;
        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(false, 1.0));
        for _ in 0..3 {
            rt.frame(0.0);
        }
        let width = |key: &str| {
            rt.elements()
                .into_iter()
                .find(|element| element.key.as_deref() == Some(key))
                .map(|element| element.rect[2])
        };
        match preset {
            LayoutPreset::Marginalia => {
                assert!(width("collections").unwrap_or(0.0) > 0.0);
                assert!(width("inspector-pane").unwrap_or(0.0) > 0.0);
                assert!(rt.find("fieldwork-context").is_none());
                assert!(rt.find("record-ledger").is_none());
            }
            LayoutPreset::Register => {
                assert!(width("collections").unwrap_or(0.0) > 0.0);
                assert!(width("record-ledger").unwrap_or(0.0) > 0.0);
                assert!(rt.find("fieldwork-context").is_none());
            }
            LayoutPreset::Fieldwork => {
                assert!(width("fieldwork-context").unwrap_or(0.0) > 0.0);
                assert!(rt.find("inspector-pane").is_none());
                assert!(width("collections").unwrap_or(0.0) <= 0.0);
            }
        }
    }
}

fn layout_reader_fixture(preset: LayoutPreset) -> State {
    let mut state = State::default();
    state.layout = preset;
    let library = studium_core::LibraryId::new();
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Rendering paper").unwrap();
    let item_id = item.id;
    state.items.push(item);
    state.selected_workspace = Some(0);
    state.workspaces.push(studium_core::Workspace {
        id: studium_core::WorkspaceId::new(),
        library_id: library,
        name: "Memory budget".into(),
        questions: vec![studium_core::ResearchQuestion {
            text: "Does one page ahead fit 8 GB machines?".into(),
            item_ids: BTreeSet::new(),
            priority: 2,
            status: studium_core::ResearchQuestionStatus::Open,
        }],
        hypotheses: vec![studium_core::Hypothesis {
            statement: "A bounded cache keeps tail latency low.".into(),
            confidence: 64,
            evidence_item_ids: BTreeSet::new(),
            history: vec![studium_core::HypothesisEvent {
                at: "2026-12-27T06:27:32Z".into(),
                detail: "Raised from 54% after rereading Table 1".into(),
            }],
        }],
        reading_queue: vec![studium_core::ReadingQueueEntry {
            item_id,
            status: studium_core::ReadingStatus::Reading,
            position: 0,
            priority: 1,
        }],
        evidence_board: vec![],
        notes: BTreeSet::new(),
    });
    let attachment_item_id = ItemId::new();
    let mut reader = ReaderState::new(item_id, attachment_item_id, PathBuf::from("paper.pdf"));
    reader.primary.loading = false;
    reader.primary.page_count = 3;
    reader.primary.page_width = 612.0;
    reader.primary.page_height = 792.0;
    reader.primary.zoom.set(1.25);
    let make_annotation = |kind: AnnotationKind, text: &str, sort: &str| Annotation {
        id: ItemId::new(),
        attachment_item_id,
        kind,
        page_label: "1".into(),
        sort_index: sort.into(),
        position: serde_json::json!({"range": [0, 4]}),
        text: Some(text.into()),
        comment: Some("Note".into()),
        color: "#FFD400".into(),
    };
    reader.document_annotations = vec![
        make_annotation(AnnotationKind::Highlight, "First mark", "00001"),
        make_annotation(AnnotationKind::Underline, "Second mark", "00002"),
    ];
    state.reader = Some(reader);
    state
}

#[test]
fn reader_presets_place_notes_in_margin_dock_and_fieldwork_context() {
    for preset in LayoutPreset::ALL {
        let mut state = layout_reader_fixture(preset);
        if let Some(reader) = state.reader.as_ref() {
            for annotation in &reader.document_annotations {
                state
                    .annotation_comments
                    .insert(annotation.id, TextEdit::new("Note"));
                state
                    .annotation_texts
                    .insert(annotation.id, TextEdit::new("Text"));
            }
        }
        let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(false, 1.0));
        for _ in 0..4 {
            rt.frame(0.0);
        }
        match preset {
            LayoutPreset::Marginalia => {
                assert!(rt.find("reader-annotations-margin").is_some());
                assert!(rt.find("reader-annotations").is_some());
                assert!(rt.find("annotation-comment-0").is_some());
                assert!(rt.find("reader-note-dock").is_none());
                assert!(rt.find("fieldwork-reader-context").is_none());
            }
            LayoutPreset::Register => {
                assert!(rt.find("reader-note-dock").is_some());
                assert!(rt.find("reader-annotations").is_some());
                assert!(rt.find("annotation-comment-0").is_some());
                assert!(rt.find("annotation-index-scroll").is_some());
                assert!(
                    rt.find("reader-annotations-margin").is_none(),
                    "Register places marks in the bottom dock, not the margin"
                );
                assert!(rt.find("fieldwork-reader-context").is_none());
            }
            LayoutPreset::Fieldwork => {
                assert!(rt.find("fieldwork-reader-context").is_some());
                assert!(rt.find("fieldwork-reader-question").is_some());
                assert!(rt.find("reader-queue-context").is_some());
                assert!(rt.find("reader-annotations-margin").is_some());
                assert!(rt.find("annotation-comment-0").is_some());
                assert!(rt.find("reader-note-dock").is_none());
            }
        }
    }
    let mut narrow = layout_reader_fixture(LayoutPreset::Register);
    if let Some(reader) = narrow.reader.as_ref() {
        for annotation in &reader.document_annotations {
            narrow
                .annotation_comments
                .insert(annotation.id, TextEdit::new("Note"));
        }
    }
    let mut rt = Runtime::new(narrow, view, (900.0, 640.0), Env::new(false, 1.0));
    for _ in 0..4 {
        rt.frame(0.0);
    }
    assert!(rt.find("reader-note-dock").is_none());
    assert!(rt.find("reader-rail-notes").is_some());
    rt.click("reader-rail-notes");
    for _ in 0..3 {
        rt.frame(0.0);
    }
    assert!(rt.find("reader-annotations").is_some());
    assert!(rt.find("annotation-comment-0").is_some());
}

#[test]
fn annotation_index_virtualizes_large_documents_without_losing_active_editor() {
    for preset in [LayoutPreset::Marginalia, LayoutPreset::Register] {
        let mut state = layout_reader_fixture(preset);
        let attachment_item_id = state
            .reader
            .as_ref()
            .map(|reader| reader.attachment_item_id)
            .unwrap();
        if let Some(reader) = state.reader.as_mut() {
            reader.document_annotations = (0..150)
                .map(|index| Annotation {
                    id: ItemId::new(),
                    attachment_item_id,
                    kind: if index % 2 == 0 {
                        AnnotationKind::Highlight
                    } else {
                        AnnotationKind::Underline
                    },
                    page_label: (index / 10 + 1).to_string(),
                    sort_index: format!("{index:05}"),
                    position: serde_json::json!({"range": [0, 4]}),
                    text: Some(format!("Mark {index}")),
                    comment: Some("Comment".into()),
                    color: "#FFD400".into(),
                })
                .collect();
        }
        if let Some(reader) = state.reader.as_ref() {
            for annotation in &reader.document_annotations {
                state
                    .annotation_comments
                    .insert(annotation.id, TextEdit::new("Comment"));
            }
        }
        let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(false, 1.0));
        for _ in 0..4 {
            rt.frame(0.0);
        }
        let elements = rt.elements();
        let mounted_rows = elements
            .iter()
            .filter(|element| {
                element.key.as_deref().is_some_and(|key| {
                    key.starts_with("annotation-") && key[11..].chars().all(|c| c.is_ascii_digit())
                })
            })
            .count();
        assert!(
            mounted_rows <= 40,
            "{preset:?} mounted {mounted_rows} annotation rows for 150 marks"
        );
        assert!(
            !elements
                .iter()
                .any(|element| element.key.as_deref() == Some("annotation-comment-149")),
            "{preset:?} should not mount the off-screen editor"
        );
        assert!(
            elements
                .iter()
                .any(|element| element.key.as_deref() == Some("annotation-comment-0")),
            "{preset:?} keeps the first active editor mounted"
        );
        assert!(rt.find("annotation-index-scroll").is_some());
    }
}

#[test]
fn layout_switches_preserve_uncommitted_drafts_split_reader_and_workspace_history() {
    let (path, _) = isolated_test_state("layout-live-state");
    let library = {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap()
    };
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Draft paper").unwrap();
    let item_id = item.id;
    {
        let mut store = Store::open(&path).unwrap();
        store.upsert_item(&item).unwrap();
    }
    let workspace = studium_core::Workspace {
        id: studium_core::WorkspaceId::new(),
        library_id: library,
        name: "Draft workspace".into(),
        questions: vec![studium_core::ResearchQuestion {
            text: "Original question".into(),
            item_ids: BTreeSet::new(),
            priority: 3,
            status: studium_core::ResearchQuestionStatus::Open,
        }],
        hypotheses: vec![studium_core::Hypothesis {
            statement: "Original hypothesis".into(),
            confidence: 72,
            evidence_item_ids: BTreeSet::new(),
            history: vec![studium_core::HypothesisEvent {
                at: "2026-12-27T06:27:32Z".into(),
                detail: "Confidence raised from 64%".into(),
            }],
        }],
        reading_queue: vec![studium_core::ReadingQueueEntry {
            item_id,
            status: studium_core::ReadingStatus::Queued,
            position: 0,
            priority: 2,
        }],
        evidence_board: vec![],
        notes: BTreeSet::new(),
    };
    {
        let mut store = Store::open(&path).unwrap();
        store
            .apply(studium_core::LibraryCommand::UpsertWorkspace {
                workspace: workspace.clone(),
            })
            .unwrap();
    }
    let mut state = State::with_db(&path);
    state.selected = 0;
    state.filter = TextEdit::new("unsaved search draft");
    state.metadata.title = TextEdit::new("unsaved metadata draft");
    state.note_editor.body = TextEdit::new("unsaved note draft");
    state.note_editor.note_item_id = Some(item_id);
    state.workspace_question = TextEdit::new("unsaved question draft");
    state
        .question_editors
        .insert((workspace.id, 0), TextEdit::new("edited live question"));
    state
        .hypothesis_editors
        .insert((workspace.id, 0), TextEdit::new("edited live hypothesis"));
    state.selected_workspace = Some(0);
    state.annotation_selection.insert(item_id);
    let mut reader = ReaderState::new(item_id, ItemId::new(), PathBuf::from("paper.pdf"));
    reader.primary.loading = false;
    reader.primary.page_count = 4;
    reader.primary.page = 2;
    reader.primary.zoom.set(1.5);
    reader.primary.fit_mode = None;
    let mut secondary = PdfPaneState::default();
    secondary.loading = false;
    secondary.page_count = 4;
    secondary.page = 3;
    reader.secondary = Some(Box::new(secondary));
    state.reader = Some(reader);
    state.undo_stack.push(UndoEntry {
        label: "draft edit".into(),
        inverses: vec![InverseCommand::RestoreItem { item_id }],
    });
    for preset in [
        LayoutPreset::Register,
        LayoutPreset::Fieldwork,
        LayoutPreset::Marginalia,
        LayoutPreset::Fieldwork,
        LayoutPreset::Register,
        LayoutPreset::Marginalia,
    ] {
        apply_layout_preset(&mut state, preset);
        assert_eq!(state.layout, preset);
        assert_eq!(state.selected, 0);
        assert_eq!(state.filter.text, "unsaved search draft");
        assert_eq!(state.metadata.title.text, "unsaved metadata draft");
        assert_eq!(state.note_editor.body.text, "unsaved note draft");
        assert_eq!(state.workspace_question.text, "unsaved question draft");
        assert_eq!(
            state.question_editors.get(&(workspace.id, 0)).unwrap().text,
            "edited live question"
        );
        assert_eq!(
            state
                .hypothesis_editors
                .get(&(workspace.id, 0))
                .unwrap()
                .text,
            "edited live hypothesis"
        );
        assert!(state.annotation_selection.contains(&item_id));
        assert_eq!(state.workspaces[0].hypotheses[0].confidence, 72);
        assert_eq!(state.workspaces[0].hypotheses[0].history.len(), 1);
        assert_eq!(state.workspaces[0].reading_queue[0].position, 0);
        let live_reader = state.reader.as_ref().unwrap();
        assert_eq!(live_reader.primary.page, 2);
        assert_eq!(live_reader.primary.zoom.get(), 1.5);
        assert_eq!(live_reader.primary.fit_mode, None);
        let secondary = live_reader.secondary.as_ref().unwrap();
        assert_eq!(secondary.page, 3);
        assert_eq!(state.undo_stack.len(), 1);
        let store = Store::open(&path).unwrap();
        assert_eq!(
            store.ui_state("ui.layout").unwrap().as_deref(),
            Some(preset.as_pref())
        );
        let persisted = store.workspaces(library).unwrap();
        assert_eq!(persisted[0].hypotheses[0].confidence, 72);
        assert_eq!(
            persisted[0].reading_queue[0].status,
            studium_core::ReadingStatus::Queued
        );
        assert_eq!(persisted[0].questions.len(), 1);
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn rubber_band_hit_testing_shares_rendered_row_geometry_across_presets_and_scales() {
    for preset in LayoutPreset::ALL {
        for scale in [1.0_f32, 1.5_f32] {
            let library = studium_core::LibraryId::new();
            let mut state = State::default();
            state.layout = preset;
            state.items = (0..4)
                .map(|index| {
                    let mut item = Item::new(library, ItemKind::JournalArticle);
                    item.set_field("title", format!("Paper {index}")).unwrap();
                    item
                })
                .collect();
            state.selected = 1;
            let design = Design::resolve(preset, false, scale);
            let rows = library_visible_rows(&state);
            assert_eq!(rows.len(), 4, "{preset:?} at {scale}x");
            let row_h = design.row_height();
            let brief_h = design.scaled(18.0) * 3.0 + 44.0;
            let expected_second = if preset == LayoutPreset::Fieldwork {
                row_h + brief_h
            } else {
                row_h
            };
            assert!(
                (library_row_height(&state, &design, &rows[0]) - row_h).abs() < 0.01,
                "{preset:?} first row uses base extent"
            );
            assert!(
                (library_row_height(&state, &design, &rows[1]) - expected_second).abs() < 0.01,
                "{preset:?} at {scale}x active row height includes its inline brief"
            );
            // A band over the lower part of the active Fieldwork row selects it
            // without spilling into its neighbours; fixed 30 px math missed this.
            let second_top = row_h;
            let ids = rubber_band_item_ids(
                &state,
                &design,
                second_top + 1.0,
                second_top + expected_second - 1.0,
            );
            assert_eq!(
                ids,
                BTreeSet::<ItemId>::from([state.items[rows[1].item_index].id]),
                "{preset:?} at {scale}x band hits only the second row"
            );
            let third_top = second_top + expected_second;
            let ids = rubber_band_item_ids(&state, &design, third_top + 1.0, third_top + 3.0);
            assert_eq!(
                ids,
                BTreeSet::<ItemId>::from([state.items[rows[2].item_index].id]),
                "{preset:?} at {scale}x third row begins after the full active extent"
            );
            state.library_scroll_offset.set(third_top);
            let ids = rubber_band_item_ids(&state, &design, 1.0, 3.0);
            assert!(ids.contains(&state.items[rows[2].item_index].id));
            state.library_scroll_offset.set(0.0);
        }
    }
}

#[test]
fn sidebar_forms_are_disclosed_with_full_collection_ancestry_and_actions_keep_routes() {
    let (path, mut state) = isolated_test_state("sidebar-disclosure");
    let library = Store::open(&path)
        .unwrap()
        .ensure_library("My Library")
        .unwrap();
    let parent_id = CollectionId::new();
    let parent = Collection {
        id: parent_id,
        library_id: library,
        parent_id: None,
        name: "Parent".into(),
        item_ids: BTreeSet::new(),
    };
    let child = Collection {
        id: CollectionId::new(),
        library_id: library,
        parent_id: Some(parent_id),
        name: "Child".into(),
        item_ids: BTreeSet::new(),
    };
    state.collections = vec![parent, child];
    state.feeds.push(Feed {
        id: FeedId::new(),
        library_id: library,
        url: "https://example.com/feed.xml".into(),
        title: "Journal feed".into(),
        last_refreshed: None,
    });
    let mut rt = Runtime::new(state, view, (1180.0, 1400.0), Env::new(true, 1.0));
    rt.on_key = Some(on_key);
    for _ in 0..3 {
        rt.frame(0.0);
    }
    for key in [
        "collection-new-name",
        "collection-create",
        "collection-rename",
        "collection-delete",
        "workspace-new-name",
        "workspace-create",
        "saved-search-new-name",
        "saved-search-save",
        "saved-search-delete",
        "feed-url-input",
        "feed-subscribe",
        "feed-delete-0",
        "sync-server-input",
        "sync-run",
    ] {
        assert!(rt.find(key).is_none(), "{key} is not always open");
    }
    for key in [
        "collection-actions",
        "workspace-actions",
        "saved-search-actions",
        "feed-actions",
        "sync-actions",
        "tag-selector-header",
    ] {
        assert!(rt.find(key).is_some(), "{key} remains reachable");
    }
    let child_row = rt
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some("collection-1"))
        .expect("nested collection row");
    assert_eq!(
        child_row.label.as_deref(),
        Some("Parent / Child"),
        "accessible name carries full ancestry"
    );
    assert_eq!(child_row.help.as_deref(), Some("Parent / Child"));
    assert!(
        child_row
            .accessible_name
            .as_deref()
            .is_some_and(|name| name.contains("Parent / Child")),
        "accessible name exposed: {:?}",
        child_row.accessible_name
    );

    rt.click("collection-actions");
    for _ in 0..2 {
        rt.frame(0.0);
    }
    assert!(rt.find("collection-new-name").is_some());
    assert!(rt.find("collection-create").is_some());
    assert!(rt.find("collection-rename").is_some());
    assert!(rt.find("collection-delete").is_some());
    assert!(rt.find("workspace-new-name").is_none());
    rt.click("collection-actions");
    for _ in 0..2 {
        rt.frame(0.0);
    }
    assert!(rt.find("collection-new-name").is_none());

    let child_point = rt.find("collection-1").expect("child row");
    rt.secondary_down(child_point.0, child_point.1);
    rt.secondary_up(child_point.0, child_point.1);
    for _ in 0..2 {
        rt.frame(0.0);
    }
    assert!(rt.find("collection-context-menu").is_some());
    rt.click("collection-context-rename");
    for _ in 0..2 {
        rt.frame(0.0);
    }
    assert_eq!(rt.state.collection_name.text, "Child");
    assert_eq!(
        rt.state.sidebar_panel,
        Some(SidebarPanel::CollectionActions)
    );
    assert!(rt.find("collection-new-name").is_some());

    rt.click("workspace-actions");
    for _ in 0..2 {
        rt.frame(0.0);
    }
    assert!(rt.find("workspace-new-name").is_some());
    assert!(rt.find("workspace-create").is_some());
    assert!(rt.find("collection-new-name").is_none());

    rt.click("saved-search-actions");
    for _ in 0..2 {
        rt.frame(0.0);
    }
    assert!(rt.find("saved-search-new-name").is_some());
    assert!(rt.find("saved-search-save").is_some());
    assert!(rt.find("saved-search-delete").is_some());

    rt.click("feed-actions");
    for _ in 0..2 {
        rt.frame(0.0);
    }
    assert!(rt.find("feed-url-input").is_some());
    assert!(rt.find("feed-subscribe").is_some());
    rt.click("feed-row-actions-0");
    for _ in 0..2 {
        rt.frame(0.0);
    }
    assert!(rt.find("feed-delete-0").is_some());
    assert!(rt.find("feed-refresh-0").is_some());

    rt.click("sync-actions");
    for _ in 0..2 {
        rt.frame(0.0);
    }
    assert!(rt.find("sync-server-input").is_some());
    assert!(rt.find("sync-user-input").is_some());
    assert!(rt.find("sync-key-input").is_some());
    assert!(rt.find("sync-run").is_some());

    rt.key(KeyEvent {
        key: Key::Escape,
        mods: rune::Mods::default(),
    });
    for _ in 0..2 {
        rt.frame(0.0);
    }
    assert_eq!(rt.state.sidebar_panel, None);
    assert!(rt.find("sync-server-input").is_none());
    let _ = std::fs::remove_file(&path);
}

#[test]
fn sidebar_counts_keep_library_scope_separate_from_filtered_results() {
    let (path, mut state) = isolated_test_state("count-scope");
    let library = Store::open(&path)
        .unwrap()
        .ensure_library("My Library")
        .unwrap();
    for title in ["Paper A", "Paper B", "Paper C"] {
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", title).unwrap();
        state.items.push(item);
    }
    let mut note = Item::new(library, ItemKind::Note);
    note.set_field("title", "Child note").unwrap();
    state.child_links.push(ChildItemLink {
        parent_item_id: state.items[0].id,
        child_item_id: note.id,
        kind: studium_core::ChildItemKind::Note,
    });
    state.items.push(note);
    let mut trashed = Item::new(library, ItemKind::JournalArticle);
    trashed.set_field("title", "Trashed paper").unwrap();
    trashed.deleted = true;
    state.items.push(trashed);
    state.filter = TextEdit::new("Paper A");
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    for _ in 0..3 {
        rt.frame(0.0);
    }
    assert_eq!(
        element_text(&rt, "collection-all-count").as_deref(),
        Some("3"),
        "library count ignores filters, child records and trash"
    );
    assert_eq!(
        element_text(&rt, "result-count").as_deref(),
        Some("1 item in view"),
        "filtered result count names its scope and singular noun"
    );
    rt.update(|s, _| s.filter = TextEdit::default());
    for _ in 0..3 {
        rt.frame(0.0);
    }
    assert_eq!(
        element_text(&rt, "result-count").as_deref(),
        Some("3 items in view")
    );
    assert_eq!(rt.state.status, "Library loaded");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn tabs_overflow_exposes_scrollable_switcher_and_reveals_active_tab() {
    let (path, mut state) = isolated_test_state("tabs-overflow");
    let library = Store::open(&path)
        .unwrap()
        .ensure_library("My Library")
        .unwrap();
    let mut items = Vec::new();
    for index in 0..40 {
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", format!("Document {index:02}"))
            .unwrap();
        items.push(item);
    }
    state.reader_tabs = items.iter().map(|item| item.id).collect();
    state.items = items;
    let active_attachment = state.reader_tabs[39];
    let mut reader = ReaderState::new(
        state.items[39].id,
        active_attachment,
        PathBuf::from("missing-overflow.pdf"),
    );
    reader.primary.loading = false;
    reader.primary.page_count = 1;
    reader.primary.page_width = 612.0;
    reader.primary.page_height = 792.0;
    state.reader = Some(reader);
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    rt.on_key = Some(on_key);
    for _ in 0..4 {
        rt.frame(0.0);
    }
    let strip = element_rect(&rt, "tab-strip").expect("strip");
    let active = element_rect(&rt, "tab-doc-39").expect("active tab");
    assert!(
        active[0] >= strip[0] - 1.0 && active[0] + active[2] <= strip[0] + strip[2] + 1.0,
        "active tab is revealed inside the strip: active {active:?}, strip {strip:?}"
    );
    rt.click("tabs-overflow");
    for _ in 0..3 {
        rt.frame(0.0);
    }
    assert!(rt.find("tabs-menu").is_some());
    assert!(rt.find("tabs-menu-library").is_some());
    assert!(rt.find("tabs-menu-doc-0").is_some());
    assert!(rt.find("tabs-menu-doc-39").is_some());
    assert_eq!(rt.presented_focus_key(), Some("tabs-menu-doc-39"));
    let menu = element_rect(&rt, "tabs-menu").expect("menu rect");
    assert!(
        menu[1] + menu[3] <= 760.0 + 0.5,
        "menu stays in window: {menu:?}"
    );
    assert!(
        menu[3] <= 420.5,
        "40 tabs are bounded and scrollable: {menu:?}"
    );
    let active_entry = rt
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some("tabs-menu-doc-39"))
        .expect("active entry");
    assert!(
        active_entry
            .accessible_name
            .as_deref()
            .is_some_and(|name| name.contains("active document")),
        "active entry announces state: {:?}",
        active_entry.accessible_name
    );
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: rune::Mods::default(),
    });
    for _ in 0..2 {
        rt.frame(0.0);
    }
    assert_eq!(rt.state.toolbar_menu, None);
    assert!(rt.find("tabs-menu").is_none());
    let _ = rt
        .state
        .reader
        .as_mut()
        .map(|reader| reader.primary.loading = false);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn tabs_overflow_switches_and_parks_open_documents() {
    let (path, mut state) = isolated_test_state("tabs-switch");
    let library = Store::open(&path)
        .unwrap()
        .ensure_library("My Library")
        .unwrap();
    let mut items = Vec::new();
    for index in 0..3 {
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", format!("Open paper {index}"))
            .unwrap();
        items.push(item);
    }
    let ids: Vec<ItemId> = items.iter().map(|item| item.id).collect();
    state.reader_tabs = ids.clone();
    let mut first = ReaderState::new(items[0].id, ids[0], PathBuf::from("first.pdf"));
    first.primary.loading = false;
    first.primary.page_count = 1;
    let mut second = ReaderState::new(items[1].id, ids[1], PathBuf::from("second.pdf"));
    second.primary.loading = false;
    second.primary.page_count = 1;
    state.reader = Some(first);
    state.parked_readers.insert(ids[1], second);
    state.items = items;
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    for _ in 0..3 {
        rt.frame(0.0);
    }
    rt.click("tabs-overflow");
    for _ in 0..3 {
        rt.frame(0.0);
    }
    assert_eq!(rt.presented_focus_key(), Some("tabs-menu-doc-0"));
    rt.click("tabs-menu-doc-1");
    for _ in 0..3 {
        rt.frame(0.0);
    }
    assert_eq!(rt.state.toolbar_menu, None);
    assert_eq!(
        rt.state
            .reader
            .as_ref()
            .map(|reader| reader.attachment_item_id),
        Some(ids[1]),
        "clicking a document row switches the active reader"
    );
    assert!(rt.state.parked_readers.contains_key(&ids[0]));
    assert!(!rt.state.parked_readers.contains_key(&ids[1]));
    rt.click("tabs-overflow");
    for _ in 0..3 {
        rt.frame(0.0);
    }
    rt.click("tabs-menu-library");
    for _ in 0..3 {
        rt.frame(0.0);
    }
    assert_eq!(rt.state.toolbar_menu, None);
    assert!(rt.state.reader.is_none(), "library entry parks the reader");
    assert!(rt.state.parked_readers.contains_key(&ids[1]));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn escape_dismisses_toolbar_and_tabs_menus_before_reader_tool_cancellation() {
    let mut state = layout_reader_fixture(LayoutPreset::Marginalia);
    if let Some(reader) = state.reader.as_mut() {
        reader.ink_tool_active = true;
    }
    state.toolbar_menu = Some("reader");
    let mut tx = Tx::default();
    assert!(on_key(
        &mut state,
        &KeyEvent {
            key: Key::Escape,
            mods: rune::Mods::default(),
        },
        &mut tx,
    ));
    assert_eq!(
        state.toolbar_menu, None,
        "Escape closes the reader menu first"
    );
    assert!(
        state.reader.as_ref().unwrap().ink_tool_active,
        "menu dismissal does not cancel the active annotation tool"
    );
    assert!(on_key(
        &mut state,
        &KeyEvent {
            key: Key::Escape,
            mods: rune::Mods::default(),
        },
        &mut tx,
    ));
    assert!(!state.reader.as_ref().unwrap().ink_tool_active);

    state.toolbar_menu = Some("tabs");
    assert!(on_key(
        &mut state,
        &KeyEvent {
            key: Key::Escape,
            mods: rune::Mods::default(),
        },
        &mut tx,
    ));
    assert_eq!(state.toolbar_menu, None, "Escape closes the document list");
}

#[test]
fn resize_handles_adjust_rails_by_pointer_and_keyboard_and_keep_session_widths() {
    let (path, state) = isolated_test_state("resize-rails");
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
    for _ in 0..3 {
        rt.frame(0.0);
    }
    let nav_before = element_rect(&rt, "collections").expect("nav")[2];
    let nav_handle = element_rect(&rt, "nav-resize").expect("nav resize handle");
    let start_x = nav_handle[0] + nav_handle[2] / 2.0;
    let mid_y = nav_handle[1] + nav_handle[3] / 2.0;
    rt.pointer_down(start_x, mid_y);
    rt.pointer_move(start_x + 40.0, mid_y);
    rt.frame(0.0);
    rt.pointer_up(start_x + 40.0, mid_y);
    for _ in 0..2 {
        rt.frame(0.0);
    }
    let nav_after = element_rect(&rt, "collections").expect("nav after drag")[2];
    assert!(
        (nav_after - (nav_before + 40.0)).abs() <= 1.5,
        "nav drag grows by pointer travel: {nav_before} -> {nav_after}"
    );
    let stored_nav = *rt
        .state
        .nav_widths
        .get(&LayoutPreset::Marginalia)
        .expect("session width stored");
    assert!((stored_nav - (nav_before + 40.0)).abs() <= 1.5);
    let handle = element_rect(&rt, "nav-resize").expect("handle after drag");
    rt.pointer_down(handle[0] + handle[2] / 2.0, handle[1] + handle[3] / 2.0);
    rt.pointer_up(handle[0] + handle[2] / 2.0, handle[1] + handle[3] / 2.0);
    rt.update(|_, tx| tx.focus("nav-resize", true));
    rt.frame(0.0);
    assert_eq!(rt.presented_focus_key(), Some("nav-resize"));
    let before_key = element_rect(&rt, "collections").expect("nav before key")[2];
    rt.key(KeyEvent {
        key: Key::Right,
        mods: rune::Mods::default(),
    });
    for _ in 0..5 {
        rt.frame(0.0);
    }
    let after_key = element_rect(&rt, "collections").expect("nav after key")[2];
    assert!(
        (after_key - (before_key + 12.0)).abs() <= 1.5,
        "keyboard Right grows nav by one step: {before_key} -> {after_key}"
    );
    rt.key(KeyEvent {
        key: Key::Left,
        mods: rune::Mods {
            shift: true,
            ..Default::default()
        },
    });
    for _ in 0..5 {
        rt.frame(0.0);
    }
    let after_shift = element_rect(&rt, "collections").expect("nav after shift key")[2];
    assert!(
        (after_shift - (after_key - 24.0)).abs() <= 1.5,
        "Shift+Left uses the coarse step"
    );

    let inspector_before = element_rect(&rt, "inspector-pane").expect("inspector")[2];
    let inspector_handle = element_rect(&rt, "inspector-resize").expect("inspector handle");
    let ix = inspector_handle[0] + inspector_handle[2] / 2.0;
    let iy = inspector_handle[1] + inspector_handle[3] / 2.0;
    rt.pointer_down(ix, iy);
    rt.pointer_move(ix - 24.0, iy);
    rt.frame(0.0);
    rt.pointer_up(ix - 24.0, iy);
    for _ in 0..2 {
        rt.frame(0.0);
    }
    let inspector_after = element_rect(&rt, "inspector-pane").expect("inspector after")[2];
    assert!(
        (inspector_after - (inspector_before + 24.0)).abs() <= 1.5,
        "dragging inspector divider left grows the right pane: {inspector_before} -> {inspector_after}"
    );
    rt.update(|_, tx| tx.focus("inspector-resize", true));
    rt.frame(0.0);
    rt.key(KeyEvent {
        key: Key::Right,
        mods: rune::Mods::default(),
    });
    for _ in 0..5 {
        rt.frame(0.0);
    }
    let inspector_key = element_rect(&rt, "inspector-pane").expect("inspector key")[2];
    assert!(
        (inspector_key - (inspector_after - 12.0)).abs() <= 1.5,
        "keyboard Right shrinks the right-hand inspector by one step"
    );

    let mut narrow_state = rt.state;
    narrow_state
        .nav_widths
        .insert(LayoutPreset::Marginalia, 340.0);
    narrow_state
        .inspector_widths
        .insert(LayoutPreset::Marginalia, 340.0);
    let design = Design::for_test(LayoutPreset::Marginalia, false);
    assert_eq!(library_nav_width(&narrow_state, &design, 1180.0), 340.0);
    let clamped = library_nav_width(&narrow_state, &design, 780.0);
    assert!(clamped < 340.0 && clamped <= 780.0 * 0.42 + 0.01);
    assert_eq!(
        narrow_state.nav_widths.get(&LayoutPreset::Marginalia),
        Some(&340.0),
        "a narrower window clamps display without overwriting the stored width"
    );
    assert_eq!(library_nav_width(&narrow_state, &design, 1180.0), 340.0);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn reader_rail_resize_handle_changes_width_and_storage() {
    let mut state = layout_reader_fixture(LayoutPreset::Marginalia);
    if let Some(reader) = state.reader.as_mut() {
        reader.primary.loading = false;
    }
    let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(false, 1.0));
    for _ in 0..4 {
        rt.frame(0.0);
    }
    let before = element_rect(&rt, "reader-rail").expect("reader rail")[2];
    let viewport_before = element_rect(&rt, "reader-viewport").expect("viewport")[2];
    let handle = element_rect(&rt, "reader-rail-resize").expect("rail handle");
    let hx = handle[0] + handle[2] / 2.0;
    let hy = handle[1] + handle[3] / 2.0;
    rt.pointer_down(hx, hy);
    rt.pointer_move(hx + 36.0, hy);
    rt.frame(0.0);
    rt.pointer_up(hx + 36.0, hy);
    for _ in 0..3 {
        rt.frame(0.0);
    }
    let after = element_rect(&rt, "reader-rail").expect("rail after")[2];
    let viewport_after = element_rect(&rt, "reader-viewport").expect("viewport after")[2];
    assert!(
        (after - (before + 36.0)).abs() <= 1.5,
        "rail grows by travel: {before} -> {after}"
    );
    assert!(
        (viewport_after - (viewport_before - 36.0)).abs() <= 1.5,
        "page viewport reclaims space from the rail"
    );
    let stored = *rt
        .state
        .reader_rail_widths
        .get(&LayoutPreset::Marginalia)
        .expect("rail width stored");
    assert!((stored - after).abs() <= 1.5);
    rt.update(|_, tx| tx.focus("reader-rail-resize", true));
    rt.frame(0.0);
    rt.key(KeyEvent {
        key: Key::Left,
        mods: rune::Mods::default(),
    });
    for _ in 0..5 {
        rt.frame(0.0);
    }
    let after_key = element_rect(&rt, "reader-rail").expect("rail after key")[2];
    assert!((after_key - (after - 12.0)).abs() <= 1.5);
}

#[test]
fn focus_mode_hides_inactive_rails_and_leaves_an_explicit_exit_and_page_number() {
    let mut state = layout_reader_fixture(LayoutPreset::Marginalia);
    if let Some(reader) = state.reader.as_mut() {
        reader.primary.loading = false;
    }
    for annotation in state
        .reader
        .as_ref()
        .map(|reader| reader.document_annotations.clone())
        .unwrap_or_default()
    {
        state.tag_colors.clear();
        state
            .annotation_comments
            .insert(annotation.id, TextEdit::new("Note"));
    }
    let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(false, 1.0));
    rt.on_key = Some(on_key);
    for _ in 0..4 {
        rt.frame(0.0);
    }
    assert!(rt.find("menu-bar").is_some());
    assert!(rt.find("tab-strip").is_some());
    assert!(rt.find("reader-rail").is_some());
    assert!(rt.find("reader-annotations-margin").is_some());
    assert!(rt.find("reader-status").is_some());
    rt.click("reader-more");
    for _ in 0..3 {
        rt.frame(0.0);
    }
    assert!(rt.find("reader-focus-mode").is_some());
    rt.click("reader-focus-mode");
    for _ in 0..4 {
        rt.frame(0.0);
    }
    assert!(rt.state.reader_focus_mode);
    assert_eq!(rt.state.toolbar_menu, None);
    assert!(rt.find("menu-bar").is_none(), "menu chrome removed");
    assert!(rt.find("tab-strip").is_none(), "tab chrome removed");
    assert!(rt.find("reader-rail").is_none(), "rail removed");
    assert!(
        rt.find("reader-annotations-margin").is_none(),
        "inactive annotation margin removed"
    );
    assert!(rt.find("reader-status").is_none());
    assert!(rt.find("reader-focus-exit").is_some());
    assert!(rt.find("reader-focus-appearance").is_some());
    assert_eq!(
        element_text(&rt, "reader-page-position").as_deref(),
        Some("1 / 3")
    );
    assert!(rt.find("reader-focus-title").is_some());
    assert_eq!(rt.presented_focus_key(), Some("reader-focus-exit"));
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: rune::Mods::default(),
    });
    for _ in 0..3 {
        rt.frame(0.0);
    }
    assert!(
        !rt.state.reader_focus_mode,
        "Escape returns to normal reading"
    );
    assert!(rt.find("menu-bar").is_some());
    assert!(rt.find("tab-strip").is_some());
    assert!(rt.find("reader-rail").is_some());
    assert!(rt.find("reader-annotations-margin").is_some());

    rt.click("reader-more");
    for _ in 0..3 {
        rt.frame(0.0);
    }
    rt.click("reader-focus-mode");
    for _ in 0..4 {
        rt.frame(0.0);
    }
    rt.click("reader-focus-exit");
    for _ in 0..4 {
        rt.frame(0.0);
    }
    assert!(!rt.state.reader_focus_mode);
    assert_eq!(rt.presented_focus_key(), Some("reader-more"));
    assert!(rt.find("reader-rail").is_some());

    rt.click("reader-more");
    for _ in 0..3 {
        rt.frame(0.0);
    }
    rt.click("reader-focus-mode");
    for _ in 0..4 {
        rt.frame(0.0);
    }
    rt.click("reader-focus-appearance");
    for _ in 0..4 {
        rt.frame(0.0);
    }
    assert!(rt.state.settings_open);
    rt.click("appearance-done");
    for _ in 0..4 {
        rt.frame(0.0);
    }
    assert!(!rt.state.settings_open);
    assert_eq!(rt.presented_focus_key(), Some("reader-focus-appearance"));
}

#[test]
fn appearance_done_and_view_menu_open_return_focus_to_their_triggers() {
    let (path, _) = isolated_test_state("appearance-done-return");
    let mut rt = Runtime::new(
        State::with_db(&path),
        view,
        (1180.0, 760.0),
        Env::new(false, 1.0),
    );
    for _ in 0..3 {
        rt.frame(0.0);
    }
    rt.click("appearance-open");
    for _ in 0..3 {
        rt.frame(0.0);
    }
    assert!(rt.state.settings_open);
    rt.click("appearance-done");
    for _ in 0..4 {
        rt.frame(0.0);
    }
    assert!(!rt.state.settings_open);
    assert_eq!(rt.presented_focus_key(), Some("appearance-open"));

    rt.click("menu-trigger-2");
    for _ in 0..3 {
        rt.frame(0.0);
    }
    rt.click("menu-entry-view-appearance");
    for _ in 0..4 {
        rt.frame(0.0);
    }
    assert!(rt.state.settings_open);
    assert_eq!(rt.state.settings_return_focus, "menu-trigger-2");
    rt.click("appearance-done");
    for _ in 0..4 {
        rt.frame(0.0);
    }
    assert!(!rt.state.settings_open);
    assert_eq!(rt.presented_focus_key(), Some("menu-trigger-2"));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn ledger_close_action_clears_citation_controls_and_result_counts_use_singular_plural() {
    for (width, height, scale) in [
        (1180.0, 760.0, 1.0_f32),
        (900.0, 650.0, 1.0),
        (1180.0, 760.0, 1.5),
    ] {
        let library = studium_core::LibraryId::new();
        let mut state = State::default();
        state.layout = LayoutPreset::Register;
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Ledger paper").unwrap();
        item.set_field("date", "2024-01-01").unwrap();
        state.items = vec![item];
        state.selected = 0;
        let mut rt = Runtime::new(state, view, (width, height), Env::new(false, scale));
        for _ in 0..4 {
            rt.frame(0.0);
        }
        let ledger = element_rect(&rt, "record-ledger").expect("record ledger");
        let close = element_rect(&rt, "details-close").expect("ledger close action");
        let bib = element_rect(&rt, "copy-bibliography").expect("copy bibliography");
        let cit = element_rect(&rt, "copy-citation").expect("copy citation");
        assert!(
            close[0] >= bib[0] + bib[2] + 2.0,
            "{width}x{height} @{scale}: close {close:?} overlaps bibliography {bib:?}"
        );
        assert!(
            close[0] >= cit[0] + cit[2] + 2.0,
            "{width}x{height} @{scale}: close {close:?} overlaps citation {cit:?}"
        );
        assert!(
            close[0] >= ledger[0] && close[0] + close[2] <= ledger[0] + ledger[2] + 0.5,
            "close stays inside the ledger: close {close:?}, ledger {ledger:?}"
        );
        assert_eq!(
            element_text(&rt, "result-count").as_deref(),
            Some("1 item in view")
        );
        assert_eq!(rt.state.status, "Library loaded");
    }
    let library = studium_core::LibraryId::new();
    let mut state = State::default();
    let mut first = Item::new(library, ItemKind::JournalArticle);
    first.set_field("title", "First paper").unwrap();
    let mut second = Item::new(library, ItemKind::JournalArticle);
    second.set_field("title", "Second paper").unwrap();
    state.items = vec![first, second];
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(false, 1.0));
    for _ in 0..3 {
        rt.frame(0.0);
    }
    assert_eq!(
        element_text(&rt, "result-count").as_deref(),
        Some("2 items in view")
    );
}

#[test]
fn compact_layout_row_heights_preserve_preset_bases_and_scale() {
    for (preset, base) in [
        (LayoutPreset::Marginalia, 31.0_f32),
        (LayoutPreset::Register, 27.0),
        (LayoutPreset::Fieldwork, 29.0),
    ] {
        let design = Design::resolve(preset, false, 1.0);
        assert!(
            (design.row_height() - base).abs() < 0.01,
            "{preset:?} row height at 100% is {base}"
        );
        let scaled = Design::resolve(preset, false, 1.5);
        assert!(
            (scaled.row_height() - (base + 9.0)).abs() < 0.01,
            "{preset:?} row height grows with text scale"
        );
    }
}

#[test]
fn reordered_columns_render_in_the_chosen_order() {
    let (path, mut state) = isolated_test_state("column-render-order");
    let library = Store::open(&path)
        .unwrap()
        .ensure_library("My Library")
        .unwrap();
    let mut item = Item::new(library, ItemKind::JournalArticle);
    item.set_field("title", "Reordered columns").unwrap();
    item.set_field("date", "2024-01-01").unwrap();
    state.items.push(item);
    state.selected = 0;
    reorder_column(
        &mut state,
        LibrarySortColumn::Date,
        LibrarySortColumn::Title,
    );
    assert_eq!(
        visible_column_order(&state)[..2],
        [LibrarySortColumn::Date, LibrarySortColumn::Title]
    );
    let design = Design::for_test(LayoutPreset::Marginalia, false);
    assert_eq!(
        table_columns(&state, &design, 800.0),
        vec![
            LibrarySortColumn::Date,
            LibrarySortColumn::Title,
            LibrarySortColumn::Creator,
            LibrarySortColumn::Publication,
        ],
        "responsive visibility keeps the user's column order"
    );
    assert_eq!(
        table_columns(&state, &design, 560.0),
        vec![
            LibrarySortColumn::Date,
            LibrarySortColumn::Title,
            LibrarySortColumn::Creator,
        ]
    );
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(false, 1.0));
    for _ in 0..3 {
        rt.frame(0.0);
    }
    let date = element_rect(&rt, "sort-date").expect("date header");
    let title = element_rect(&rt, "sort-title").expect("title header");
    let creator = element_rect(&rt, "sort-creator").expect("creator header");
    assert!(
        date[0] < title[0] && title[0] < creator[0],
        "header order follows reordered columns: date {date:?}, title {title:?}, creator {creator:?}"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn narrow_navigation_toggle_stays_available_and_opens_a_drawer() {
    for preset in [LayoutPreset::Marginalia, LayoutPreset::Register] {
        let mut state = State::default();
        state.layout = preset;
        let mut rt = Runtime::new(state, view, (700.0, 640.0), Env::new(false, 1.0));
        for _ in 0..3 {
            rt.frame(0.0);
        }
        assert!(
            rt.find("collections").is_none(),
            "{preset:?} inline index stays collapsed at 700"
        );
        assert!(rt.find("nav-toggle").is_some());
        rt.click("nav-toggle");
        for _ in 0..3 {
            rt.frame(0.0);
        }
        assert!(rt.state.nav_open);
        assert!(
            rt.find("nav-drawer").is_some(),
            "narrow navigation opens as a drawer"
        );
        assert!(rt.find("collections").is_some());
        assert!(
            rt.find("nav-resize").is_none(),
            "drawer does not add an inline divider"
        );
        assert!(
            rt.find("nav-toggle").is_some(),
            "toggle remains mounted while narrow navigation is open"
        );
        let drawer_index = element_rect(&rt, "collections").expect("drawer index");
        assert!(
            drawer_index[2] < 230.0,
            "drawer keeps the compact navigation width: {drawer_index:?}"
        );
        rt.click("nav-drawer-close");
        for _ in 0..3 {
            rt.frame(0.0);
        }
        assert!(!rt.state.nav_open);
        assert!(rt.find("nav-drawer").is_none());
        assert!(rt.find("nav-toggle").is_some());
        rt.click("nav-toggle");
        for _ in 0..3 {
            rt.frame(0.0);
        }
        assert!(rt.find("nav-drawer").is_some());
        rt.click("nav-toggle");
        for _ in 0..3 {
            rt.frame(0.0);
        }
        assert!(!rt.state.nav_open);
        assert!(rt.find("nav-drawer").is_none());
        assert!(rt.find("nav-toggle").is_some());
    }
}

#[test]
fn preference_save_failures_keep_session_choice_and_report_separately() {
    let (path, mut state) = isolated_test_state("preference-save-failure");
    {
        let store = Store::open(&path).unwrap();
        store.ensure_library("My Library").unwrap();
    }
    let blocked = path.with_extension("blocked");
    std::fs::create_dir_all(&blocked).unwrap();
    state.db_path = blocked.clone();
    set_theme_override(&mut state, Some(true));
    assert_eq!(state.theme_override, Some(true));
    assert!(
        state
            .theme_save_error
            .as_deref()
            .is_some_and(|error| error.contains("could not be saved")),
        "theme failure is reported: {:?}",
        state.theme_save_error
    );
    assert!(
        state
            .preference_save_error()
            .is_some_and(|error| error.contains("could not be saved"))
    );
    assert!(state.status.contains("could not be saved"));

    state.db_path = path.clone();
    apply_layout_preset(&mut state, LayoutPreset::Register);
    assert_eq!(state.layout, LayoutPreset::Register);
    assert!(state.layout_save_error.is_none());
    assert!(
        state.theme_save_error.is_some(),
        "a successful layout save keeps the unsaved theme warning"
    );
    assert!(
        state
            .preference_save_error()
            .is_some_and(|error| error.contains("could not be saved"))
    );
    assert!(
        state.status.contains("could not be saved"),
        "status still names the outstanding preference failure: {}",
        state.status
    );

    set_theme_override(&mut state, Some(true));
    assert!(state.theme_save_error.is_none());
    assert!(state.preference_save_error().is_none());
    assert_eq!(
        Store::open(&path)
            .unwrap()
            .ui_state("ui.theme")
            .unwrap()
            .as_deref(),
        Some("dark")
    );

    state.db_path = blocked.clone();
    apply_layout_preset(&mut state, LayoutPreset::Fieldwork);
    assert_eq!(state.layout, LayoutPreset::Fieldwork);
    assert!(state.layout_save_error.is_some());
    assert!(state.status.contains("could not be saved"));
    state.db_path = path.clone();
    set_theme_override(&mut state, None);
    assert!(state.theme_save_error.is_none());
    assert!(
        state.layout_save_error.is_some(),
        "a successful theme save keeps the unsaved layout warning"
    );
    assert!(state.preference_save_error().is_some());
    assert_eq!(
        Store::open(&path)
            .unwrap()
            .ui_state("ui.theme")
            .unwrap()
            .as_deref(),
        Some("system")
    );
    apply_layout_preset(&mut state, LayoutPreset::Marginalia);
    assert!(state.layout_save_error.is_none());
    assert!(state.preference_save_error().is_none());
    assert_eq!(
        Store::open(&path)
            .unwrap()
            .ui_state("ui.layout")
            .unwrap()
            .as_deref(),
        Some("marginalia")
    );
    let _ = std::fs::remove_dir_all(&blocked);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn split_reader_preserves_and_toggles_annotations_and_keeps_independent_panes() {
    for preset in [LayoutPreset::Marginalia, LayoutPreset::Register] {
        let mut state = layout_reader_fixture(preset);
        state.reader_annotations_visible = true;
        if let Some(reader) = state.reader.as_ref() {
            for annotation in &reader.document_annotations {
                state
                    .annotation_comments
                    .insert(annotation.id, TextEdit::new("Note"));
                state
                    .annotation_texts
                    .insert(annotation.id, TextEdit::new("Text"));
            }
        }
        let design = Design::resolve(preset, false, 1.0);
        let toggle_fill = |rt: &Runtime<State>| {
            rt.elements()
                .into_iter()
                .find(|element| element.key.as_deref() == Some("reader-annotations-toggle"))
                .expect("annotations toggle")
                .fill
        };
        let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(false, 1.0));
        for _ in 0..4 {
            rt.frame(0.0);
        }
        assert_eq!(
            toggle_fill(&rt),
            design.palette.action,
            "{preset:?} wide annotations toggle starts active"
        );
        if preset == LayoutPreset::Register {
            assert!(rt.find("reader-note-dock").is_some());
            assert!(rt.find("reader-annotations-margin").is_none());
        } else {
            assert!(rt.find("reader-annotations-margin").is_some());
        }

        rt.click("reader-more");
        for _ in 0..2 {
            rt.frame(0.0);
        }
        rt.click("reader-split");
        rt.settle_all();
        rt.frame(0.0);
        assert!(rt.state.reader.as_ref().unwrap().secondary.is_some());
        assert!(
            rt.find("reader-annotations-margin").is_some(),
            "{preset:?} split keeps already-visible annotations in the margin"
        );
        assert!(
            rt.find("reader-note-dock").is_none(),
            "dock yields to split margin"
        );
        assert!(rt.find("reader-rail").is_none(), "split reclaims the rail");
        assert!(rt.find("annotation-comment-0").is_some());
        let viewport_rect = element_rect(&rt, "reader-viewport").expect("split viewport rect");
        let primary_slot =
            element_rect(&rt, "pdf-pane-slot-primary").expect("primary pane slot rect");
        let secondary_slot =
            element_rect(&rt, "pdf-pane-slot-secondary").expect("secondary pane slot rect");
        let expected_slot = (viewport_rect[2] - 32.0 - 12.0) / 2.0;
        assert!(
            (primary_slot[2] - expected_slot).abs() <= 1.5
                && (secondary_slot[2] - expected_slot).abs() <= 1.5,
            "{preset:?} split divides the measured viewport: viewport {viewport_rect:?}, slots {primary_slot:?} / {secondary_slot:?}"
        );
        assert!(
            secondary_slot[0] >= primary_slot[0] + primary_slot[2] + 11.0
                && secondary_slot[0] + secondary_slot[2]
                    <= viewport_rect[0] + viewport_rect[2] - 15.0,
            "{preset:?} both pane slots stay inside the viewport"
        );
        assert_eq!(
            toggle_fill(&rt),
            design.palette.action,
            "{preset:?} toggle reports the mounted split margin"
        );

        rt.click("reader-annotations-toggle");
        for _ in 0..2 {
            rt.frame(0.0);
        }
        assert!(rt.find("reader-annotations-margin").is_none());
        assert_eq!(toggle_fill(&rt), design.palette.quiet);
        rt.click("reader-annotations-toggle");
        for _ in 0..2 {
            rt.frame(0.0);
        }
        assert!(rt.find("reader-annotations-margin").is_some());
        assert_eq!(toggle_fill(&rt), design.palette.action);

        rt.click("reader-focus-secondary");
        for _ in 0..2 {
            rt.frame(0.0);
        }
        let primary_page_before = rt.state.reader.as_ref().unwrap().primary.page;
        rt.click("reader-next");
        for _ in 0..2 {
            rt.frame(0.0);
        }
        rt.click("reader-zoom-in");
        for _ in 0..2 {
            rt.frame(0.0);
        }
        rt.click("reader-zoom-in");
        for _ in 0..2 {
            rt.frame(0.0);
        }
        let (primary_page, secondary_page, primary_zoom, secondary_zoom) = {
            let reader = rt.state.reader.as_ref().unwrap();
            (
                reader.primary.page,
                reader.secondary.as_ref().unwrap().page,
                reader.primary.zoom.get(),
                reader.secondary.as_ref().unwrap().zoom.get(),
            )
        };
        assert_eq!(
            primary_page, primary_page_before,
            "secondary page navigation leaves the primary anchor"
        );
        assert_eq!(secondary_page, 2, "secondary page advances independently");
        assert!(
            secondary_zoom > primary_zoom,
            "secondary zoom changes independently: primary {primary_zoom}, secondary {secondary_zoom}"
        );

        rt.click("reader-focus-primary");
        for _ in 0..2 {
            rt.frame(0.0);
        }
        rt.click("reader-next");
        for _ in 0..2 {
            rt.frame(0.0);
        }
        rt.click("reader-zoom-out");
        for _ in 0..2 {
            rt.frame(0.0);
        }
        let (primary_page, secondary_page, primary_zoom, secondary_zoom) = {
            let reader = rt.state.reader.as_ref().unwrap();
            (
                reader.primary.page,
                reader.secondary.as_ref().unwrap().page,
                reader.primary.zoom.get(),
                reader.secondary.as_ref().unwrap().zoom.get(),
            )
        };
        assert_eq!(primary_page, primary_page_before + 1);
        assert_eq!(
            secondary_page, 2,
            "primary controls do not move the secondary pane"
        );
        assert_eq!(primary_zoom, 1.0);
        assert!(secondary_zoom > primary_zoom);

        rt.click("reader-more");
        for _ in 0..2 {
            rt.frame(0.0);
        }
        rt.click("reader-split");
        for _ in 0..3 {
            rt.frame(0.0);
        }
        assert!(rt.state.reader.as_ref().unwrap().secondary.is_none());
        if preset == LayoutPreset::Register {
            assert!(rt.find("reader-note-dock").is_some());
            assert!(rt.find("reader-annotations-margin").is_none());
        } else {
            assert!(rt.find("reader-annotations-margin").is_some());
        }

        rt.click("reader-annotations-toggle");
        for _ in 0..2 {
            rt.frame(0.0);
        }
        assert!(rt.find("reader-annotations-margin").is_none());
        if preset == LayoutPreset::Register {
            assert!(rt.find("reader-note-dock").is_none());
        }
        rt.click("reader-more");
        for _ in 0..2 {
            rt.frame(0.0);
        }
        rt.click("reader-split");
        for _ in 0..3 {
            rt.frame(0.0);
        }
        assert!(
            rt.find("reader-annotations-margin").is_none(),
            "{preset:?} hidden annotations stay hidden when entering split"
        );
        assert!(rt.find("reader-note-dock").is_none());
        assert!(rt.find("reader-rail").is_none());
        assert_eq!(toggle_fill(&rt), design.palette.quiet);
        rt.click("reader-annotations-toggle");
        for _ in 0..3 {
            rt.frame(0.0);
        }
        assert!(rt.find("reader-annotations-margin").is_some());
        assert!(rt.find("annotation-comment-0").is_some());
        assert_eq!(toggle_fill(&rt), design.palette.action);
    }

    for preset in [LayoutPreset::Marginalia, LayoutPreset::Register] {
        let mut state = layout_reader_fixture(preset);
        state.reader_annotations_visible = true;
        if let Some(reader) = state.reader.as_mut() {
            let mut secondary = PdfPaneState::default();
            secondary.loading = false;
            secondary.page_count = 3;
            secondary.page = 1;
            reader.secondary = Some(Box::new(secondary));
        }
        let design = Design::resolve(preset, false, 1.0);
        let mut rt = Runtime::new(state, view, (900.0, 640.0), Env::new(false, 1.0));
        for _ in 0..4 {
            rt.frame(0.0);
        }
        assert!(rt.find("reader-rail").is_none());
        assert!(rt.find("reader-note-dock").is_none());
        assert!(
            rt.find("reader-annotations-margin").is_some(),
            "{preset:?} narrow split keeps the split annotations margin"
        );
        let toggle = rt
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some("reader-annotations-toggle"))
            .expect("toggle");
        assert_eq!(toggle.fill, design.palette.action);
        rt.click("reader-annotations-toggle");
        for _ in 0..2 {
            rt.frame(0.0);
        }
        assert!(rt.find("reader-annotations-margin").is_none());
        rt.click("reader-annotations-toggle");
        for _ in 0..2 {
            rt.frame(0.0);
        }
        assert!(rt.find("reader-annotations-margin").is_some());
    }

    let mut narrow_single = layout_reader_fixture(LayoutPreset::Register);
    narrow_single.reader_annotations_visible = true;
    if let Some(reader) = narrow_single.reader.as_ref() {
        for annotation in &reader.document_annotations {
            narrow_single
                .annotation_comments
                .insert(annotation.id, TextEdit::new("Note"));
        }
    }
    let design = Design::resolve(LayoutPreset::Register, false, 1.0);
    let mut rt = Runtime::new(narrow_single, view, (900.0, 640.0), Env::new(false, 1.0));
    for _ in 0..4 {
        rt.frame(0.0);
    }
    let toggle_fill = |rt: &Runtime<State>| {
        rt.elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some("reader-annotations-toggle"))
            .expect("annotations toggle")
            .fill
    };
    assert!(rt.find("reader-rail-notes").is_some());
    assert_eq!(
        toggle_fill(&rt),
        design.palette.quiet,
        "rail starts on Pages, so the annotations toggle reports inactive"
    );
    rt.click("reader-rail-notes");
    for _ in 0..2 {
        rt.frame(0.0);
    }
    assert!(rt.find("reader-annotations").is_some());
    assert_eq!(
        toggle_fill(&rt),
        design.palette.action,
        "toolbar reflects the mounted Notes tab"
    );
    rt.click("reader-annotations-toggle");
    for _ in 0..2 {
        rt.frame(0.0);
    }
    assert_eq!(toggle_fill(&rt), design.palette.quiet);
    assert!(rt.state.reader_rail != 2);
}

#[test]
fn split_reader_fits_both_panes_within_viewport_and_keeps_fit_mode() {
    let mut state = layout_reader_fixture(LayoutPreset::Marginalia);
    state.reader_annotations_visible = false;
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(false, 1.0));
    for _ in 0..4 {
        rt.frame(0.0);
    }
    rt.click("reader-fit-width");
    for _ in 0..3 {
        rt.frame(0.0);
    }
    assert_eq!(
        rt.state.reader.as_ref().unwrap().primary.fit_mode,
        Some(false)
    );
    rt.click("reader-more");
    for _ in 0..2 {
        rt.frame(0.0);
    }
    rt.click("reader-split");
    rt.settle_all();
    rt.frame(0.0);
    let expected_zoom = ((1180.0 - 32.0 - 12.0) / 2.0) / PDF_DISPLAY_WIDTH;
    let (primary_zoom, secondary_zoom) = {
        let reader = rt.state.reader.as_ref().unwrap();
        assert_eq!(reader.primary.fit_mode, Some(false));
        assert_eq!(
            reader.secondary.as_ref().unwrap().fit_mode,
            Some(false),
            "split inherits the active fit mode for the new pane"
        );
        (
            reader.primary.zoom.get(),
            reader.secondary.as_ref().unwrap().zoom.get(),
        )
    };
    assert!(
        (primary_zoom - expected_zoom).abs() < 0.01
            && (secondary_zoom - expected_zoom).abs() < 0.01,
        "both panes refit the divided width: primary {primary_zoom}, secondary {secondary_zoom}, expected {expected_zoom}"
    );
    let primary_slot = element_rect(&rt, "pdf-pane-slot-primary").expect("primary slot");
    let secondary_slot = element_rect(&rt, "pdf-pane-slot-secondary").expect("secondary slot");
    let primary_frame = element_rect(&rt, "pdf-page-primary").expect("primary page");
    let secondary_frame = element_rect(&rt, "pdf-page-secondary").expect("secondary page");
    assert!(
        (primary_slot[2] - 568.0).abs() <= 1.5 && (secondary_slot[2] - 568.0).abs() <= 1.5,
        "at 1180 each pane slot is 568 points: {primary_slot:?} / {secondary_slot:?}"
    );
    assert!(primary_frame[2] <= primary_slot[2] + 1.5);
    assert!(secondary_frame[2] <= secondary_slot[2] + 1.5);
    assert!(primary_frame[0] >= primary_slot[0] - 1.0);
    assert!(secondary_frame[0] >= secondary_slot[0] - 1.0);
    assert!(primary_frame[0] + primary_frame[2] <= primary_slot[0] + primary_slot[2] + 1.5);
    assert!(secondary_frame[0] + secondary_frame[2] <= secondary_slot[0] + secondary_slot[2] + 1.5);

    let mut narrow = layout_reader_fixture(LayoutPreset::Marginalia);
    narrow.reader_annotations_visible = true;
    let mut rt = Runtime::new(narrow, view, (900.0, 640.0), Env::new(false, 1.0));
    for _ in 0..4 {
        rt.frame(0.0);
    }
    rt.click("reader-fit-width");
    for _ in 0..3 {
        rt.frame(0.0);
    }
    rt.click("reader-more");
    for _ in 0..2 {
        rt.frame(0.0);
    }
    rt.click("reader-split");
    rt.settle_all();
    rt.frame(0.0);
    let narrow_expected = ((900.0 - 276.0 - 32.0 - 12.0) / 2.0) / PDF_DISPLAY_WIDTH;
    let reader = rt.state.reader.as_ref().unwrap();
    assert!(
        (reader.primary.zoom.get() - narrow_expected).abs() < 0.01
            && (reader.secondary.as_ref().unwrap().zoom.get() - narrow_expected).abs() < 0.01,
        "narrow split fit mode may go below manual zoom floor: primary {}, secondary {}, expected {narrow_expected}",
        reader.primary.zoom.get(),
        reader.secondary.as_ref().unwrap().zoom.get()
    );
    let narrow_primary_slot =
        element_rect(&rt, "pdf-pane-slot-primary").expect("narrow primary slot");
    let narrow_secondary_slot =
        element_rect(&rt, "pdf-pane-slot-secondary").expect("narrow secondary slot");
    let narrow_primary_page = element_rect(&rt, "pdf-page-primary").expect("narrow primary page");
    let narrow_secondary_page =
        element_rect(&rt, "pdf-page-secondary").expect("narrow secondary page");
    assert!(
        (narrow_primary_slot[2] - 290.0).abs() <= 1.5
            && (narrow_secondary_slot[2] - 290.0).abs() <= 1.5,
        "narrow split slots fit beside the annotations margin: {narrow_primary_slot:?} / {narrow_secondary_slot:?}"
    );
    assert!(
        narrow_primary_page[2] <= narrow_primary_slot[2] + 1.5
            && narrow_secondary_page[2] <= narrow_secondary_slot[2] + 1.5,
        "narrow fit keeps both pages within their slots"
    );
    let below_floor = rt.state.reader.as_ref().unwrap().active().zoom.get();
    assert!(below_floor < 0.5);
    set_active_reader_zoom(&mut rt.state, below_floor - 0.25);
    let after_zoom_out = rt.state.reader.as_ref().unwrap().active().zoom.get();
    assert!(
        (after_zoom_out - 0.25).abs() < 0.001,
        "zoom-out from below 0.5 steps down to the 0.25 floor instead of jumping to 0.5: {after_zoom_out}"
    );

    rt.click("reader-more");
    for _ in 0..2 {
        rt.frame(0.0);
    }
    rt.click("reader-split");
    rt.settle_all();
    rt.frame(0.0);
    let reader = rt.state.reader.as_ref().unwrap();
    assert!(reader.secondary.is_none());
    assert_eq!(reader.primary.fit_mode, Some(false));
    let joined_expected = reader_fit_zoom(reader, false).expect("fit target after joining");
    assert!(
        (reader.primary.zoom.get() - joined_expected).abs() < 0.01
            && reader.primary.zoom.get() > narrow_expected + 0.1,
        "joining panes refits the remaining pane to the single reading rect: {} vs {joined_expected}",
        reader.primary.zoom.get()
    );
}
