// Module extracted from main.rs during modularization.
use super::*;
use crate::library::*;
use crate::notes::*;

fn detail_summary(design: &Design, item: &Item, creators: &str, meta_line: &str) -> El {
    let p = design.palette;
    let title_style = if design.preset == LayoutPreset::Register {
        design.style(15.0, 600.0, 20.0, design.preset.title_family())
    } else {
        design.selected_title()
    };
    col()
        .key("detail-summary")
        .w_full()
        .gap(4.0)
        .child(
            text(item.title())
                .key("detail-title")
                .font(title_style)
                .color(p.ink)
                .wrap(),
        )
        .child(
            text(creators.to_owned())
                .key("detail-creators")
                .font(design.body())
                .color(p.supporting)
                .wrap(),
        )
        .child(
            text(meta_line.to_owned())
                .key("detail-meta")
                .font(design.caption())
                .color(p.muted)
                .wrap(),
        )
}

fn detail_citation_row(design: &Design) -> El {
    row()
        .key("detail-citation-actions")
        .gap(6.0)
        .child(
            quiet_button(
                design,
                "copy-citation",
                tr("Copy citation"),
                tr("Copy citation"),
            )
            .on_press(|s: &mut State, tx: &mut Tx| copy_selected_citation(s, tx, false)),
        )
        .child(
            quiet_button(
                design,
                "copy-bibliography",
                tr("Copy bibliography entry"),
                tr("Copy bibliography"),
            )
            .on_press(|s: &mut State, tx: &mut Tx| copy_selected_citation(s, tx, true)),
        )
}

fn detail_collection_toggle(design: &Design, state: &State) -> Option<El> {
    let collection_index = state.selected_collection?;
    let collection = state.collections.get(collection_index)?;
    let target_item_id = selected_collection_target_item(state)?;
    let member = collection.item_ids.contains(&target_item_id);
    Some(
        quiet_button(
            design,
            "collection-membership-toggle",
            if member {
                tr("Remove from selected collection")
            } else {
                tr("Add to selected collection")
            },
            if member {
                format!("Remove from {}", collection.name)
            } else {
                format!("Add to {}", collection.name)
            },
        )
        .on_press(|s: &mut State| toggle_selected_collection_membership(s)),
    )
}

fn detail_metadata_block(design: &Design, state: &State, item: &Item) -> Option<El> {
    if item.kind == ItemKind::Note {
        return None;
    }
    let p = design.palette;
    Some(
        col()
            .key("detail-metadata")
            .w_full()
            .gap(8.0)
            .child(metadata_input(
                design,
                "title",
                tr("Title"),
                &state.metadata.title,
                false,
                p.ink,
                p.supporting,
                p.rule,
            ))
            .child(metadata_input(
                design,
                "date",
                tr("Date"),
                &state.metadata.date,
                false,
                p.ink,
                p.supporting,
                p.rule,
            ))
            .child(metadata_input(
                design,
                "publicationTitle",
                tr("Publication"),
                &state.metadata.publication,
                false,
                p.ink,
                p.supporting,
                p.rule,
            ))
            .child(metadata_input(
                design,
                "DOI",
                "DOI",
                &state.metadata.doi,
                false,
                p.ink,
                p.supporting,
                p.rule,
            ))
            .child(metadata_input(
                design,
                "abstractNote",
                tr("Abstract"),
                &state.metadata.abstract_note,
                true,
                p.ink,
                p.supporting,
                p.rule,
            )),
    )
}

