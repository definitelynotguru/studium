// Module extracted from main.rs during modularization.
use super::*;
use crate::library::*;
use crate::notes::*;

pub(crate) fn detail_pane(
    state: &State,
    text_color: Color,
    secondary: Color,
    card: Color,
    border: Color,
    accent: Color,
) -> El {
    let item = state.items.get(state.selected);
    let graph_nodes = &state.graph_nodes;
    let attachments = &state.selected_attachments;
    let notes = &state.selected_notes;
    let mut pane = col()
        .key("details")
        .w(300.0)
        .h_full()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .padding(14.0)
        .gap(10.0)
        .fill(card)
        .border(1.0, border)
        .child(
            text(tr("Item details"))
                .role("heading")
                .level(2)
                .font(type_::TITLE)
                .color(text_color),
        );
    let retracted = item
        .and_then(|item| item.fields.get("retracted"))
        .is_some_and(|value| value.as_text() == "true");
    if retracted {
        pane = pane.child(
            row()
                .key("retraction-warning")
                .w_full()
                .px(8.0)
                .py(6.0)
                .radius(radius::SM)
                .fill(Color::srgb(0x7f1d1d).alpha(0.14))
                .child(
                    text(tr("Warning: this work has been retracted"))
                        .font(type_::LABEL)
                        .color(Color::srgb(0x7f1d1d)),
                ),
        );
    }
    let Some(item) = item else {
        return pane.child(
            text(tr("Select an item to inspect its metadata."))
                .font(type_::BODY)
                .color(secondary),
        );
    };
    if item.kind == ItemKind::Note && state.note_editor.note_item_id == Some(item.id) {
        pane = pane
            .child(note_input(
                "title",
                "Note title",
                &state.note_editor.title,
                false,
                text_color,
                secondary,
                border,
            ))
            .child(note_format_toolbar(
                state, text_color, secondary, border, accent,
            ))
            .child(note_link_editor_row(
                state, text_color, secondary, border, accent,
            ))
            .child(note_input(
                "body",
                "Note",
                &state.note_editor.body,
                true,
                text_color,
                secondary,
                border,
            ));
    }
    if matches!(
        item.kind,
        ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
    ) {
        pane = pane.child(
            text(format!("Type: {}", humanize_kind(&item.kind)))
                .font(type_::BODY)
                .color(secondary),
        );
    } else {
        pane = pane.child(item_type_section(
            state.type_picker_open,
            item,
            text_color,
            secondary,
            border,
            accent,
        ));
    }
    if state.special_view == Some(LibrarySpecialView::Duplicates)
        && !duplicate_partners(&state.items, item.id).is_empty()
    {
        if let Some(review) =
            duplicate_review_section(state, item, text_color, secondary, border, accent)
        {
            pane = pane.child(review);
        }
        let merge_count = duplicate_group_indices(&state.items, item.id).len();
        pane = pane.child(
            row()
                .key("merge-duplicate")
                .role("button")
                .label(format!("Merge {merge_count} duplicate items"))
                .w_full()
                .h(30.0)
                .center()
                .radius(radius::SM)
                .fill(accent.alpha(0.18))
                .border(1.0, accent)
                .on_press(|s: &mut State| merge_selected_duplicate(s))
                .child(
                    text(format!("Merge {merge_count} items"))
                        .font(type_::LABEL)
                        .color(text_color),
                ),
        );
    }
    pane = pane.child(
        row()
            .key("detail-citation-actions")
            .w_full()
            .gap(6.0)
            .child(
                row()
                    .key("copy-citation")
                    .role("button")
                    .label(tr("Copy citation"))
                    .h(28.0)
                    .px(8.0)
                    .center()
                    .radius(radius::SM)
                    .fill(secondary.alpha(0.14))
                    .on_press(|s: &mut State, tx: &mut Tx| copy_selected_citation(s, tx, false))
                    .child(
                        text(tr("Copy citation"))
                            .font(type_::LABEL)
                            .color(text_color),
                    ),
            )
            .child(
                row()
                    .key("copy-bibliography")
                    .role("button")
                    .label(tr("Copy bibliography entry"))
                    .h(28.0)
                    .px(8.0)
                    .center()
                    .radius(radius::SM)
                    .fill(secondary.alpha(0.14))
                    .on_press(|s: &mut State, tx: &mut Tx| copy_selected_citation(s, tx, true))
                    .child(
                        text(tr("Copy bibliography"))
                            .font(type_::LABEL)
                            .color(text_color),
                    ),
            ),
    );
    if let Some(collection_index) = state.selected_collection {
        if let Some(collection) = state.collections.get(collection_index) {
            if let Some(target_item_id) = selected_collection_target_item(state) {
                let member = collection.item_ids.contains(&target_item_id);
                pane = pane.child(
                    row()
                        .key("collection-membership-toggle")
                        .role("button")
                        .label(if member {
                            "Remove from selected collection"
                        } else {
                            "Add to selected collection"
                        })
                        .h(28.0)
                        .px(9.0)
                        .center()
                        .radius(radius::SM)
                        .fill(secondary.alpha(0.14))
                        .on_press(|s: &mut State| toggle_selected_collection_membership(s))
                        .child(
                            text(if member {
                                format!("Remove from {}", collection.name)
                            } else {
                                format!("Add to {}", collection.name)
                            })
                            .font(type_::LABEL)
                            .color(text_color)
                            .truncate(),
                        ),
                );
            }
        }
    }
    if item.kind != ItemKind::Note {
        pane = pane
            .child(metadata_input(
                "title",
                tr("Title"),
                &state.metadata.title,
                false,
                text_color,
                secondary,
                border,
            ))
            .child(metadata_input(
                "date",
                tr("Date"),
                &state.metadata.date,
                false,
                text_color,
                secondary,
                border,
            ))
            .child(metadata_input(
                "publicationTitle",
                tr("Publication"),
                &state.metadata.publication,
                false,
                text_color,
                secondary,
                border,
            ))
            .child(metadata_input(
                "DOI",
                "DOI",
                &state.metadata.doi,
                false,
                text_color,
                secondary,
                border,
            ))
            .child(metadata_input(
                "abstractNote",
                tr("Abstract"),
                &state.metadata.abstract_note,
                true,
                text_color,
                secondary,
                border,
            ));
    }
    let discovering = state.enriching_item == Some(item.id);
    pane = pane
        .child(
            row()
                .key("detail-discover")
                .role("button")
                .label(tr("Discover related research"))
                .h(30.0)
                .px(10.0)
                .center()
                .radius(radius::SM)
                .fill(accent.alpha(if discovering { 0.34 } else { 0.18 }))
                .on_press(|s: &mut State| request_item_enrichment(s))
                .child(
                    text(if discovering {
                        tr("Discovering…")
                    } else {
                        tr("Discover related")
                    })
                    .font(type_::LABEL)
                    .color(text_color),
                ),
        )
        .child(graph_map(&item.title(), graph_nodes, text_color, secondary))
        .child(graph_relationship_panel(
            state, item.id, text_color, secondary, border,
        ))
        .child(discovery_candidates_panel(
            state, text_color, secondary, border,
        ));
    let mut related = col()
        .key("detail-related")
        .w_full()
        .gap(5.0)
        .child(text(tr("Related")).font(type_::LABEL).color(secondary))
        .child(
            row()
                .key("related-input-row")
                .w_full()
                .gap(4.0)
                .center_y()
                .child(
                    text_input(&state.related_item_input, type_::BODY)
                        .key("related-item-input")
                        .label(tr("Related item title"))
                        .placeholder("Related item title", secondary)
                        .single_line()
                        .color(text_color)
                        .w(168.0)
                        .h(26.0)
                        .px(6.0)
                        .radius(radius::SM)
                        .fill(Color::TRANSPARENT)
                        .border(1.0, border)
                        .on_edit(|s: &mut State| &mut s.related_item_input)
                        .on_submit(|s: &mut State, _| add_related_item_from_editor(s)),
                )
                .child(
                    row()
                        .key("related-item-add")
                        .role("button")
                        .label(tr("Add related item"))
                        .h(25.0)
                        .px(7.0)
                        .center()
                        .radius(radius::SM)
                        .fill(secondary.alpha(0.14))
                        .on_press(|s: &mut State| add_related_item_from_editor(s))
                        .child(text(tr("Add")).font(type_::LABEL).color(text_color)),
                ),
        );
    let related_query = state.related_item_input.text.trim().to_lowercase();
    if !related_query.is_empty() {
        if let Some(source) = state.items.get(state.selected).map(|item| item.id) {
            let mut matches = state
                .items
                .iter()
                .filter(|item| {
                    item.id != source
                        && !item.deleted
                        && !state.related_items.contains(&item.id)
                        && !matches!(
                            item.kind,
                            ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
                        )
                        && item.title().to_lowercase().contains(&related_query)
                })
                .take(5)
                .collect::<Vec<_>>();
            matches.sort_by_key(|item| item.title().to_lowercase());
            for (suggestion_index, item) in matches.into_iter().enumerate() {
                let target = item.id;
                related = related.child(
                    row()
                        .key(format!("related-suggestion-{suggestion_index}"))
                        .role("button")
                        .label(format!("Relate to {}", item.title()))
                        .w_full()
                        .h(22.0)
                        .px(6.0)
                        .center_y()
                        .radius(radius::SM)
                        .fill(secondary.alpha(0.08))
                        .child(
                            text(item.title())
                                .font(type_::LABEL)
                                .color(text_color)
                                .grow(1.0)
                                .truncate(),
                        )
                        .on_press(move |s: &mut State| {
                            add_related_edge(s, source, target);
                        }),
                );
            }
        }
    }
    if state.related_items.is_empty() {
        related = related.child(
            text(tr("No user-related items"))
                .font(type_::LABEL)
                .color(secondary),
        );
    }
    for (index, related_id) in state.related_items.iter().enumerate() {
        let Some(related_item) = state.items.iter().find(|item| item.id == *related_id) else {
            continue;
        };
        let related_id = *related_id;
        related = related.child(
            row()
                .key(format!("related-item-{index}"))
                .w_full()
                .h(26.0)
                .center_y()
                .gap(5.0)
                .child(
                    row()
                        .key(format!("related-item-open-{index}"))
                        .role("button")
                        .label(tr("Open related item"))
                        .grow(1.0)
                        .center_y()
                        .on_press(move |s: &mut State| select_item_by_id(s, related_id))
                        .child(
                            text(related_item.title())
                                .font(type_::LABEL)
                                .color(text_color)
                                .truncate(),
                        ),
                )
                .child(
                    row()
                        .key(format!("related-item-remove-{index}"))
                        .role("button")
                        .label(tr("Remove related item"))
                        .h(22.0)
                        .px(6.0)
                        .center()
                        .radius(radius::SM)
                        .fill(secondary.alpha(0.14))
                        .on_press(move |s: &mut State| remove_related_item(s, related_id))
                        .child(text(tr("Remove")).font(type_::LABEL).color(secondary)),
                ),
        );
    }
    pane = pane.child(related);
    if !attachments.is_empty() {
        let mut section = col()
            .key("detail-attachments")
            .w_full()
            .gap(4.0)
            .child(text(tr("Attachments")).font(type_::LABEL).color(secondary));
        for (index, attachment) in attachments.iter().enumerate() {
            let open_value = attachment.clone();
            let reveal_value = attachment.clone();
            let is_web =
                attachment.path.starts_with("http://") || attachment.path.starts_with("https://");
            let file_missing = !is_web && !std::path::Path::new(&attachment.path).exists();
            let mut attachment_row = row()
                .key(format!("detail-attachment-{index}"))
                .w_full()
                .h(28.0)
                .px(4.0)
                .center_y()
                .gap(5.0)
                .radius(radius::SM)
                .fill(Color::TRANSPARENT)
                .border(1.0, border)
                .child(
                    row()
                        .key(format!("detail-attachment-open-{index}"))
                        .role("button")
                        .label(format!("Open attachment {}", attachment.title))
                        .grow(1.0)
                        .h_full()
                        .px(3.0)
                        .center_y()
                        .gap(6.0)
                        .radius(radius::SM)
                        .on_press(move |s: &mut State, tx: &mut Tx| {
                            open_attachment_row(s, tx, open_value.clone())
                        })
                        .child({
                            let (hex, letter) = attachment_badge(&attachment.content_type, is_web);
                            let color = parse_hex_color(hex).unwrap_or(secondary);
                            row()
                                .key(format!("detail-attachment-badge-{index}"))
                                .w(16.0)
                                .h(16.0)
                                .center()
                                .radius(radius::SM)
                                .fill(color.alpha(0.85))
                                .child(text(letter).font(type_::LABEL).color(Color::WHITE))
                        })
                        .child(
                            text(attachment.title.clone())
                                .font(type_::LABEL)
                                .color(text_color)
                                .grow(1.0)
                                .truncate(),
                        )
                        .child(
                            text(if file_missing {
                                "Missing"
                            } else if attachment.content_type == "application/pdf" {
                                "Open"
                            } else if is_web {
                                "Link"
                            } else {
                                "File"
                            })
                            .font(type_::LABEL)
                            .color(if file_missing {
                                Color::srgb(0x7f1d1d)
                            } else {
                                secondary
                            }),
                        ),
                );
            if is_web {
                let snapshot_value = attachment.clone();
                attachment_row = attachment_row.child(
                    row()
                        .key(format!("detail-attachment-snapshot-{index}"))
                        .role("button")
                        .label(format!("Save snapshot of {}", attachment.title))
                        .h(20.0)
                        .px(5.0)
                        .center()
                        .radius(radius::SM)
                        .fill(secondary.alpha(0.10))
                        .child(text(tr("Snap")).font(type_::LABEL).color(secondary))
                        .on_press(move |s: &mut State| snapshot_web_attachment(s, &snapshot_value)),
                );
            }
            if file_missing {
                let relink_id = attachment.item_id;
                let relink_path = attachment.path.clone();
                attachment_row = attachment_row.child(
                    row()
                        .key(format!("detail-attachment-relink-{index}"))
                        .role("button")
                        .label(format!("Relink attachment {}", attachment.title))
                        .w(52.0)
                        .h_full()
                        .center()
                        .radius(radius::SM)
                        .fill(Color::srgb(0x7f1d1d).alpha(0.12))
                        .on_press(move |s: &mut State, _tx: &mut Tx| {
                            relink_attachment(s, relink_id, relink_path.clone())
                        })
                        .child(
                            text(tr("Relink"))
                                .font(type_::LABEL)
                                .color(Color::srgb(0x7f1d1d)),
                        ),
                );
            }
            if !is_web {
                attachment_row = attachment_row.child(
                    row()
                        .key(format!("detail-attachment-reveal-{index}"))
                        .role("button")
                        .label(format!("Reveal attachment {}", attachment.title))
                        .w(52.0)
                        .h_full()
                        .center()
                        .radius(radius::SM)
                        .fill(secondary.alpha(0.10))
                        .on_press(move |s: &mut State, tx: &mut Tx| {
                            reveal_attachment_row(s, tx, &reveal_value)
                        })
                        .child(text(tr("Reveal")).font(type_::LABEL).color(secondary)),
                );
            }
            section = section.child(attachment_row);
        }
        pane = pane.child(section);
    }
    if !notes.is_empty() {
        let mut section = col()
            .key("detail-notes")
            .w_full()
            .gap(4.0)
            .child(text(tr("Notes")).font(type_::LABEL).color(secondary));
        for (index, note) in notes.iter().enumerate() {
            let note_item_id = note.item_id;
            let preview = note.plain_text.chars().take(72).collect::<String>();
            section = section.child(
                row()
                    .key(format!("detail-note-{index}"))
                    .role("button")
                    .label(format!("Open note {}", note.title))
                    .w_full()
                    .min_h(30.0)
                    .px(6.0)
                    .py(4.0)
                    .center_y()
                    .gap(6.0)
                    .radius(radius::SM)
                    .fill(Color::TRANSPARENT)
                    .border(1.0, border)
                    .on_press(move |s: &mut State| select_item_by_id(s, note_item_id))
                    .child(
                        col()
                            .key(format!("detail-note-text-{index}"))
                            .grow(1.0)
                            .gap(1.0)
                            .child(
                                text(note.title.clone())
                                    .font(type_::LABEL)
                                    .color(text_color)
                                    .truncate(),
                            )
                            .child(text(preview).font(type_::LABEL).color(secondary).truncate()),
                    )
                    .child(
                        col()
                            .key(format!("detail-note-order-{index}"))
                            .gap(1.0)
                            .child(
                                row()
                                    .key(format!("detail-note-up-{index}"))
                                    .role("button")
                                    .label(format!("Move note {} up", note.title))
                                    .w(18.0)
                                    .h(12.0)
                                    .center()
                                    .radius(2.0)
                                    .fill(secondary.alpha(0.10))
                                    .on_press(move |s: &mut State| {
                                        move_detail_note(s, note_item_id, -1)
                                    })
                                    .child(text("↑").font(type_::LABEL).color(secondary)),
                            )
                            .child(
                                row()
                                    .key(format!("detail-note-down-{index}"))
                                    .role("button")
                                    .label(format!("Move note {} down", note.title))
                                    .w(18.0)
                                    .h(12.0)
                                    .center()
                                    .radius(2.0)
                                    .fill(secondary.alpha(0.10))
                                    .on_press(move |s: &mut State| {
                                        move_detail_note(s, note_item_id, 1)
                                    })
                                    .child(text("↓").font(type_::LABEL).color(secondary)),
                            ),
                    )
                    .child(text(tr("Open")).font(type_::LABEL).color(secondary)),
            );
        }
        pane = pane.child(section);
    }
    pane = pane.child(creator_editor_section(state, text_color, secondary, border));
    for (key, value) in &item.fields {
        if matches!(
            key.as_str(),
            "title" | "date" | "publicationTitle" | "DOI" | "abstractNote"
        ) || key.starts_with('_')
        {
            continue;
        }
        pane = pane.child(detail_section(key, value.as_text(), text_color, secondary));
    }
    pane = pane.child(tag_editor_section(
        state, item, text_color, secondary, border,
    ));
    if let Some(backlinks) = backlinks_section(state, item, text_color, secondary, border) {
        pane = pane.child(backlinks);
    }
    pane
}

