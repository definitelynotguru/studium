// Module extracted from main.rs during modularization.
use super::*;
use crate::library::*;

pub(crate) fn library_view(s: &State, cx: &mut Cx<State>) -> El {
    let dark = effective_dark(s, cx);
    let t = tok::theme(dark);
    let accent = tok::accent(0, dark);
    let query = s.filter.text.trim().to_lowercase();
    let collection_items = s
        .selected_collection
        .and_then(|index| s.collections.get(index))
        .map(|collection| &collection.item_ids);
    let builder_query = advanced_builder_query(s);
    let advanced_query = builder_query.as_ref().or(s
        .selected_saved_search
        .and_then(|index| s.saved_searches.get(index))
        .map(|search| &search.query));
    let special_items = match s.special_view {
        Some(LibrarySpecialView::Unfiled) => Some(unfiled_item_ids(&s.items, &s.collections)),
        Some(LibrarySpecialView::Duplicates) => Some(duplicate_item_ids(&s.items)),
        _ => None,
    };
    let rows_for_tags = |required_tags: &BTreeSet<String>| {
        if s.special_view == Some(LibrarySpecialView::Trash) {
            trash_rows(
                &s.items,
                &s.child_links,
                &query,
                &s.expanded_items,
                &s.note_texts,
            )
        } else {
            library_rows_ordered(
                &s.items,
                &s.child_links,
                special_items.as_ref().or(collection_items),
                &query,
                &s.expanded_items,
                advanced_query,
                required_tags,
                &s.note_texts,
                Some((s.sort_column, s.sort_ascending)),
            )
        }
    };
    let unfiltered_rows = rows_for_tags(&BTreeSet::new());
    let visible_rows = if s.selected_tags.is_empty() {
        unfiltered_rows.clone()
    } else {
        rows_for_tags(&s.selected_tags)
    };

    let search = text_input(&s.filter, type_::BODY)
        .key("search")
        .label(tr("Search library"))
        .placeholder(tr("Search title, creators, or tags"), t.text_secondary)
        .single_line()
        .color(t.text)
        .grow(1.0)
        .min_w(120.0)
        .max_w(320.0)
        .h(32.0)
        .px(10.0)
        .radius(radius::SM)
        .fill(t.card)
        .border(1.0, t.card_border)
        .focus_border(accent)
        .on_edit(|s: &mut State| {
            s.selected = 0;
            &mut s.filter
        });

    let identifier_input = text_input(&s.identifier_input, type_::BODY)
        .key("identifier-input")
        .label(tr("Lookup item by identifier"))
        .placeholder("DOI/PMID/arXiv/URL", t.text_secondary)
        .single_line()
        .color(t.text)
        .w(120.0)
        .h(32.0)
        .px(8.0)
        .radius(radius::SM)
        .fill(t.card)
        .border(1.0, t.card_border)
        .focus_border(accent)
        .on_edit(|s: &mut State| &mut s.identifier_input)
        .on_submit(|s: &mut State, _| request_identifier_lookup(s));

    let identifier_button = row()
        .key("identifier-lookup")
        .role("button")
        .label(tr("Look up identifier"))
        .h(32.0)
        .px(8.0)
        .center()
        .radius(radius::SM)
        .fill(t.control_off)
        .child(text(tr("Lookup")).font(type_::LABEL).color(t.text))
        .on_press(|s: &mut State| request_identifier_lookup(s));

    let advanced_button = row()
        .key("advanced-search-toggle")
        .role("button")
        .label(tr("Toggle advanced search"))
        .h(32.0)
        .px(10.0)
        .center()
        .radius(radius::SM)
        .fill(if s.advanced_builder_open {
            accent.alpha(0.22)
        } else {
            t.control_off
        })
        .child(text(tr("Advanced")).font(type_::LABEL).color(t.text))
        .on_press(|s: &mut State| toggle_advanced_builder(s));

    let export_button = row()
        .key("export-library")
        .role("button")
        .label(tr("Export library"))
        .h(32.0)
        .px(10.0)
        .center()
        .radius(radius::SM)
        .fill(t.control_off)
        .child(text(tr("Export")).font(type_::LABEL).color(t.text))
        .on_press(|_s: &mut State, tx: &mut Tx| request_library_export(tx));

    let import_pdf_button = row()
        .key("import-pdf")
        .role("button")
        .label(tr("Import PDF files"))
        .h(32.0)
        .px(10.0)
        .center()
        .radius(radius::SM)
        .fill(t.control_off)
        .child(text(tr("Import PDFs")).font(type_::LABEL).color(t.text))
        .on_press(|_s: &mut State, tx: &mut Tx| request_pdf_picker(tx));

    let new_item_button = row()
        .key("new-item")
        .role("button")
        .label(tr("New item"))
        .h(32.0)
        .px(10.0)
        .center()
        .radius(radius::SM)
        .fill(t.control_off)
        .child(text(tr("New item")).font(type_::LABEL).color(t.text))
        .on_press(|s: &mut State| create_library_item(s));

    let new_note_button = row()
        .key("new-child-note")
        .role("button")
        .label(tr("New child note"))
        .h(32.0)
        .px(10.0)
        .center()
        .radius(radius::SM)
        .fill(t.control_off)
        .child(text(tr("New note")).font(type_::LABEL).color(t.text))
        .on_press(|s: &mut State| create_child_note_for_selected(s));

    let trash_button = if s.special_view == Some(LibrarySpecialView::Trash) {
        row()
            .key("restore-selected")
            .role("button")
            .label(tr("Restore selected item from trash"))
            .h(32.0)
            .px(10.0)
            .center()
            .radius(radius::SM)
            .fill(t.control_off)
            .child(text(tr("Restore")).font(type_::LABEL).color(t.text))
            .on_press(|s: &mut State| restore_selected_item(s))
    } else {
        row()
            .key("trash-selected")
            .role("button")
            .label(tr("Move selected item to trash"))
            .h(32.0)
            .px(10.0)
            .center()
            .radius(radius::SM)
            .fill(t.control_off)
            .child(text(tr("Trash")).font(type_::LABEL).color(t.text))
            .on_press(|s: &mut State| trash_selected_item(s))
    };

    let purge_button = row()
        .key("purge-selected")
        .role("button")
        .label(tr("Permanently delete selected item"))
        .h(32.0)
        .px(10.0)
        .center()
        .radius(radius::SM)
        .fill(Color::srgb(0x7f1d1d))
        .child(text(tr("Delete")).font(type_::LABEL).color(Color::WHITE))
        .on_press(|s: &mut State| delete_selected_item_permanently(s));

    let read_button = row()
        .key("read-selected")
        .role("button")
        .label(tr("Read selected PDF"))
        .h(32.0)
        .px(12.0)
        .center()
        .radius(radius::SM)
        .fill(accent)
        .hover(accent.alpha(0.85))
        .child(text(tr("Read")).font(type_::LABEL).color(Color::WHITE))
        .on_press(open_selected_reader);

    let mut toolbar = row()
        .key("toolbar")
        .w_full()
        .h(52.0)
        .px(10.0)
        .gap(8.0)
        .center_y()
        .fill(t.card)
        .scroll_xy()
        .child(
            text("Studium")
                .role("heading")
                .level(1)
                .font(type_::TITLE)
                .color(t.text),
        )
        .child(search)
        .child(identifier_input)
        .child(identifier_button)
        .child(advanced_button)
        .child(export_button)
        .child(import_pdf_button)
        .child(new_item_button)
        .child(new_note_button)
        .child(trash_button)
        .child(read_button);
    if s.special_view == Some(LibrarySpecialView::Trash) {
        let empty_trash_button = row()
            .key("empty-trash")
            .role("button")
            .label(tr("Empty trash"))
            .h(32.0)
            .px(10.0)
            .center()
            .radius(radius::SM)
            .fill(if s.empty_trash_armed {
                Color::srgb(0x7f1d1d)
            } else {
                t.control_off
            })
            .child(
                text(if s.empty_trash_armed {
                    "Confirm?"
                } else {
                    "Empty Trash"
                })
                .font(type_::LABEL)
                .color(if s.empty_trash_armed {
                    Color::WHITE
                } else {
                    t.text
                }),
            )
            .on_press(|s: &mut State| empty_trash(s));
        toolbar = toolbar.child(purge_button).child(empty_trash_button);
    }

    let mut collections = col()
        .key("collections")
        .w(220.0)
        .h_full()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .py(10.0)
        .px(8.0)
        .gap(2.0)
        .fill(t.bg)
        .border(1.0, t.separator);
    collections = collections
        .child(
            text(tr("Library"))
                .font(type_::LABEL)
                .color(t.text_secondary)
                .px(8.0)
                .py(6.0),
        )
        .child(
            row()
                .key("collection-all")
                .w_full()
                .h(30.0)
                .px(8.0)
                .radius(radius::SM)
                .center_y()
                .fill(
                    if s.selected_workspace.is_none()
                        && s.selected_collection.is_none()
                        && s.special_view.is_none()
                    {
                        accent.alpha(0.18)
                    } else {
                        Color::TRANSPARENT
                    },
                )
                .on_press(|s: &mut State| {
                    s.selected_workspace = None;
                    s.selected_collection = None;
                    s.selected_saved_search = None;
                    s.special_view = None;
                })
                .child(
                    text(tr("My Library"))
                        .font(type_::BODY)
                        .color(t.text)
                        .grow(1.0),
                )
                .child(
                    text(visible_rows.len().to_string())
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                ),
        )
        .child(
            row()
                .key("collection-unfiled")
                .role("button")
                .label(tr("Unfiled items"))
                .w_full()
                .h(30.0)
                .px(8.0)
                .radius(radius::SM)
                .center_y()
                .fill(if s.special_view == Some(LibrarySpecialView::Unfiled) {
                    accent.alpha(0.18)
                } else {
                    Color::TRANSPARENT
                })
                .on_press(|s: &mut State| {
                    s.special_view = Some(LibrarySpecialView::Unfiled);
                    s.selected_feed = None;
                    s.selected_workspace = None;
                    s.selected_collection = None;
                    s.selected_saved_search = None;
                    s.selected = 0;
                })
                .child(
                    text(tr("Unfiled Items"))
                        .font(type_::BODY)
                        .color(t.text)
                        .grow(1.0),
                )
                .child(
                    text(unfiled_item_ids(&s.items, &s.collections).len().to_string())
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                ),
        )
        .child(
            row()
                .key("collection-duplicates")
                .role("button")
                .label(tr("Duplicate items"))
                .w_full()
                .h(30.0)
                .px(8.0)
                .radius(radius::SM)
                .center_y()
                .fill(if s.special_view == Some(LibrarySpecialView::Duplicates) {
                    accent.alpha(0.18)
                } else {
                    Color::TRANSPARENT
                })
                .on_press(|s: &mut State| {
                    s.special_view = Some(LibrarySpecialView::Duplicates);
                    s.selected_feed = None;
                    s.selected_workspace = None;
                    s.selected_collection = None;
                    s.selected_saved_search = None;
                    s.selected = 0;
                })
                .child(
                    text(tr("Duplicate Items"))
                        .font(type_::BODY)
                        .color(t.text)
                        .grow(1.0),
                )
                .child(
                    text(duplicate_item_ids(&s.items).len().to_string())
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                ),
        )
        .child(
            row()
                .key("collection-trash")
                .role("button")
                .label(tr("Trash"))
                .w_full()
                .h(30.0)
                .px(8.0)
                .radius(radius::SM)
                .center_y()
                .fill(if s.special_view == Some(LibrarySpecialView::Trash) {
                    accent.alpha(0.18)
                } else {
                    Color::TRANSPARENT
                })
                .on_press(|s: &mut State| {
                    s.special_view = Some(LibrarySpecialView::Trash);
                    s.selected_feed = None;
                    s.selected_workspace = None;
                    s.selected_collection = None;
                    s.selected_saved_search = None;
                    s.selected = 0;
                })
                .child(text(tr("Trash")).font(type_::BODY).color(t.text).grow(1.0))
                .child(
                    text(
                        s.items
                            .iter()
                            .filter(|item| item.deleted)
                            .count()
                            .to_string(),
                    )
                    .font(type_::LABEL)
                    .color(t.text_secondary),
                ),
        )
        .child(
            text(tr("Collections"))
                .font(type_::LABEL)
                .color(t.text_secondary)
                .px(8.0)
                .py(6.0),
        )
        .child(
            row()
                .key("collection-create-row")
                .w_full()
                .h(30.0)
                .px(4.0)
                .gap(4.0)
                .center_y()
                .child(
                    text_input(&s.collection_name, type_::BODY)
                        .key("collection-new-name")
                        .label(tr("New collection"))
                        .placeholder(tr("New collection"), t.text_secondary)
                        .color(t.text)
                        .w(150.0)
                        .h(26.0)
                        .px(6.0)
                        .radius(radius::SM)
                        .fill(t.card)
                        .border(1.0, t.card_border)
                        .single_line()
                        .on_edit(|s: &mut State| &mut s.collection_name)
                        .on_submit(|s: &mut State, _| create_collection_from_editor(s)),
                )
                .child(
                    row()
                        .key("collection-create")
                        .role("button")
                        .label(tr("Create collection"))
                        .h(24.0)
                        .px(6.0)
                        .center()
                        .radius(radius::SM)
                        .fill(t.control_off)
                        .child(text(tr("New")).font(type_::LABEL).color(t.text))
                        .on_press(|s: &mut State| create_collection_from_editor(s)),
                ),
        )
        .child(
            row()
                .key("collection-manage-row")
                .w_full()
                .h(28.0)
                .px(4.0)
                .gap(4.0)
                .center_y()
                .child(
                    row()
                        .key("collection-rename")
                        .role("button")
                        .label(tr("Rename selected collection"))
                        .h(24.0)
                        .px(7.0)
                        .center()
                        .radius(radius::SM)
                        .fill(t.control_off)
                        .child(text(tr("Rename")).font(type_::LABEL).color(t.text))
                        .on_press(|s: &mut State| rename_selected_collection(s)),
                )
                .child(
                    row()
                        .key("collection-delete")
                        .role("button")
                        .label(tr("Delete selected collection"))
                        .h(24.0)
                        .px(7.0)
                        .center()
                        .radius(radius::SM)
                        .fill(t.control_off)
                        .child(text(tr("Delete")).font(type_::LABEL).color(t.text))
                        .on_press(|s: &mut State| delete_selected_collection(s)),
                ),
        );
    for (collection_index, collection) in s.collections.iter().enumerate() {
        let selected = s.selected_collection == Some(collection_index);
        let mut depth = 0usize;
        let mut parent = collection.parent_id;
        while let Some(parent_id) = parent {
            depth += 1;
            parent = s
                .collections
                .iter()
                .find(|candidate| candidate.id == parent_id)
                .and_then(|candidate| candidate.parent_id);
            if depth > 16 {
                break;
            }
        }
        collections = collections.child(
            row()
                .key(format!("collection-{collection_index}"))
                .role("button")
                .label(collection.name.clone())
                .w_full()
                .h(28.0)
                .px((8.0 + depth as f32 * 14.0).min(72.0))
                .radius(radius::SM)
                .center_y()
                .fill(if selected {
                    accent.alpha(0.18)
                } else {
                    Color::TRANSPARENT
                })
                .on_press(move |s: &mut State| {
                    s.selected_collection = Some(collection_index);
                    s.selected_feed = None;
                    s.selected_saved_search = None;
                    s.selected_workspace = None;
                    s.special_view = None;
                    s.selected = 0;
                })
                .on_secondary_press(move |s: &mut State, press, _| {
                    s.selected_collection = Some(collection_index);
                    s.selected_feed = None;
                    s.selected_saved_search = None;
                    s.selected_workspace = None;
                    s.special_view = None;
                    s.collection_menu = Some(CollectionContextMenu {
                        collection_index,
                        x: press.x,
                        y: press.y,
                    });
                    s.context_menu = None;
                })
                .drag_payload(collection.id)
                .accepts_payload(|_: &State, payload| {
                    payload.is::<ItemId>() || payload.is::<CollectionId>()
                })
                .on_payload_drop(move |s: &mut State, payload, _point, _| {
                    if let Some(item_id) = payload.downcast_ref::<ItemId>() {
                        drop_item_on_collection(s, *item_id, collection_index);
                    } else if let Some(dragged) = payload.downcast_ref::<CollectionId>() {
                        drop_collection_on_collection(s, *dragged, collection_index);
                    }
                })
                .child(
                    text(collection.name.clone())
                        .font(type_::BODY)
                        .color(if selected { t.text } else { t.text_secondary })
                        .grow(1.0)
                        .truncate(),
                )
                .child(
                    text(collection.item_ids.len().to_string())
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                ),
        );
    }
    collections = collections
        .child(
            text(tr("Saved searches"))
                .font(type_::LABEL)
                .color(t.text_secondary)
                .px(8.0)
                .py(6.0),
        )
        .child(
            row()
                .key("saved-search-create-row")
                .w_full()
                .h(30.0)
                .px(4.0)
                .gap(4.0)
                .center_y()
                .child(
                    text_input(&s.saved_search_name, type_::BODY)
                        .key("saved-search-new-name")
                        .label(tr("Saved search name"))
                        .placeholder(tr("Search name"), t.text_secondary)
                        .color(t.text)
                        .w(146.0)
                        .h(26.0)
                        .px(6.0)
                        .radius(radius::SM)
                        .fill(t.card)
                        .border(1.0, t.card_border)
                        .single_line()
                        .on_edit(|s: &mut State| &mut s.saved_search_name)
                        .on_submit(|s: &mut State, _| save_current_filter_as_search(s)),
                )
                .child(
                    row()
                        .key("saved-search-save")
                        .role("button")
                        .label(tr("Save current quick search"))
                        .h(24.0)
                        .px(6.0)
                        .center()
                        .radius(radius::SM)
                        .fill(t.control_off)
                        .child(text(tr("Save")).font(type_::LABEL).color(t.text))
                        .on_press(|s: &mut State| save_current_filter_as_search(s)),
                ),
        );
    for (search_index, search) in s.saved_searches.iter().enumerate() {
        let selected = s.selected_saved_search == Some(search_index);
        collections = collections.child(
            row()
                .key(format!("saved-search-{search_index}"))
                .role("button")
                .label(search.name.clone())
                .w_full()
                .h(28.0)
                .px(8.0)
                .radius(radius::SM)
                .center_y()
                .fill(if selected {
                    accent.alpha(0.18)
                } else {
                    Color::TRANSPARENT
                })
                .on_press(move |s: &mut State| {
                    s.selected_saved_search = Some(search_index);
                    s.selected_feed = None;
                    if let Some(search) = s.saved_searches.get(search_index) {
                        s.advanced_join_any = search.query.join == SearchJoinMode::Any;
                        s.advanced_clauses = search
                            .query
                            .clauses
                            .iter()
                            .map(|clause| AdvancedClauseEditor {
                                field: clause.field,
                                operator: clause.operator,
                                value: TextEdit::new(clause.value.clone()),
                            })
                            .collect();
                        if s.advanced_clauses.is_empty() {
                            s.advanced_clauses.push(AdvancedClauseEditor::default());
                        }
                    }
                    s.advanced_builder_open = false;
                    s.selected_collection = None;
                    s.selected_workspace = None;
                    s.special_view = None;
                    s.selected = 0;
                })
                .child(
                    text(search.name.clone())
                        .font(type_::BODY)
                        .color(if selected { t.text } else { t.text_secondary })
                        .grow(1.0)
                        .truncate(),
                )
                .child(
                    text(search.query.clauses.len().to_string())
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                ),
        );
    }
    collections = collections.child(
        row()
            .key("saved-search-manage-row")
            .w_full()
            .h(26.0)
            .px(4.0)
            .center_y()
            .child(
                row()
                    .key("saved-search-delete")
                    .role("button")
                    .label(tr("Delete selected saved search"))
                    .h(23.0)
                    .px(7.0)
                    .center()
                    .radius(radius::SM)
                    .fill(t.control_off)
                    .child(text(tr("Delete search")).font(type_::LABEL).color(t.text))
                    .on_press(|s: &mut State| delete_selected_saved_search(s)),
            ),
    );
    collections = collections
        .child(
            text(tr("Feeds"))
                .font(type_::LABEL)
                .color(t.text_secondary)
                .px(8.0)
                .py(6.0),
        )
        .child(
            row()
                .key("feed-subscribe-row")
                .w_full()
                .h(30.0)
                .px(4.0)
                .gap(4.0)
                .center_y()
                .child(
                    text_input(&s.feed_url_input, type_::BODY)
                        .key("feed-url-input")
                        .label(tr("Feed URL"))
                        .placeholder(tr("Feed URL"), t.text_secondary)
                        .color(t.text)
                        .w(150.0)
                        .h(26.0)
                        .px(6.0)
                        .radius(radius::SM)
                        .fill(t.card)
                        .border(1.0, t.card_border)
                        .single_line()
                        .on_edit(|s: &mut State| &mut s.feed_url_input)
                        .on_submit(|s: &mut State, _| subscribe_to_feed(s)),
                )
                .child(
                    row()
                        .key("feed-subscribe")
                        .role("button")
                        .label(tr("Subscribe to feed"))
                        .h(24.0)
                        .px(6.0)
                        .center()
                        .radius(radius::SM)
                        .fill(t.control_off)
                        .child(text(tr("Add")).font(type_::LABEL).color(t.text))
                        .on_press(|s: &mut State| subscribe_to_feed(s)),
                ),
        );
    for (feed_index, feed) in s.feeds.iter().enumerate() {
        let selected = s.selected_feed == Some(feed_index);
        let unread = s.feed_entries.iter().filter(|entry| !entry.read).count();
        let unread = if selected {
            unread
        } else {
            s.feed_unread_counts.get(&feed.id).copied().unwrap_or(0)
        };
        collections = collections.child(
            row()
                .key(format!("feed-{feed_index}"))
                .role("button")
                .label(feed.title.clone())
                .w_full()
                .h(28.0)
                .px(8.0)
                .radius(radius::SM)
                .center_y()
                .fill(if selected {
                    accent.alpha(0.18)
                } else {
                    Color::TRANSPARENT
                })
                .on_press(move |s: &mut State| select_feed(s, feed_index))
                .on_secondary_press(move |s: &mut State, _, _| refresh_feed(s, feed_index))
                .child(
                    text(feed.title.clone())
                        .font(type_::BODY)
                        .color(if selected { t.text } else { t.text_secondary })
                        .grow(1.0)
                        .truncate(),
                )
                .child(
                    text(if unread > 0 {
                        unread.to_string()
                    } else {
                        String::new()
                    })
                    .font(type_::LABEL)
                    .color(t.text_secondary),
                )
                .child(
                    text("x")
                        .font(type_::LABEL)
                        .color(t.text_secondary)
                        .key(format!("feed-delete-{feed_index}"))
                        .role("button")
                        .label(format!("Unsubscribe from {}", feed.title))
                        .on_press(move |s: &mut State| unsubscribe_feed(s, feed_index)),
                ),
        );
    }
    let mut plugin_sections_col = col().key("plugin-sections").w_full().px(4.0).gap(3.0);
    for (plugin_index, manifest) in s.plugins.iter().enumerate() {
        if !manifest.hooks.iter().any(|hook| hook == "section") {
            continue;
        }
        plugin_sections_col = plugin_sections_col.child(
            row()
                .key(format!("plugin-section-header-{plugin_index}"))
                .w_full()
                .h(24.0)
                .center_y()
                .child(
                    text(manifest.name.clone())
                        .font(type_::LABEL)
                        .color(t.text_secondary)
                        .grow(1.0)
                        .truncate(),
                )
                .child(
                    row()
                        .key(format!("plugin-section-refresh-{plugin_index}"))
                        .role("button")
                        .label(format!("Refresh {} section", manifest.name))
                        .w(56.0)
                        .h(20.0)
                        .center()
                        .radius(radius::SM)
                        .fill(t.control_off)
                        .on_press(move |s: &mut State| refresh_plugin_section(s, plugin_index))
                        .child(text(tr("Refresh")).font(type_::LABEL).color(t.text)),
                ),
        );
        if let Some(rows) = s.plugin_section_rows.get(&plugin_index) {
            for (row_index, (title, detail)) in rows.iter().enumerate() {
                plugin_sections_col = plugin_sections_col.child(
                    col()
                        .key(format!("plugin-section-row-{plugin_index}-{row_index}"))
                        .w_full()
                        .px(4.0)
                        .child(
                            text(title.clone())
                                .font(type_::BODY)
                                .color(t.text)
                                .truncate(),
                        )
                        .child(
                            text(detail.clone())
                                .font(type_::LABEL)
                                .color(t.text_secondary)
                                .truncate(),
                        ),
                );
            }
        }
    }

    let mut conflict_col = col().key("sync-conflicts").w_full().px(4.0).gap(3.0);
    for (conflict_index, (object_id, title)) in s.sync_conflict_rows.iter().enumerate() {
        let keep_id = object_id.clone();
        let remote_id = object_id.clone();
        conflict_col = conflict_col.child(
            row()
                .key(format!("sync-conflict-{conflict_index}"))
                .w_full()
                .h(26.0)
                .gap(3.0)
                .center_y()
                .child(
                    text(format!("Conflict: {title}"))
                        .font(type_::LABEL)
                        .color(Color::srgb(0x7f1d1d))
                        .grow(1.0)
                        .truncate(),
                )
                .child(
                    row()
                        .key(format!("sync-conflict-remote-{conflict_index}"))
                        .role("button")
                        .label(format!("Use remote version of {title}"))
                        .w(58.0)
                        .h_full()
                        .center()
                        .radius(radius::SM)
                        .fill(t.control_off)
                        .on_press(move |s: &mut State| {
                            resolve_sync_conflict(s, remote_id.clone(), true)
                        })
                        .child(text(tr("Remote")).font(type_::LABEL).color(t.text)),
                )
                .child(
                    row()
                        .key(format!("sync-conflict-local-{conflict_index}"))
                        .role("button")
                        .label(format!("Keep local version of {title}"))
                        .w(52.0)
                        .h_full()
                        .center()
                        .radius(radius::SM)
                        .fill(t.control_off)
                        .on_press(move |s: &mut State| {
                            resolve_sync_conflict(s, keep_id.clone(), false)
                        })
                        .child(text(tr("Local")).font(type_::LABEL).color(t.text)),
                ),
        );
    }

    collections = collections
        .child(
            text(tr("Sync"))
                .font(type_::LABEL)
                .color(t.text_secondary)
                .px(8.0)
                .py(6.0),
        )
        .child(
            col()
                .key("sync-settings")
                .w_full()
                .px(4.0)
                .gap(4.0)
                .child(
                    text_input(&s.sync_server_input, type_::BODY)
                        .key("sync-server-input")
                        .label(tr("Sync server"))
                        .placeholder(tr("Server URL"), t.text_secondary)
                        .color(t.text)
                        .w_full()
                        .h(24.0)
                        .px(6.0)
                        .radius(radius::SM)
                        .fill(t.card)
                        .border(1.0, t.card_border)
                        .single_line()
                        .on_edit(|s: &mut State| &mut s.sync_server_input),
                )
                .child(
                    text_input(&s.sync_user_input, type_::BODY)
                        .key("sync-user-input")
                        .label(tr("Sync user id"))
                        .placeholder(tr("User id"), t.text_secondary)
                        .color(t.text)
                        .w_full()
                        .h(24.0)
                        .px(6.0)
                        .radius(radius::SM)
                        .fill(t.card)
                        .border(1.0, t.card_border)
                        .single_line()
                        .on_edit(|s: &mut State| &mut s.sync_user_input),
                )
                .child(
                    text_input(&s.sync_key_input, type_::BODY)
                        .key("sync-key-input")
                        .label(tr("Sync API key"))
                        .placeholder(tr("API key"), t.text_secondary)
                        .color(t.text)
                        .w_full()
                        .h(24.0)
                        .px(6.0)
                        .radius(radius::SM)
                        .fill(t.card)
                        .border(1.0, t.card_border)
                        .single_line()
                        .on_edit(|s: &mut State| &mut s.sync_key_input),
                )
                .child(
                    row()
                        .key("sync-run")
                        .role("button")
                        .label(tr("Synchronize library"))
                        .h(26.0)
                        .w_full()
                        .center()
                        .radius(radius::SM)
                        .fill(t.control_off)
                        .child(
                            text(if s.syncing {
                                tr("Syncing…")
                            } else {
                                tr("Sync now")
                            })
                            .font(type_::LABEL)
                            .color(t.text),
                        )
                        .on_press(|s: &mut State| request_sync(s)),
                )
                .child(conflict_col),
        )
        .child(plugin_sections_col);
    collections = collections
        .child(
            text(tr("Workspaces"))
                .font(type_::LABEL)
                .color(t.text_secondary)
                .px(8.0)
                .py(6.0),
        )
        .child(
            row()
                .key("workspace-create-row")
                .w_full()
                .h(30.0)
                .px(4.0)
                .gap(4.0)
                .center_y()
                .child(
                    text_input(&s.workspace_name, type_::BODY)
                        .key("workspace-new-name")
                        .label(tr("New workspace"))
                        .placeholder(tr("New workspace"), t.text_secondary)
                        .color(t.text)
                        .w(150.0)
                        .h(26.0)
                        .px(6.0)
                        .radius(radius::SM)
                        .fill(t.card)
                        .border(1.0, t.card_border)
                        .single_line()
                        .on_edit(|s: &mut State| &mut s.workspace_name)
                        .on_submit(|s: &mut State, _| create_workspace_from_editor(s)),
                )
                .child(
                    row()
                        .key("workspace-create")
                        .role("button")
                        .label(tr("Create workspace"))
                        .h(24.0)
                        .px(6.0)
                        .center()
                        .radius(radius::SM)
                        .fill(t.control_off)
                        .child(text(tr("New")).font(type_::LABEL).color(t.text))
                        .on_press(|s: &mut State| create_workspace_from_editor(s)),
                ),
        );
    for (workspace_index, workspace) in s.workspaces.iter().enumerate() {
        let selected = s.selected_workspace == Some(workspace_index);
        collections = collections.child(
            row()
                .key(format!("workspace-{workspace_index}"))
                .role("button")
                .label(workspace.name.clone())
                .w_full()
                .h(30.0)
                .px(8.0)
                .radius(radius::SM)
                .center_y()
                .fill(if selected {
                    accent.alpha(0.18)
                } else {
                    Color::TRANSPARENT
                })
                .on_press(move |s: &mut State| {
                    if s.selected_workspace != Some(workspace_index) {
                        s.workspace_question = TextEdit::default();
                        s.workspace_hypothesis = TextEdit::default();
                    }
                    s.selected_workspace = Some(workspace_index);
                    s.selected_feed = None;
                    s.selected_collection = None;
                    s.special_view = None;
                })
                .child(
                    text(workspace.name.clone())
                        .font(type_::BODY)
                        .color(if selected { t.text } else { t.text_secondary })
                        .grow(1.0)
                        .truncate(),
                )
                .child(
                    text(workspace.reading_queue.len().to_string())
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                ),
        );
    }

    let mut tag_counts: BTreeMap<String, usize> = BTreeMap::new();
    for row in &unfiltered_rows {
        let Some(item) = s.items.get(row.item_index) else {
            continue;
        };
        if item.deleted
            || matches!(
                item.kind,
                ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
            )
        {
            continue;
        }
        for tag in &item.tags {
            *tag_counts.entry(tag.clone()).or_default() += 1;
        }
    }
    collections = collections.child(
        row()
            .key("tag-selector-header")
            .w_full()
            .h(28.0)
            .px(8.0)
            .center_y()
            .child(
                text(tr("Tags"))
                    .font(type_::LABEL)
                    .color(t.text_secondary)
                    .grow(1.0),
            )
            .child(
                row()
                    .key("tag-filter-clear")
                    .role("button")
                    .label(tr("Clear selected tag filters"))
                    .h(22.0)
                    .px(6.0)
                    .center()
                    .radius(radius::SM)
                    .fill(if s.selected_tags.is_empty() {
                        Color::TRANSPARENT
                    } else {
                        t.control_off
                    })
                    .child(text(tr("Clear")).font(type_::LABEL).color(t.text_secondary))
                    .on_press(|s: &mut State| {
                        s.selected_tags.clear();
                        s.selected = 0;
                    }),
            ),
    );
    for (tag_index, (tag, count)) in tag_counts.iter().enumerate() {
        let selected = s.selected_tags.contains(tag);
        let tag_value = tag.clone();
        let color_tag = tag.clone();
        let menu_tag = tag.clone();
        let assigned = s.tag_colors.get(tag).cloned();
        if s.tag_renaming.as_ref().is_some_and(|(old, _)| old == tag) {
            collections = collections.child(
                row()
                    .key(format!("tag-rename-row-{tag_index}"))
                    .w_full()
                    .h(30.0)
                    .px(4.0)
                    .gap(4.0)
                    .center_y()
                    .child(
                        text_input(
                            &s.tag_renaming
                                .as_ref()
                                .map(|(_, editor)| editor.clone())
                                .unwrap_or_default(),
                            type_::BODY,
                        )
                        .key("tag-rename-input")
                        .label(tr("Rename tag"))
                        .color(t.text)
                        .w(140.0)
                        .h(24.0)
                        .px(6.0)
                        .radius(radius::SM)
                        .fill(t.card)
                        .border(1.0, t.card_border)
                        .single_line()
                        .on_edit(|s: &mut State| {
                            &mut s.tag_renaming.as_mut().expect("rename editor active").1
                        })
                        .on_submit(|s: &mut State, _| commit_tag_rename(s)),
                    )
                    .child(
                        row()
                            .key(format!("tag-rename-cancel-{tag_index}"))
                            .role("button")
                            .label(tr("Cancel tag rename"))
                            .h(22.0)
                            .px(6.0)
                            .center()
                            .radius(radius::SM)
                            .fill(t.control_off)
                            .child(text("×").font(type_::LABEL).color(t.text))
                            .on_press(|s: &mut State| {
                                s.tag_renaming = None;
                            }),
                    ),
            );
            continue;
        }
        let mut tag_row = row()
            .key(format!("tag-filter-{tag_index}"))
            .role("button")
            .label(format!("Filter by tag {tag}"))
            .w_full()
            .h(26.0)
            .px(8.0)
            .radius(radius::SM)
            .center_y()
            .fill(if selected {
                accent.alpha(0.18)
            } else {
                Color::TRANSPARENT
            })
            .on_press(move |s: &mut State| {
                if !s.selected_tags.remove(&tag_value) {
                    s.selected_tags.insert(tag_value.clone());
                }
                s.selected = 0;
            })
            .on_secondary_press(move |s: &mut State, press, _| {
                s.tag_menu = Some(TagMenu {
                    tag: menu_tag.clone(),
                    x: press.x,
                    y: press.y,
                });
            });
        if let Some(hex) = &assigned {
            let dot_color = parse_hex_color(hex).unwrap_or(t.text_secondary);
            tag_row = tag_row.child(
                el().key(format!("tag-color-dot-{tag_index}"))
                    .w(8.0)
                    .h(8.0)
                    .radius(4.0)
                    .fill(dot_color)
                    .mr(5.0),
            );
        }
        collections = collections.child(
            tag_row
                .child(
                    text(tag.clone())
                        .font(type_::BODY)
                        .color(if selected { t.text } else { t.text_secondary })
                        .grow(1.0)
                        .truncate(),
                )
                .child(
                    row()
                        .key(format!("tag-color-{tag_index}"))
                        .role("button")
                        .label(format!("Cycle color for tag {tag}"))
                        .w(18.0)
                        .h(18.0)
                        .center()
                        .radius(radius::SM)
                        .fill(if assigned.is_some() {
                            parse_hex_color(assigned.as_deref().unwrap_or(""))
                                .map(|color| color.alpha(0.35))
                                .unwrap_or(Color::TRANSPARENT)
                        } else {
                            Color::TRANSPARENT
                        })
                        .on_press(move |s: &mut State| cycle_tag_color(s, &color_tag))
                        .child(
                            text("●").font(type_::LABEL).color(
                                assigned
                                    .as_deref()
                                    .and_then(|hex| parse_hex_color(hex))
                                    .unwrap_or(t.text_secondary),
                            ),
                        ),
                )
                .child(
                    text(count.to_string())
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                ),
        );
    }

    let mut header = row()
        .key("item-header")
        .w_full()
        .h(28.0)
        .px(12.0)
        .gap(10.0)
        .center_y()
        .fill(t.card)
        .on_secondary_press(|s: &mut State, _, _| {
            s.column_picker_open = !s.column_picker_open;
        });
    for column in visible_column_order(s) {
        let (key, label, width) = match column {
            LibrarySortColumn::Title => ("sort-title", tr("Title"), None),
            LibrarySortColumn::Creator => ("sort-creator", tr("Creator"), Some(180.0)),
            LibrarySortColumn::Date => ("sort-date", tr("Date"), Some(72.0)),
            LibrarySortColumn::Publication => ("sort-publication", tr("Publication"), Some(160.0)),
            LibrarySortColumn::Doi => ("sort-doi", "DOI", Some(120.0)),
            LibrarySortColumn::Url => ("sort-url", "URL", Some(150.0)),
            LibrarySortColumn::Added => ("sort-added", "Added", Some(96.0)),
            LibrarySortColumn::Modified => ("sort-modified", "Modified", Some(96.0)),
        };
        header = header.child(item_sort_button(
            key,
            label,
            column,
            s.sort_column,
            s.sort_ascending,
            t.text_secondary,
            width,
        ));
    }

    let row_count = visible_rows.len();
    let shared_rows = Arc::new(visible_rows);
    let key_rows = Arc::clone(&shared_rows);
    let build_rows = Arc::clone(&shared_rows);
    let mut rows = col().key("items").w_full().growth(GrowthSpec::default());
    if row_count > 0 {
        rows = rows.virtual_rows(
            row_count,
            30.0,
            move |_: &State, row_index| format!("item-{}", key_rows[row_index].item_index).into(),
            move |s: &State, row_index| {
                library_row_view(s, build_rows[row_index].clone(), row_index, t, accent)
            },
        );
    }
    if shared_rows.is_empty() {
        rows = rows.child(
            el().key("empty-items").w_full().h(160.0).center().child(
                text(tr("No items match this view"))
                    .font(type_::BODY)
                    .color(t.text_secondary),
            ),
        );
    }
    let mut center = col()
        .key("item-table")
        .grow(1.0)
        .shrink()
        .h_full()
        .fill(t.bg);
    if s.advanced_builder_open {
        center = center.child(advanced_search_panel(
            s,
            t.text,
            t.text_secondary,
            t.card,
            t.card_border,
            accent,
        ));
    }
    if let Some(feed_index) = s.selected_feed {
        center = center.child(feed_entries_pane(s, feed_index, t, accent));
    } else {
        let rubber = s.rubber_band;
        let scroll_live = s.library_scroll_offset.clone();
        let mut scroll_col = col()
            .key("items-scroll")
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .on_scroll_offset(move |pos: rune::ScrollPos| {
                scroll_live.set(pos.offset[1]);
            })
            .on_drag(move |s: &mut State, drag, _| {
                if s.reader.is_some() || s.ebook.is_some() {
                    return;
                }
                match drag.phase {
                    Phase::Down => {
                        s.rubber_band = Some([drag.x, drag.y, drag.x, drag.y]);
                    }
                    Phase::Move => {
                        if let Some(band) = s.rubber_band.as_mut() {
                            band[2] = drag.x;
                            band[3] = drag.y;
                        }
                        if let Some(band) = s.rubber_band {
                            let ids = rubber_band_item_ids(s, band[1], band[3]);
                            if !ids.is_empty() {
                                s.selection = ids;
                            }
                        }
                    }
                    Phase::Up => {
                        if let Some(band) = s.rubber_band.take() {
                            if !drag.cancelled() {
                                let ids = rubber_band_item_ids(s, band[1], band[3]);
                                s.selection = ids.clone();
                                let count = ids.len();
                                if count > 1 {
                                    s.status = format!("Selected {count} items");
                                }
                            }
                        }
                    }
                }
            })
            .grow(1.0)
            .min_h(0.0)
            .child(rows);
        if let Some([x0, y0, x1, y1]) = rubber {
            let left = x0.min(x1);
            let top = y0.min(y1);
            let width = (x0 - x1).abs().max(1.0);
            let height = (y0 - y1).abs().max(1.0);
            scroll_col = scroll_col.child(
                el().key("rubber-band")
                    .absolute(left, top)
                    .size(width, height)
                    .fill(accent.alpha(0.18))
                    .border(1.0, accent.alpha(0.6)),
            );
        }
        center = center.child(header).child(scroll_col);
    }

    let detail = if s.selected_feed.is_some() {
        feed_entry_detail_pane(s, t, accent)
    } else if let Some(workspace_index) = s.selected_workspace {
        workspace_pane(
            workspace_index,
            s,
            t.text,
            t.text_secondary,
            t.card,
            t.card_border,
        )
    } else {
        detail_pane(s, t.text, t.text_secondary, t.card, t.card_border, accent)
    };
    let content = row()
        .key("library-content")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(
            collections
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .min_h(0.0),
        )
        .child(center)
        .child(detail);

    let status = row()
        .key("status")
        .w_full()
        .h(26.0)
        .px(12.0)
        .center_y()
        .fill(t.card)
        .child(
            text(s.status.clone())
                .font(type_::LABEL)
                .color(t.text_secondary),
        );

    col()
        .key("library-root")
        .w_full()
        .h_full()
        .fill(t.bg)
        .accepts_drag(|_: &State, paths| {
            paths.iter().any(|path| {
                path.extension()
                    .and_then(|extension| extension.to_str())
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
            })
        })
        .on_drop_files(|s: &mut State, paths, _| {
            let paths = paths
                .iter()
                .filter(|path| {
                    path.extension()
                        .and_then(|extension| extension.to_str())
                        .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
                })
                .cloned()
                .collect::<Vec<_>>();
            request_pdf_imports(s, paths);
        })
        .child(toolbar)
        .child(content)
        .child(status)
        .child(item_context_menu_overlay(s, dark))
        .child(collection_context_menu_overlay(s, dark))
        .child(tag_context_menu_overlay(s, dark))
        .child(column_picker_overlay(s, dark))
}