fn detail_ledger_fields(design: &Design, state: &State, item: &Item) -> Option<El> {
    if item.kind == ItemKind::Note {
        return None;
    }
    let p = design.palette;
    let field_width = 224.0;
    let field = |key: &'static str, label: &'static str, edit: &TextEdit, multiline: bool| {
        col().w(field_width).child(metadata_input(
            design,
            key,
            label,
            edit,
            multiline,
            p.ink,
            p.supporting,
            p.rule,
        ))
    };
    let fields = row()
        .key("ledger-fields-scroll")
        .w_full()
        .gap(10.0)
        .items_start()
        .scroll_x()
        .child(field("title", tr("Title"), &state.metadata.title, false))
        .child(field("date", tr("Date"), &state.metadata.date, false))
        .child(field(
            "publicationTitle",
            tr("Publication"),
            &state.metadata.publication,
            false,
        ))
        .child(field("DOI", "DOI", &state.metadata.doi, false))
        .child(field(
            "abstractNote",
            tr("Abstract"),
            &state.metadata.abstract_note,
            true,
        ));
    Some(
        col()
            .key("record-ledger-fields")
            .grow(1.0)
            .min_w(0.0)
            .gap(6.0)
            .child(section_heading(design, tr("Metadata")))
            .child(fields),
    )
}