pub(crate) fn note_format_button(
    key: &'static str,
    label: &'static str,
    mark: rune::edit::Mark,
    active: bool,
    text_color: Color,
    secondary: Color,
    border: Color,
    accent: Color,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(format!("{label} selected note text"))
        .h(26.0)
        .px(6.0)
        .center()
        .radius(radius::SM)
        .fill(if active {
            accent.alpha(0.18)
        } else {
            Color::TRANSPARENT
        })
        .border(1.0, border)
        .on_press(move |s: &mut State| {
            s.note_editor.body.toggle_mark(mark.clone());
            persist_note_field(s, "body");
        })
        .child(
            text(label)
                .font(type_::LABEL)
                .color(if active { text_color } else { secondary }),
        )
}

pub(crate) fn note_block_button(
    key: &'static str,
    label: &'static str,
    accessible: &'static str,
    block: rune::edit::Block,
    active: bool,
    text_color: Color,
    secondary: Color,
    border: Color,
    accent: Color,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(format!("{accessible} selected note paragraphs"))
        .h(26.0)
        .px(7.0)
        .center()
        .radius(radius::SM)
        .fill(if active {
            accent.alpha(0.18)
        } else {
            Color::TRANSPARENT
        })
        .border(1.0, border)
        .on_press(move |s: &mut State| {
            s.note_editor.body.toggle_block(block);
            persist_note_field(s, "body");
        })
        .child(
            text(label)
                .font(type_::LABEL)
                .color(if active { text_color } else { secondary }),
        )
}