pub(crate) fn pdf_search_ranges(text: &str, query: &str) -> Vec<Range<usize>> {
    let query = query
        .chars()
        .flat_map(char::to_lowercase)
        .collect::<Vec<_>>();
    if query.is_empty() || text.is_empty() {
        return Vec::new();
    }
    let mut expanded = Vec::new();
    for (start, ch) in text.char_indices() {
        let end = start + ch.len_utf8();
        for lower in ch.to_lowercase() {
            expanded.push((start, lower, end));
        }
    }
    let mut ranges = Vec::new();
    for index in 0..expanded.len() {
        if expanded[index].1 != query[0] {
            continue;
        }
        let mut matched = true;
        for offset in 1..query.len() {
            if expanded.get(index + offset).map(|entry| entry.1) != Some(query[offset]) {
                matched = false;
                break;
            }
        }
        if matched {
            let start = expanded[index].0;
            let end = expanded[index + query.len() - 1].2;
            if ranges
                .last()
                .is_none_or(|last: &Range<usize>| start >= last.end)
            {
                ranges.push(start..end);
            }
        }
    }
    ranges
}

pub(crate) fn search_highlight_color() -> Color {
    Color::srgba(0xff8a003d)
}

pub(crate) fn reader_pane_viewport(reader: &ReaderState, viewport: [f32; 2]) -> (f32, f32) {
    let padding = 36.0f32;
    let mut sidebars = 0.0f32;
    let mut panels = 1usize + usize::from(reader.secondary.is_some());
    if reader.active().page_count > 1 {
        sidebars += 112.0;
        panels += 1;
    }
    if !reader.outline.is_empty() {
        sidebars += 190.0;
        panels += 1;
    }
    if !reader.document_annotations.is_empty() {
        sidebars += 240.0;
        panels += 1;
    }
    let gaps = 16.0 * panels.saturating_sub(1) as f32;
    let pane_count = 1.0 + f32::from(reader.secondary.is_some() as u8);
    let width = (viewport[0] - padding - sidebars - gaps) / pane_count;
    let height = viewport[1] - padding;
    (width.max(50.0), height.max(50.0))
}

pub(crate) fn reader_fit_zoom(reader: &ReaderState, fit_page: bool) -> Option<f32> {
    let viewport = reader.viewport_size.get();
    if viewport[0] < 1.0 || viewport[1] < 1.0 {
        return None;
    }
    let (pane_width, pane_height) = reader_pane_viewport(reader, viewport);
    let split = reader.secondary.is_some();
    let base_width = if split { 510.0 } else { PDF_DISPLAY_WIDTH };
    let active = reader.active();
    if fit_page {
        let base_height = base_width * active.page_height / active.page_width.max(1.0);
        Some(pane_height / base_height.max(1.0))
    } else {
        Some(pane_width / base_width)
    }
}

pub(crate) fn apply_reader_fit(s: &mut State, fit_page: bool) {
    let Some(zoom) = s
        .reader
        .as_ref()
        .and_then(|reader| reader_fit_zoom(reader, fit_page))
    else {
        s.status = "Open a document before fitting the view".to_owned();
        return;
    };
    set_active_reader_zoom(s, zoom);
    if let Some(reader) = s.reader.as_mut() {
        reader.active_mut().fit_mode = Some(fit_page);
    }
    persist_reader_view_state(s);
}