pub(crate) fn detail_pane(state: &State, design: &Design) -> El {
    let palette = design.palette;
    let item = state.items.get(state.selected);
    let graph_nodes = &state.graph_nodes;
    let attachments = &state.selected_attachments;
    let notes = &state.selected_notes;
    let register = design.preset == LayoutPreset::Register;
    let heading = if register {
        tr("Record ledger")
    } else {
        tr("Item details")
    };
    let citation_row = detail_citation_row(design);
    let mut heading_row = row()
        .key("detail-heading")
        .w_full()
        .gap(8.0)
        .center_y()
        .pr(if register { 34.0 } else { 0.0 })
        .child(icon("details", palette.muted, 15.0))
        .child(
            text(heading)
                .role("heading")
                .level(2)
                .font(design.heading())
                .color(palette.ink)
                .grow(1.0),
        );
    if register && item.is_some() {
        heading_row = heading_row.child(citation_row.clone());
    }
    let mut pane = col()
        .key("details")
        .w_full()
        .h_full()
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .padding(if register { 12.0 } else { 14.0 })
        .gap(12.0)
        .fill(palette.quiet)
        .border(1.0, palette.rule)
        .child(heading_row);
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
                .radius(3.0)
                .fill(palette.error.alpha(0.14))
                .border(1.0, palette.error.alpha(0.5))
                .child(
                    text(tr("Warning: this work has been retracted"))
                        .font(design.label())
                        .color(palette.error)
                        .wrap(),
                ),
        );
    }
    let Some(item) = item else {
        return pane.child(
            text(tr("Select an item to inspect its metadata."))
                .font(design.body())
                .color(palette.supporting),
        );
    };
    let creators = item
        .creators
        .iter()
        .map(|creator| creator.name.display())
        .collect::<Vec<_>>()
        .join("; ");
    let date = item
        .fields
        .get("date")
        .map(|value| value.as_text().chars().take(10).collect::<String>())
        .unwrap_or_default();
    let publication = item
        .fields
        .get("publication")
        .map(|value| value.as_text())
        .unwrap_or_default();
    let meta_line = [date, publication, humanize_kind(&item.kind)]
        .into_iter()
        .filter(|part| !part.trim().is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    let summary = detail_summary(design, item, &creators, &meta_line);
    let note_editor =
        if item.kind == ItemKind::Note && state.note_editor.note_item_id == Some(item.id) {
            Some(
                col()
                    .key("detail-note-editor")
                    .w_full()
                    .gap(6.0)
                    .child(note_input(
                        design,
                        "title",
                        "Note title",
                        &state.note_editor.title,
                        false,
                    ))
                    .child(note_format_toolbar(design, state))
                    .child(note_link_editor_row(design, state))
                    .child(note_input(
                        design,
                        "body",
                        "Note",
                        &state.note_editor.body,
                        true,
                    )),
            )
        } else {
            None
        };
    let type_section = if matches!(
        item.kind,
        ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
    ) {
        Some(
            text(format!("Type: {}", humanize_kind(&item.kind)))
                .key("detail-kind")
                .font(design.body())
                .color(palette.supporting),
        )
    } else {
        Some(item_type_section(design, state.type_picker_open, item))
    };
    let duplicate_review = if state.special_view == Some(LibrarySpecialView::Duplicates)
        && !duplicate_partners(&state.items, item.id).is_empty()
    {
        let review = duplicate_review_section(design, state, item);
        let merge_count = duplicate_group_indices(&state.items, item.id).len();
        Some(
            col()
                .key("detail-duplicate")
                .w_full()
                .gap(6.0)
                .children(review)
                .child(
                    action_button(
                        design,
                        "merge-duplicate",
                        format!("Merge {merge_count} duplicate items"),
                        format!("Merge {merge_count} items"),
                        true,
                    )
                    .w_full()
                    .on_press(|s: &mut State| merge_selected_duplicate(s)),
                ),
        )
    } else {
        None
    };
    let collection_toggle = detail_collection_toggle(design, state);
    let metadata_block = detail_metadata_block(design, state, item);
    let ledger_fields = detail_ledger_fields(design, state, item);

    if register {
        let mut summary_col = col().key("ledger-summary").w(336.0).gap(8.0).child(summary);
        if let Some(toggle) = collection_toggle.clone() {
            summary_col = summary_col.child(toggle);
        }
        if let Some(type_el) = type_section.clone() {
            summary_col = summary_col.child(type_el);
        }
        if let Some(note) = note_editor.clone() {
            summary_col = summary_col.child(note);
        }
        if let Some(review) = duplicate_review.clone() {
            summary_col = summary_col.child(review);
        }
        let mut ledger = row()
            .key("record-ledger-body")
            .w_full()
            .gap(16.0)
            .items_start()
            .child(summary_col);
        if let Some(fields) = ledger_fields {
            ledger = ledger.child(fields);
        }
        pane = pane.child(ledger);
    } else {
        pane = pane.child(summary);
        if let Some(note) = note_editor {
            pane = pane.child(note);
        }
        if let Some(type_el) = type_section {
            pane = pane.child(type_el);
        }
        if let Some(review) = duplicate_review {
            pane = pane.child(review);
        }
        pane = pane.child(citation_row);
        if let Some(toggle) = collection_toggle {
            pane = pane.child(toggle);
        }
        if let Some(metadata) = metadata_block {
            pane = pane.child(metadata);
        }
    }

    let discovering = state.enriching_item == Some(item.id);
    pane = pane
        .child(
            action_button(
                design,
                "detail-discover",
                tr("Discover related research"),
                if discovering {
                    tr("Discovering…")
                } else {
                    tr("Discover related")
                },
                false,
            )
            .on_press(|s: &mut State| request_item_enrichment(s)),
        )
        .child(graph_map(
            design,
            item.id,
            &item.title(),
            graph_nodes,
            &state.selected_graph_edges,
        ))
        .child(graph_relationship_panel(design, state, item.id))
        .child(discovery_candidates_panel(design, state));

    let mut related = col()
        .key("detail-related")
        .w_full()
        .gap(6.0)
        .child(
            row().w_full().gap(6.0).center_y().child(
                text(tr("Related"))
                    .font(design.section_label())
                    .color(palette.muted)
                    .grow(1.0),
            ),
        )
        .child(
            row()
                .key("related-input-row")
                .w_full()
                .gap(6.0)
                .center_y()
                .child(
                    text_input(&state.related_item_input, design.body())
                        .key("related-item-input")
                        .label(tr("Related item title"))
                        .placeholder(tr("Related item title"), palette.muted)
                        .single_line()
                        .color(palette.ink)
                        .w_full()
                        .h(design.control_height())
                        .px(7.0)
                        .radius(3.0)
                        .fill(palette.ground)
                        .border(1.0, palette.rule)
                        .focus_border(palette.action)
                        .on_edit(|s: &mut State| &mut s.related_item_input)
                        .on_submit(|s: &mut State, _| add_related_item_from_editor(s)),
                )
                .child(
                    quiet_button(
                        design,
                        "related-item-add",
                        tr("Add related item"),
                        tr("Add"),
                    )
                    .on_press(|s: &mut State| add_related_item_from_editor(s)),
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
                        .h(26.0)
                        .px(7.0)
                        .center_y()
                        .radius(3.0)
                        .fill(palette.quiet)
                        .hover(palette.inset)
                        .child(
                            text(item.title())
                                .font(design.caption())
                                .color(palette.ink)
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
                .font(design.caption())
                .color(palette.muted),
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
                .min_h(26.0)
                .center_y()
                .gap(5.0)
                .child(
                    row()
                        .key(format!("related-item-open-{index}"))
                        .role("button")
                        .label(tr("Open related item"))
                        .focusable(true)
                        .press_on_return()
                        .focus_ring(2.0, 2.0, palette.focus)
                        .grow(1.0)
                        .center_y()
                        .on_press(move |s: &mut State| select_item_by_id(s, related_id))
                        .child(
                            text(related_item.title())
                                .font(design.caption())
                                .color(palette.ink)
                                .truncate(),
                        ),
                )
                .child(
                    quiet_button(
                        design,
                        format!("related-item-remove-{index}"),
                        tr("Remove related item"),
                        tr("Remove"),
                    )
                    .on_press(move |s: &mut State| remove_related_item(s, related_id)),
                ),
        );
    }
    pane = pane.child(related);

    if !attachments.is_empty() {
        let mut section = col().key("detail-attachments").w_full().gap(5.0).child(
            text(tr("Attachments"))
                .font(design.section_label())
                .color(palette.muted),
        );
        for (index, attachment) in attachments.iter().enumerate() {
            let open_value = attachment.clone();
            let reveal_value = attachment.clone();
            let is_web =
                attachment.path.starts_with("http://") || attachment.path.starts_with("https://");
            let file_missing = !is_web && !std::path::Path::new(&attachment.path).exists();
            let mut attachment_row = row()
                .key(format!("detail-attachment-{index}"))
                .w_full()
                .min_h(30.0)
                .px(5.0)
                .center_y()
                .gap(5.0)
                .radius(3.0)
                .fill(palette.ground)
                .border(1.0, palette.rule)
                .child(
                    row()
                        .key(format!("detail-attachment-open-{index}"))
                        .role("button")
                        .label(format!("Open attachment {}", attachment.title))
                        .focusable(true)
                        .press_on_return()
                        .focus_ring(2.0, 2.0, palette.focus)
                        .grow(1.0)
                        .h_full()
                        .px(3.0)
                        .center_y()
                        .gap(6.0)
                        .on_press(move |s: &mut State, tx: &mut Tx| {
                            open_attachment_row(s, tx, open_value.clone())
                        })
                        .child({
                            let (hex, letter) = attachment_badge(&attachment.content_type, is_web);
                            let color = parse_hex_color(hex).unwrap_or(palette.supporting);
                            row()
                                .key(format!("detail-attachment-badge-{index}"))
                                .w(16.0)
                                .h(16.0)
                                .center()
                                .radius(2.0)
                                .fill(color.alpha(0.85))
                                .child(text(letter).font(design.caption()).color(Color::WHITE))
                        })
                        .child(
                            text(attachment.title.clone())
                                .font(design.caption())
                                .color(palette.ink)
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
                            .font(design.caption())
                            .color(if file_missing {
                                palette.error
                            } else {
                                palette.muted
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
                        .focusable(true)
                        .press_on_return()
                        .focus_ring(2.0, 2.0, palette.focus)
                        .h(22.0)
                        .px(6.0)
                        .center()
                        .radius(3.0)
                        .fill(palette.quiet)
                        .hover(palette.inset)
                        .child(text(tr("Snap")).font(design.caption()).color(palette.ink))
                        .on_press(move |s: &mut State| snapshot_web_attachment(s, &snapshot_value)),
                );
            }
            if file_missing {
                let relink_id = attachment.item_id;
                let relink_path = attachment.path.clone();
                attachment_row = attachment_row.child(
                    quiet_button(
                        design,
                        format!("detail-attachment-relink-{index}"),
                        format!("Relink attachment {}", attachment.title),
                        tr("Relink"),
                    )
                    .on_press(move |s: &mut State, _tx: &mut Tx| {
                        relink_attachment(s, relink_id, relink_path.clone())
                    }),
                );
            }
            if !is_web {
                attachment_row = attachment_row.child(
                    quiet_button(
                        design,
                        format!("detail-attachment-reveal-{index}"),
                        format!("Reveal attachment {}", attachment.title),
                        tr("Reveal"),
                    )
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        reveal_attachment_row(s, tx, &reveal_value)
                    }),
                );
            }
            section = section.child(attachment_row);
        }
        pane = pane.child(section);
    }
    if !notes.is_empty() {
        let mut section = col().key("detail-notes").w_full().gap(5.0).child(
            text(tr("Notes"))
                .font(design.section_label())
                .color(palette.muted),
        );
        for (index, note) in notes.iter().enumerate() {
            let note_item_id = note.item_id;
            let preview = note.plain_text.chars().take(96).collect::<String>();
            section = section.child(
                row()
                    .key(format!("detail-note-{index}"))
                    .role("button")
                    .label(format!("Open note {}", note.title))
                    .focusable(true)
                    .press_on_return()
                    .focus_ring(2.0, 2.0, palette.focus)
                    .w_full()
                    .min_h(34.0)
                    .px(6.0)
                    .py(4.0)
                    .center_y()
                    .gap(6.0)
                    .radius(3.0)
                    .fill(palette.ground)
                    .border(1.0, palette.rule)
                    .hover(palette.inset)
                    .on_press(move |s: &mut State| select_item_by_id(s, note_item_id))
                    .child(
                        col()
                            .key(format!("detail-note-text-{index}"))
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(1.0)
                            .child(
                                text(note.title.clone())
                                    .font(design.label())
                                    .color(palette.ink)
                                    .truncate(),
                            )
                            .child(
                                text(preview)
                                    .font(design.caption())
                                    .color(palette.muted)
                                    .truncate(),
                            ),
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
                                    .focusable(true)
                                    .press_on_return()
                                    .focus_ring(2.0, 2.0, palette.focus)
                                    .w(20.0)
                                    .h(14.0)
                                    .center()
                                    .radius(2.0)
                                    .fill(palette.quiet)
                                    .on_press(move |s: &mut State| {
                                        move_detail_note(s, note_item_id, -1)
                                    })
                                    .child(
                                        text("↑").font(design.caption()).color(palette.supporting),
                                    ),
                            )
                            .child(
                                row()
                                    .key(format!("detail-note-down-{index}"))
                                    .role("button")
                                    .label(format!("Move note {} down", note.title))
                                    .focusable(true)
                                    .press_on_return()
                                    .focus_ring(2.0, 2.0, palette.focus)
                                    .w(20.0)
                                    .h(14.0)
                                    .center()
                                    .radius(2.0)
                                    .fill(palette.quiet)
                                    .on_press(move |s: &mut State| {
                                        move_detail_note(s, note_item_id, 1)
                                    })
                                    .child(
                                        text("↓").font(design.caption()).color(palette.supporting),
                                    ),
                            ),
                    )
                    .child(text(tr("Open")).font(design.caption()).color(palette.muted)),
            );
        }
        pane = pane.child(section);
    }
    pane = pane.child(creator_editor_section(design, state));
    for (key, value) in &item.fields {
        if matches!(
            key.as_str(),
            "title" | "date" | "publicationTitle" | "DOI" | "abstractNote"
        ) || key.starts_with('_')
        {
            continue;
        }
        pane = pane.child(detail_section(design, key, value.as_text()));
    }
    pane = pane.child(tag_editor_section(design, state, item));
    if let Some(backlinks) = backlinks_section(design, state, item) {
        pane = pane.child(backlinks);
    }
    pane
}