pub(crate) fn note_link_editor_row(
    state: &State,
    text_color: Color,
    secondary: Color,
    border: Color,
    accent: Color,
) -> El {
    if !state.note_editor.link_editing {
        return col().key("note-link-editor-empty").w_full().h(0.0).into();
    }
    row()
        .key("note-link-editor")
        .w_full()
        .gap(5.0)
        .center_y()
        .child(
            text_input(&state.note_editor.link_draft, type_::BODY)
                .key("note-link-url")
                .label(tr("Link URL"))
                .placeholder("https://", secondary)
                .single_line()
                .color(text_color)
                .grow(1.0)
                .h(26.0)
                .px(6.0)
                .radius(radius::SM)
                .fill(Color::TRANSPARENT)
                .border(1.0, border)
                .on_edit(|s: &mut State| &mut s.note_editor.link_draft)
                .on_submit(|s: &mut State, _| apply_note_link(s)),
        )
        .child(
            row()
                .key("note-link-apply")
                .role("button")
                .label(tr("Apply link to selection"))
                .h(24.0)
                .px(7.0)
                .center()
                .radius(radius::SM)
                .fill(accent.alpha(0.16))
                .on_press(|s: &mut State| apply_note_link(s))
                .child(text(tr("Apply")).font(type_::LABEL).color(text_color)),
        )
        .child(
            row()
                .key("note-link-remove")
                .role("button")
                .label(tr("Remove link from selection"))
                .h(24.0)
                .px(7.0)
                .center()
                .radius(radius::SM)
                .fill(secondary.alpha(0.14))
                .on_press(|s: &mut State| {
                    s.note_editor.body.set_link(None);
                    persist_note_field(s, "body");
                    s.note_editor.link_editing = false;
                })
                .child(text(tr("Unlink")).font(type_::LABEL).color(secondary)),
        )
        .into()
}

pub(crate) fn apply_note_link(s: &mut State) {
    let url = s.note_editor.link_draft.text.trim().to_owned();
    if url.is_empty() {
        s.note_editor.link_editing = false;
        return;
    }
    s.note_editor.body.set_link(Some(&url));
    persist_note_field(s, "body");
    s.note_editor.link_editing = false;
}

pub(crate) const NOTE_TEXT_COLORS: [&str; 6] = [
    "#e05252", "#e08b4f", "#e0c04f", "#59b36a", "#4f8fd0", "#9a6fd0",
];

pub(crate) fn note_color_button(
    key: String,
    hex: &'static str,
    active: bool,
    border: Color,
    accent: Color,
) -> El {
    let color = parse_hex_color(hex).unwrap_or(Color::WHITE);
    row()
        .key(key)
        .role("button")
        .label(format!("Color note text {hex}"))
        .w(20.0)
        .h(20.0)
        .center()
        .radius(radius::SM)
        .fill(color)
        .border(2.0, if active { accent } else { border })
        .on_press(move |s: &mut State| {
            s.note_editor.body.set_color(Some(hex));
            persist_note_field(s, "body");
        })
        .child(text("").font(type_::LABEL))
}