pub(crate) fn note_format_button(
    design: &Design,
    key: &'static str,
    label: &'static str,
    mark: rune::edit::Mark,
    active: bool,
) -> El {
    let p = design.palette;
    row()
        .key(key)
        .role("button")
        .label(format!("{label} selected note text"))
        .focusable(true)
        .press_on_return()
        .focus_ring(2.0, 2.0, p.focus)
        .h(26.0)
        .px(6.0)
        .center()
        .radius(3.0)
        .fill(if active { p.selected } else { p.quiet })
        .border(1.0, if active { p.lead } else { p.rule })
        .hover(p.inset)
        .on_press(move |s: &mut State| {
            s.note_editor.body.toggle_mark(mark.clone());
            persist_note_field(s, "body");
        })
        .child(
            text(label)
                .font(design.label())
                .color(if active { p.ink } else { p.supporting }),
        )
}

pub(crate) fn note_block_button(
    design: &Design,
    key: &'static str,
    label: &'static str,
    accessible: &'static str,
    block: rune::edit::Block,
    active: bool,
) -> El {
    let p = design.palette;
    row()
        .key(key)
        .role("button")
        .label(format!("{accessible} selected note paragraphs"))
        .focusable(true)
        .press_on_return()
        .focus_ring(2.0, 2.0, p.focus)
        .h(26.0)
        .px(7.0)
        .center()
        .radius(3.0)
        .fill(if active { p.selected } else { p.quiet })
        .border(1.0, if active { p.lead } else { p.rule })
        .hover(p.inset)
        .on_press(move |s: &mut State| {
            s.note_editor.body.toggle_block(block);
            persist_note_field(s, "body");
        })
        .child(
            text(label)
                .font(design.label())
                .color(if active { p.ink } else { p.supporting }),
        )
}

pub(crate) fn note_link_editor_row(design: &Design, state: &State) -> El {
    let p = design.palette;
    if !state.note_editor.link_editing {
        return col().key("note-link-editor-empty").w_full().h(0.0).into();
    }
    row()
        .key("note-link-editor")
        .w_full()
        .gap(5.0)
        .center_y()
        .child(
            text_input(&state.note_editor.link_draft, design.body())
                .key("note-link-url")
                .label(tr("Link URL"))
                .placeholder("https://", p.muted)
                .single_line()
                .color(p.ink)
                .grow(1.0)
                .h(design.control_height())
                .px(7.0)
                .radius(3.0)
                .fill(p.ground)
                .border(1.0, p.rule)
                .focus_border(p.action)
                .on_edit(|s: &mut State| &mut s.note_editor.link_draft)
                .on_submit(|s: &mut State, _| apply_note_link(s)),
        )
        .child(
            quiet_button(
                design,
                "note-link-apply",
                tr("Apply link to selection"),
                tr("Apply"),
            )
            .on_press(|s: &mut State| apply_note_link(s)),
        )
        .child(
            quiet_button(
                design,
                "note-link-remove",
                tr("Remove link from selection"),
                tr("Unlink"),
            )
            .on_press(|s: &mut State| {
                s.note_editor.body.set_link(None);
                persist_note_field(s, "body");
                s.note_editor.link_editing = false;
            }),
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
    design: &Design,
    key: String,
    hex: &'static str,
    active: bool,
) -> El {
    let p = design.palette;
    let color = parse_hex_color(hex).unwrap_or(Color::WHITE);
    row()
        .key(key)
        .role("button")
        .label(format!("Color note text {hex}"))
        .focusable(true)
        .press_on_return()
        .focus_ring(2.0, 2.0, p.focus)
        .w(20.0)
        .h(20.0)
        .center()
        .radius(3.0)
        .fill(color)
        .border(2.0, if active { p.ink } else { p.rule })
        .on_press(move |s: &mut State| {
            s.note_editor.body.set_color(Some(hex));
            persist_note_field(s, "body");
        })
        .child(text("").font(design.caption()))
}
