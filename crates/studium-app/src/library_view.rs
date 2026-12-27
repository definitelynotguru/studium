// Module extracted from main.rs during modularization.
use super::*;
use crate::library::*;

pub(crate) fn column_label(column: LibrarySortColumn) -> &'static str {
    match column {
        LibrarySortColumn::Title => "Title",
        LibrarySortColumn::Creator => "Creator",
        LibrarySortColumn::Date => "Date",
        LibrarySortColumn::Publication => "Publication",
        LibrarySortColumn::Doi => "DOI",
        LibrarySortColumn::Url => "URL",
        LibrarySortColumn::Added => "Added",
        LibrarySortColumn::Modified => "Modified",
    }
}

pub(crate) fn table_column_width(column: LibrarySortColumn, design: &Design) -> Option<f32> {
    let factor = design.text_scale.clamp(1.0, 1.35);
    match column {
        LibrarySortColumn::Title => None,
        LibrarySortColumn::Creator => Some(150.0 * factor),
        LibrarySortColumn::Date => Some(82.0 * factor),
        LibrarySortColumn::Publication => Some(154.0 * factor),
        LibrarySortColumn::Doi => Some(112.0 * factor),
        LibrarySortColumn::Url => Some(130.0 * factor),
        LibrarySortColumn::Added | LibrarySortColumn::Modified => Some(88.0 * factor),
    }
}

pub(crate) fn table_columns(
    s: &State,
    _design: &Design,
    table_width: f32,
) -> Vec<LibrarySortColumn> {
    let mut columns = Vec::new();
    for column in visible_column_order(s) {
        let keep = match column {
            LibrarySortColumn::Title => true,
            LibrarySortColumn::Creator => table_width >= 500.0,
            LibrarySortColumn::Date => table_width >= 420.0,
            LibrarySortColumn::Publication => table_width >= 700.0,
            _ => table_width >= 520.0,
        };
        if keep {
            columns.push(column);
        }
    }
    columns
}

fn menu_action(
    design: &Design,
    key: &'static str,
    label: &'static str,
    visible: &'static str,
    icon_name: &str,
) -> El {
    let p = design.palette;
    let mut item = row()
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .press_on_return()
        .focus_ring(2.0, 2.0, p.focus)
        .w_full()
        .h(design.control_height())
        .px(8.0)
        .gap(8.0)
        .center_y()
        .radius(3.0)
        .hover(p.inset);
    if !icon_name.is_empty() {
        item = item.child(icon(icon_name, p.supporting, 15.0));
    }
    item.child(text(visible).font(design.body()).color(p.ink))
}

fn library_add_panel(s: &State, design: &Design) -> El {
    let p = design.palette;
    let identifier_input = text_input(&s.identifier_input, design.body())
        .key("identifier-input")
        .label(tr("Lookup item by identifier"))
        .placeholder("DOI / PMID / arXiv / URL", p.muted)
        .single_line()
        .color(p.ink)
        .grow(1.0)
        .min_w(0.0)
        .h(design.control_height())
        .px(8.0)
        .radius(3.0)
        .fill(p.quiet)
        .border(1.0, p.rule)
        .focus_border(p.action)
        .on_edit(|s: &mut State| &mut s.identifier_input)
        .on_submit(|s: &mut State, _| {
            s.toolbar_menu = None;
            request_identifier_lookup(s);
        });
    let lookup = quiet_button(
        design,
        "identifier-lookup",
        tr("Look up identifier"),
        tr("Look up"),
    )
    .h(design.control_height())
    .on_press(|s: &mut State| {
        s.toolbar_menu = None;
        request_identifier_lookup(s);
    });
    let import = menu_action(
        design,
        "import-pdf",
        tr("Import PDF files"),
        tr("Import PDFs"),
        "import",
    )
    .on_press(|s: &mut State, tx: &mut Tx| {
        s.toolbar_menu = None;
        request_pdf_picker(tx);
    });
    let new_item = menu_action(design, "new-item", tr("New item"), tr("New item"), "plus")
        .on_press(|s: &mut State| {
            s.toolbar_menu = None;
            create_library_item(s);
        });
    let new_note = menu_action(
        design,
        "new-child-note",
        tr("New child note"),
        tr("New note"),
        "note",
    )
    .on_press(|s: &mut State| {
        s.toolbar_menu = None;
        create_child_note_for_selected(s);
    });
    col()
        .key("library-add-menu")
        .role("menu")
        .label(tr("Add to library"))
        .w(336.0)
        .padding(12.0)
        .gap(6.0)
        .radius(5.0)
        .fill(p.quiet)
        .border(1.0, p.strong_rule)
        .shadow(8.0, 18.0, p.shadow)
        .transition(Transition::none())
        .anchored_fit("toolbar-add", Side::Bottom, Align::End, 4.0)
        .child(section_heading(design, tr("Add to library")))
        .child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(identifier_input)
                .child(lookup),
        )
        .child(el().key("add-menu-rule").w_full().h(1.0).fill(p.rule))
        .child(import)
        .child(new_item)
        .child(new_note)
}

fn library_more_panel(s: &State, design: &Design) -> El {
    let p = design.palette;
    let trash = if s.special_view == Some(LibrarySpecialView::Trash) {
        menu_action(
            design,
            "restore-selected",
            tr("Restore selected item from trash"),
            tr("Restore"),
            "rotate",
        )
        .on_press(|s: &mut State| {
            s.toolbar_menu = None;
            restore_selected_item(s);
        })
    } else {
        menu_action(
            design,
            "trash-selected",
            tr("Move selected item to trash"),
            tr("Move to trash"),
            "trash",
        )
        .on_press(|s: &mut State| {
            s.toolbar_menu = None;
            trash_selected_item(s);
        })
    };
    let mut panel = col()
        .key("library-more-menu")
        .role("menu")
        .label(tr("More library actions"))
        .w(248.0)
        .padding(8.0)
        .gap(2.0)
        .radius(5.0)
        .fill(p.quiet)
        .border(1.0, p.strong_rule)
        .shadow(8.0, 18.0, p.shadow)
        .transition(Transition::none())
        .anchored_fit("toolbar-more", Side::Bottom, Align::End, 4.0)
        .child(
            menu_action(
                design,
                "export-library",
                tr("Export library"),
                tr("Export library"),
                "export",
            )
            .on_press(|s: &mut State, tx: &mut Tx| {
                s.toolbar_menu = None;
                request_library_export(tx);
            }),
        )
        .child(
            menu_action(
                design,
                "columns-toggle",
                tr("Choose columns"),
                tr("Columns"),
                "columns",
            )
            .on_press(|s: &mut State| {
                s.toolbar_menu = None;
                s.column_picker_open = true;
            }),
        )
        .child(el().w_full().h(1.0).fill(p.rule))
        .child(trash);
    if s.special_view == Some(LibrarySpecialView::Trash) {
        panel = panel
            .child(
                menu_action(
                    design,
                    "purge-selected",
                    tr("Permanently delete selected item"),
                    tr("Delete permanently"),
                    "trash",
                )
                .child(el().key("declaration").w(0.0).h(0.0))
                .on_press(|s: &mut State| {
                    s.toolbar_menu = None;
                    delete_selected_item_permanently(s);
                }),
            )
            .child(
                menu_action(
                    design,
                    "empty-trash",
                    tr("Empty trash"),
                    if s.empty_trash_armed {
                        "Confirm empty trash?"
                    } else {
                        "Empty trash"
                    },
                    "trash",
                )
                .on_press(|s: &mut State| {
                    empty_trash(s);
                }),
            );
    }
    panel
}

fn fieldwork_context_band(_s: &State, design: &Design, scope: &str, question: Option<&str>) -> El {
    let p = design.palette;
    let mut band = col()
        .key("fieldwork-context")
        .w_full()
        .px(16.0)
        .py(10.0)
        .gap(4.0)
        .fill(p.quiet)
        .border_sides([0.0, 0.0, 0.0, 1.0], p.strong_rule);
    if let Some(question) = question {
        band = band
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(8.0)
                    .child(el().w(2.0).h(22.0).fill(p.lead))
                    .child(
                        text(question)
                            .key("fieldwork-question")
                            .role("heading")
                            .level(2)
                            .font(design.question())
                            .color(p.ink)
                            .wrap()
                            .grow(1.0),
                    ),
            )
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(text(scope).font(design.caption()).color(p.supporting))
                    .child(
                        quiet_button(
                            design,
                            "fieldwork-context-switcher",
                            tr("Switch question or collection"),
                            tr("Context"),
                        )
                        .on_press(|s: &mut State| s.nav_open = !s.nav_open),
                    ),
            );
    } else {
        band = band.child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(
                    text(scope)
                        .role("heading")
                        .level(2)
                        .font(design.heading())
                        .color(p.ink)
                        .grow(1.0),
                )
                .child(
                    quiet_button(
                        design,
                        "fieldwork-context-switcher",
                        tr("Switch question or collection"),
                        tr("Context"),
                    )
                    .on_press(|s: &mut State| s.nav_open = !s.nav_open),
                ),
        );
    }
    band
}

fn sort_header_button(
    design: &Design,
    key: &'static str,
    label: &'static str,
    column: LibrarySortColumn,
    active_column: LibrarySortColumn,
    ascending: bool,
    leading_inset: bool,
) -> El {
    let p = design.palette;
    let active = active_column == column;
    let arrow = if active {
        if ascending { "↑" } else { "↓" }
    } else {
        ""
    };
    let mut button = row()
        .key(key)
        .role("button")
        .label(format!(
            "Sort by {label}{}",
            if active {
                if ascending {
                    ", ascending"
                } else {
                    ", descending"
                }
            } else {
                ""
            }
        ))
        .focusable(true)
        .press_on_return()
        .focus_ring(2.0, -2.0, p.focus)
        .h_full()
        .center_y()
        .gap(4.0)
        .radius(2.0)
        .on_press(move |s: &mut State| toggle_item_sort(s, column))
        .drag_payload(column)
        .accepts_payload(move |_s: &State, payload| payload.is::<LibrarySortColumn>())
        .on_payload_drop(move |s: &mut State, payload, _point, _| {
            if let Some(dragged) = payload.downcast_ref::<LibrarySortColumn>() {
                reorder_column(s, *dragged, column);
            }
        });
    if leading_inset {
        button = button.pl(50.0);
    }
    button = button.child(
        text(label)
            .font(if active {
                design.label()
            } else {
                design.supporting_label()
            })
            .color(if active { p.ink } else { p.muted }),
    );
    if active {
        button = button.child(text(arrow).font(design.numeric()).color(p.lead));
    }
    match table_column_width(column, design) {
        Some(width) => button.w(width),
        None => button.grow(1.0).min_w(180.0),
    }
}

fn fieldwork_inline_brief(s: &State, item_index: usize, design: &Design, height: f32) -> El {
    let p = design.palette;
    let Some(item) = s.items.get(item_index) else {
        return el();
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
    let abstract_text = item
        .fields
        .get("abstract")
        .map(|value| value.as_text().chars().take(180).collect::<String>())
        .unwrap_or_default();
    let meta = [creators, date, publication]
        .into_iter()
        .filter(|part| !part.trim().is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    let title_style = design.style(17.0, 500.0, 22.0, design.preset.title_family());
    col()
        .key(format!("fieldwork-inline-brief-{}", item.id))
        .w_full()
        .h(height)
        .px(14.0)
        .py(8.0)
        .gap(4.0)
        .fill(p.inset)
        .border_sides([0.0, 0.0, 0.0, 1.0], p.strong_rule)
        .child(
            row()
                .w_full()
                .gap(10.0)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(text(item.title()).font(title_style).color(p.ink).truncate())
                        .child(
                            text(meta)
                                .font(design.caption())
                                .color(p.supporting)
                                .truncate(),
                        )
                        .child(
                            text(abstract_text)
                                .font(design.caption())
                                .color(p.muted)
                                .truncate(),
                        ),
                )
                .child(
                    icon_button(
                        design,
                        "fieldwork-open-details",
                        tr("Open record details"),
                        "details",
                        false,
                    )
                    .on_press(|s: &mut State| s.details_peek = true),
                ),
        )
}

fn sidebar_gutter(design: &Design, key: impl Into<String>, count: usize) -> El {
    let key = key.into();
    row().w(34.0).justify_end().child(
        text(count.to_string())
            .key(key)
            .font(design.label())
            .color(design.palette.muted),
    )
}

fn sidebar_menu_button(
    design: &Design,
    key: impl Into<String>,
    label: impl Into<String>,
    open: bool,
) -> El {
    let key = key.into();
    let label = label.into();
    let p = design.palette;
    row()
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .press_on_return()
        .focus_ring(2.0, 2.0, p.focus)
        .w(24.0)
        .h(24.0)
        .center()
        .radius(radius::SM)
        .fill(if open { p.selected } else { Color::TRANSPARENT })
        .hover(p.inset)
        .child(icon("more", if open { p.lead } else { p.supporting }, 15.0))
}

fn sidebar_section_header(
    design: &Design,
    key: &'static str,
    label: &'static str,
    action_key: &'static str,
    action_label: &'static str,
    action_help: &'static str,
    panel: SidebarPanel,
    focus_key: &'static str,
    current: Option<SidebarPanel>,
) -> El {
    row()
        .key(key)
        .w_full()
        .h(30.0)
        .px(8.0)
        .center_y()
        .gap(4.0)
        .child(
            text(label)
                .font(design.label())
                .color(design.palette.muted)
                .grow(1.0),
        )
        .child(
            sidebar_menu_button(design, action_key, action_label, current == Some(panel))
                .help(action_help)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    let open = s.sidebar_panel != Some(panel);
                    s.sidebar_panel = open.then_some(panel);
                    if open {
                        s.feed_actions = None;
                        s.tag_actions = None;
                        tx.focus(focus_key, true);
                    }
                }),
        )
}

fn collection_ancestry_label(s: &State, collection_index: usize) -> String {
    let mut names = Vec::new();
    let mut current = Some(collection_index);
    let mut guard = 0usize;
    while let Some(index) = current {
        let Some(collection) = s.collections.get(index) else {
            break;
        };
        names.push(collection.name.clone());
        current = collection.parent_id.and_then(|parent_id| {
            s.collections
                .iter()
                .position(|candidate| candidate.id == parent_id)
        });
        guard += 1;
        if guard > 16 {
            break;
        }
    }
    names.reverse();
    names.join(" / ")
}

fn library_top_level_count(s: &State) -> usize {
    s.items
        .iter()
        .filter(|item| {
            !item.deleted
                && !matches!(
                    item.kind,
                    ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
                )
        })
        .count()
}

pub(crate) fn library_row_has_inline_brief(
    s: &State,
    design: &Design,
    row_item_index: usize,
) -> bool {
    design.preset == LayoutPreset::Fieldwork
        && s.selected_feed.is_none()
        && s.selection.is_empty()
        && s.selected == row_item_index
        && s.selected_workspace.is_none()
}

/// One row extent used by virtual row layout and rubber-band hit testing.
pub(crate) fn library_row_height(s: &State, design: &Design, row: &LibraryRow) -> f32 {
    let row_h = design.row_height();
    if library_row_has_inline_brief(s, design, row.item_index) {
        row_h + design.scaled(18.0) * 3.0 + 44.0
    } else {
        row_h
    }
}

fn inspector_panel(
    design: &Design,
    width: f32,
    inner: El,
    close: impl Fn(&mut State) + 'static,
) -> El {
    let p = design.palette;
    col()
        .key("inspector-pane")
        .w(width)
        .h_full()
        .min_h(0.0)
        .fill(p.quiet)
        .border_sides([1.0, 0.0, 0.0, 0.0], p.rule)
        .child(inner)
        .child(
            icon_button(design, "details-close", tr("Close details"), "close", false)
                .absolute((width - 38.0).max(4.0), 8.0)
                .h(26.0)
                .w(26.0)
                .on_press(close),
        )
}

fn nav_drawer(design: &Design, width: f32, nav: El, _modal: bool) -> El {
    let p = design.palette;
    el().key("nav-drawer-layer")
        .w_full()
        .h_full()
        .absolute(0.0, 0.0)
        .child(
            el().key("nav-drawer-scrim")
                .w_full()
                .h_full()
                .absolute(0.0, 0.0)
                .fill(p.overlay)
                .on_press(|s: &mut State| s.nav_open = false),
        )
        .child(
            row()
                .key("nav-drawer")
                .absolute(0.0, 0.0)
                .w(width + 32.0)
                .h_full()
                .fill(p.quiet)
                .border_sides([0.0, 0.0, 1.0, 0.0], p.strong_rule)
                .shadow(10.0, 22.0, p.shadow)
                .child(nav.w(width))
                .child(
                    icon_button(
                        design,
                        "nav-drawer-close",
                        tr("Close navigation"),
                        "close",
                        false,
                    )
                    .on_press(|s: &mut State| s.nav_open = false),
                ),
        )
}

pub(crate) fn library_view(s: &State, cx: &mut Cx<State>) -> El {
    let design = design_for(s, cx);
    let p = design.palette;
    let t = design.theme();
    let (viewport_w, _viewport_h) = cx.window_size();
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
    let library_total = library_top_level_count(s);

    let fieldwork = design.preset == LayoutPreset::Fieldwork;
    let nav_w = library_nav_width(s, &design, viewport_w);
    let inspector_w = library_inspector_width(s, &design, viewport_w);
    let narrow_nav = !fieldwork && (viewport_w - nav_w) < 560.0;
    let inline_nav = !narrow_nav;
    let effective_nav_w = if inline_nav { nav_w } else { 0.0 };
    let nav_divider_w = if inline_nav { RESIZE_HANDLE_WIDTH } else { 0.0 };
    let can_pin_inspector = !fieldwork
        && design.preset == LayoutPreset::Marginalia
        && (viewport_w - effective_nav_w - nav_divider_w - inspector_w - RESIZE_HANDLE_WIDTH)
            >= 560.0;
    let duplicate_focus = if s.special_view == Some(LibrarySpecialView::Duplicates)
        && s.selected_workspace.is_none()
        && s.selected_feed.is_none()
    {
        s.items.get(s.selected).and_then(|item| {
            let review = duplicate_review_section(&design, s, item)?;
            let title = item.title();
            let count = duplicate_group_indices(&s.items, item.id).len();
            Some((title, review, count))
        })
    } else {
        None
    };
    let show_inspector = duplicate_focus.is_none()
        && match design.preset {
            LayoutPreset::Marginalia => {
                if can_pin_inspector {
                    s.details_visible
                } else {
                    s.details_peek
                }
            }
            LayoutPreset::Register => s.details_visible,
            LayoutPreset::Fieldwork => s.details_peek,
        };
    let table_width = match design.preset {
        LayoutPreset::Fieldwork => {
            viewport_w
                - if show_inspector {
                    inspector_w + RESIZE_HANDLE_WIDTH
                } else {
                    0.0
                }
        }
        LayoutPreset::Register => (viewport_w - effective_nav_w - nav_divider_w).max(320.0),
        LayoutPreset::Marginalia => (viewport_w
            - effective_nav_w
            - nav_divider_w
            - if show_inspector {
                inspector_w + RESIZE_HANDLE_WIDTH
            } else {
                0.0
            })
        .max(320.0),
    };
    let columns = table_columns(s, &design, table_width);
    let hidden_sort = !columns.contains(&s.sort_column);

    let search = text_input(&s.filter, design.body())
        .key("search")
        .label(tr("Search library"))
        .placeholder(tr("Search title, creators, or tags"), p.muted)
        .single_line()
        .color(p.ink)
        .grow(1.0)
        .min_w(120.0)
        .max_w(380.0)
        .h(design.control_height())
        .px(10.0)
        .radius(3.0)
        .fill(p.quiet)
        .border(1.0, p.rule)
        .focus_border(p.action)
        .focus_ring(2.0, 2.0, p.focus)
        .on_edit(|s: &mut State| {
            s.selected = 0;
            &mut s.filter
        });

    let advanced_button = quiet_button(
        &design,
        "advanced-search-toggle",
        tr("Toggle advanced search"),
        tr("Advanced"),
    )
    .fill(if s.advanced_builder_open {
        p.selected
    } else {
        p.quiet
    })
    .on_press(|s: &mut State| toggle_advanced_builder(s));

    let read_button = action_button(
        &design,
        "read-selected",
        tr("Read selected PDF"),
        tr("Read"),
        true,
    )
    .on_press(open_selected_reader);

    let add_button = quiet_button(&design, "toolbar-add", tr("Add to library"), tr("Add"))
        .border(1.0, p.strong_rule)
        .on_press(|s: &mut State| {
            s.toolbar_menu = if s.toolbar_menu == Some("add") {
                None
            } else {
                Some("add")
            };
            s.open_menu = None;
            s.context_menu = None;
        });

    let more_button = icon_button(
        &design,
        "toolbar-more",
        tr("More library actions"),
        "more",
        false,
    )
    .on_press(|s: &mut State| {
        s.toolbar_menu = if s.toolbar_menu == Some("more") {
            None
        } else {
            Some("more")
        };
        s.open_menu = None;
        s.context_menu = None;
    });

    let details_active = match design.preset {
        LayoutPreset::Marginalia => {
            if can_pin_inspector {
                s.details_visible
            } else {
                s.details_peek
            }
        }
        LayoutPreset::Register => s.details_visible,
        LayoutPreset::Fieldwork => s.details_peek,
    };
    let details_button = icon_button(
        &design,
        "details-toggle",
        tr("Toggle details pane"),
        "details",
        details_active,
    )
    .on_press(move |s: &mut State| match s.layout {
        LayoutPreset::Marginalia => {
            if can_pin_inspector {
                s.details_visible = !s.details_visible;
            } else {
                s.details_peek = !s.details_peek;
            }
        }
        LayoutPreset::Register => s.details_visible = !s.details_visible,
        LayoutPreset::Fieldwork => s.details_peek = !s.details_peek,
    });

    let nav_button = if fieldwork || narrow_nav {
        Some(
            icon_button(
                &design,
                "nav-toggle",
                if s.nav_open {
                    tr("Close navigation")
                } else {
                    tr("Open library navigation")
                },
                if fieldwork { "workspace" } else { "sidebar" },
                s.nav_open,
            )
            .on_press(|s: &mut State| s.nav_open = !s.nav_open),
        )
    } else {
        None
    };

    let brand = text(match design.preset {
        LayoutPreset::Marginalia => "Studium",
        LayoutPreset::Register => "STUDIUM · REGISTER",
        LayoutPreset::Fieldwork => "Studium · Fieldwork",
    })
    .role("heading")
    .level(1)
    .font(match design.preset {
        LayoutPreset::Marginalia => design.selected_title(),
        _ => design.label(),
    })
    .color(p.ink);

    let mut toolbar = row()
        .key("toolbar")
        .w_full()
        .h(design.control_height() + 24.0)
        .px(16.0)
        .gap(8.0)
        .center_y()
        .fill(p.ground)
        .border_sides([0.0, 0.0, 0.0, 1.0], p.rule);
    if let Some(nav_button) = nav_button {
        toolbar = toolbar.child(nav_button);
    }
    toolbar = toolbar
        .child(brand)
        .child(search)
        .child(advanced_button)
        .child(add_button)
        .child(more_button)
        .child(details_button)
        .child(read_button);

    let mut collections = col()
        .key("collections")
        .w(nav_w)
        .h_full()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .py(12.0)
        .px(8.0)
        .gap(2.0)
        .fill(p.ground)
        .border_sides([0.0, 0.0, 1.0, 0.0], p.rule);
    collections = collections
        .child(
            text(tr("Library"))
                .font(design.label())
                .color(t.text_secondary)
                .px(8.0)
                .py(6.0),
        )
        .child(
            row()
                .key("collection-all")
                .role("button")
                .label(tr("My Library"))
                .focusable(true)
                .press_on_return()
                .focus_ring(2.0, 2.0, p.focus)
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
                        p.selected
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
                        .font(design.body())
                        .color(t.text)
                        .grow(1.0),
                )
                .child(sidebar_gutter(
                    &design,
                    "collection-all-count",
                    library_total,
                )),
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
                    p.selected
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
                        .font(design.body())
                        .color(t.text)
                        .grow(1.0),
                )
                .child(sidebar_gutter(
                    &design,
                    "collection-unfiled-count",
                    unfiled_item_ids(&s.items, &s.collections).len(),
                )),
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
                    p.selected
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
                        .font(design.body())
                        .color(t.text)
                        .grow(1.0),
                )
                .child(sidebar_gutter(
                    &design,
                    "collection-duplicates-count",
                    duplicate_item_ids(&s.items).len(),
                )),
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
                    p.selected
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
                .child(
                    text(tr("Trash"))
                        .font(design.body())
                        .color(t.text)
                        .grow(1.0),
                )
                .child(sidebar_gutter(
                    &design,
                    "collection-trash-count",
                    s.items.iter().filter(|item| item.deleted).count(),
                )),
        );
    collections = collections.child(sidebar_section_header(
        &design,
        "workspace-header",
        tr("Workspaces"),
        "workspace-actions",
        tr("Workspace actions"),
        tr("New workspace"),
        SidebarPanel::WorkspaceCreate,
        "workspace-new-name",
        s.sidebar_panel,
    ));
    if s.sidebar_panel == Some(SidebarPanel::WorkspaceCreate) {
        collections = collections.child(
            row()
                .key("workspace-create-row")
                .w_full()
                .h(30.0)
                .px(4.0)
                .gap(4.0)
                .center_y()
                .child(
                    text_input(&s.workspace_name, design.body())
                        .key("workspace-new-name")
                        .label(tr("New workspace"))
                        .placeholder(tr("New workspace"), t.text_secondary)
                        .color(t.text)
                        .w((nav_w - 66.0).max(84.0))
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
                        .child(text(tr("New")).font(design.label()).color(t.text))
                        .on_press(|s: &mut State| create_workspace_from_editor(s)),
                ),
        );
    }
    for (workspace_index, workspace) in s.workspaces.iter().enumerate() {
        let selected = s.selected_workspace == Some(workspace_index);
        collections = collections.child(
            row()
                .key(format!("workspace-{workspace_index}"))
                .role("button")
                .label(workspace.name.clone())
                .focusable(true)
                .press_on_return()
                .focus_ring(2.0, 2.0, p.focus)
                .w_full()
                .h(30.0)
                .px(8.0)
                .radius(radius::SM)
                .center_y()
                .fill(if selected {
                    p.selected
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
                        .font(design.body())
                        .color(if selected { t.text } else { t.text_secondary })
                        .grow(1.0)
                        .truncate(),
                )
                .child(sidebar_gutter(
                    &design,
                    format!("workspace-count-{workspace_index}"),
                    workspace.reading_queue.len(),
                )),
        );
    }

    collections = collections.child(sidebar_section_header(
        &design,
        "collection-header",
        tr("Collections"),
        "collection-actions",
        tr("Collection actions"),
        tr("New collection, rename or delete"),
        SidebarPanel::CollectionActions,
        "collection-new-name",
        s.sidebar_panel,
    ));
    if s.sidebar_panel == Some(SidebarPanel::CollectionActions) {
        collections = collections
            .child(
                row()
                    .key("collection-create-row")
                    .w_full()
                    .h(30.0)
                    .px(4.0)
                    .gap(4.0)
                    .center_y()
                    .child(
                        text_input(&s.collection_name, design.body())
                            .key("collection-new-name")
                            .label(tr("New collection"))
                            .placeholder(tr("New collection"), t.text_secondary)
                            .color(t.text)
                            .w((nav_w - 66.0).max(84.0))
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
                            .child(text(tr("New")).font(design.label()).color(t.text))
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
                            .child(text(tr("Rename")).font(design.label()).color(t.text))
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
                            .child(text(tr("Delete")).font(design.label()).color(t.text))
                            .on_press(|s: &mut State| delete_selected_collection(s)),
                    ),
            );
    }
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
        let ancestry = collection_ancestry_label(s, collection_index);
        collections = collections.child(
            row()
                .key(format!("collection-{collection_index}"))
                .role("button")
                .label(ancestry.clone())
                .help(ancestry.clone())
                .focusable(true)
                .press_on_return()
                .focus_ring(2.0, 2.0, p.focus)
                .w_full()
                .h(28.0)
                .px((8.0 + depth as f32 * 14.0).min(72.0))
                .radius(radius::SM)
                .center_y()
                .fill(if selected {
                    p.selected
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
                        .font(design.body())
                        .color(if selected { t.text } else { t.text_secondary })
                        .grow(1.0)
                        .truncate()
                        .help_when_truncated(ancestry),
                )
                .child(sidebar_gutter(
                    &design,
                    format!("collection-count-{collection_index}"),
                    collection.item_ids.len(),
                )),
        );
    }
    collections = collections.child(sidebar_section_header(
        &design,
        "saved-search-header",
        tr("Saved searches"),
        "saved-search-actions",
        tr("Saved search actions"),
        tr("Save a search or delete the selected one"),
        SidebarPanel::SavedSearchActions,
        "saved-search-new-name",
        s.sidebar_panel,
    ));
    if s.sidebar_panel == Some(SidebarPanel::SavedSearchActions) {
        collections = collections.child(
            row()
                .key("saved-search-create-row")
                .w_full()
                .h(30.0)
                .px(4.0)
                .gap(4.0)
                .center_y()
                .child(
                    text_input(&s.saved_search_name, design.body())
                        .key("saved-search-new-name")
                        .label(tr("Saved search name"))
                        .placeholder(tr("Search name"), t.text_secondary)
                        .color(t.text)
                        .w((nav_w - 66.0).max(84.0))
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
                        .child(text(tr("Save")).font(design.label()).color(t.text))
                        .on_press(|s: &mut State| save_current_filter_as_search(s)),
                ),
        );
    }
    for (search_index, search) in s.saved_searches.iter().enumerate() {
        let selected = s.selected_saved_search == Some(search_index);
        collections = collections.child(
            row()
                .key(format!("saved-search-{search_index}"))
                .role("button")
                .label(search.name.clone())
                .focusable(true)
                .press_on_return()
                .focus_ring(2.0, 2.0, p.focus)
                .w_full()
                .h(28.0)
                .px(8.0)
                .radius(radius::SM)
                .center_y()
                .fill(if selected {
                    p.selected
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
                .on_secondary_press(move |s: &mut State, _, _| {
                    s.selected_saved_search = Some(search_index);
                    s.selected_feed = None;
                    s.selected_collection = None;
                    s.selected_workspace = None;
                    s.special_view = None;
                    s.feed_actions = None;
                    s.tag_actions = None;
                    s.sidebar_panel = Some(SidebarPanel::SavedSearchActions);
                })
                .child(
                    text(search.name.clone())
                        .font(design.body())
                        .color(if selected { t.text } else { t.text_secondary })
                        .grow(1.0)
                        .truncate(),
                )
                .child(sidebar_gutter(
                    &design,
                    format!("saved-search-count-{search_index}"),
                    search.query.clauses.len(),
                )),
        );
    }
    if s.sidebar_panel == Some(SidebarPanel::SavedSearchActions) {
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
                        .child(text(tr("Delete search")).font(design.label()).color(t.text))
                        .on_press(|s: &mut State| delete_selected_saved_search(s)),
                ),
        );
    }
    collections = collections.child(sidebar_section_header(
        &design,
        "feed-header",
        tr("Feeds"),
        "feed-actions",
        tr("Feed actions"),
        tr("Subscribe to a feed"),
        SidebarPanel::FeedSubscribe,
        "feed-url-input",
        s.sidebar_panel,
    ));
    if s.sidebar_panel == Some(SidebarPanel::FeedSubscribe) {
        collections = collections.child(
            row()
                .key("feed-subscribe-row")
                .w_full()
                .h(30.0)
                .px(4.0)
                .gap(4.0)
                .center_y()
                .child(
                    text_input(&s.feed_url_input, design.body())
                        .key("feed-url-input")
                        .label(tr("Feed URL"))
                        .placeholder(tr("Feed URL"), t.text_secondary)
                        .color(t.text)
                        .w((nav_w - 66.0).max(84.0))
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
                        .child(text(tr("Add")).font(design.label()).color(t.text))
                        .on_press(|s: &mut State| subscribe_to_feed(s)),
                ),
        );
    }
    for (feed_index, feed) in s.feeds.iter().enumerate() {
        let selected = s.selected_feed == Some(feed_index);
        let unread = s.feed_entries.iter().filter(|entry| !entry.read).count();
        let unread = if selected {
            unread
        } else {
            s.feed_unread_counts.get(&feed.id).copied().unwrap_or(0)
        };
        let feed_actions_open = s.feed_actions == Some(feed_index);
        collections = collections.child(
            row()
                .key(format!("feed-{feed_index}"))
                .role("button")
                .label(feed.title.clone())
                .focusable(true)
                .press_on_return()
                .focus_ring(2.0, 2.0, p.focus)
                .w_full()
                .h(28.0)
                .px(8.0)
                .gap(4.0)
                .radius(radius::SM)
                .center_y()
                .fill(if selected {
                    p.selected
                } else {
                    Color::TRANSPARENT
                })
                .on_press(move |s: &mut State| {
                    s.feed_actions = None;
                    select_feed(s, feed_index);
                })
                .on_secondary_press(move |s: &mut State, _, _| refresh_feed(s, feed_index))
                .child(
                    text(feed.title.clone())
                        .font(design.body())
                        .color(if selected { t.text } else { t.text_secondary })
                        .grow(1.0)
                        .truncate(),
                )
                .child(if unread > 0 {
                    sidebar_gutter(&design, format!("feed-unread-{feed_index}"), unread)
                } else {
                    row().w(34.0)
                })
                .child(
                    sidebar_menu_button(
                        &design,
                        format!("feed-row-actions-{feed_index}"),
                        format!("Feed actions for {}", feed.title),
                        feed_actions_open,
                    )
                    .on_press(move |s: &mut State| {
                        if s.feed_actions == Some(feed_index) {
                            s.feed_actions = None;
                        } else {
                            s.feed_actions = Some(feed_index);
                            s.tag_actions = None;
                            s.sidebar_panel = None;
                        }
                    }),
                ),
        );
        if feed_actions_open {
            collections = collections.child(
                row()
                    .key(format!("feed-action-row-{feed_index}"))
                    .w_full()
                    .h(26.0)
                    .px(8.0)
                    .gap(4.0)
                    .center_y()
                    .child(
                        row()
                            .key(format!("feed-refresh-{feed_index}"))
                            .role("button")
                            .label(format!("Refresh feed {}", feed.title))
                            .h(22.0)
                            .px(6.0)
                            .center()
                            .radius(radius::SM)
                            .fill(t.control_off)
                            .child(text(tr("Refresh")).font(design.label()).color(t.text))
                            .on_press(move |s: &mut State| {
                                s.feed_actions = None;
                                refresh_feed(s, feed_index)
                            }),
                    )
                    .child(
                        row()
                            .key(format!("feed-delete-{feed_index}"))
                            .role("button")
                            .label(format!("Unsubscribe from {}", feed.title))
                            .h(22.0)
                            .px(6.0)
                            .center()
                            .radius(radius::SM)
                            .fill(t.control_off)
                            .child(text(tr("Unsubscribe")).font(design.label()).color(t.text))
                            .on_press(move |s: &mut State| {
                                s.feed_actions = None;
                                unsubscribe_feed(s, feed_index)
                            }),
                    ),
            );
        }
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
                        .font(design.label())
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
                        .child(text(tr("Refresh")).font(design.label()).color(t.text)),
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
                                .font(design.body())
                                .color(t.text)
                                .truncate(),
                        )
                        .child(
                            text(detail.clone())
                                .font(design.label())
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
                        .font(design.label())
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
                        .child(text(tr("Remote")).font(design.label()).color(t.text)),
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
                        .child(text(tr("Local")).font(design.label()).color(t.text)),
                ),
        );
    }

    collections = collections.child(sidebar_section_header(
        &design,
        "sync-header",
        tr("Sync"),
        "sync-actions",
        tr("Sync settings"),
        tr("Offline and sync configuration"),
        SidebarPanel::SyncSettings,
        "sync-server-input",
        s.sidebar_panel,
    ));
    if s.sidebar_panel == Some(SidebarPanel::SyncSettings) {
        collections = collections.child(
            col()
                .key("sync-settings")
                .w_full()
                .px(4.0)
                .gap(4.0)
                .child(
                    text_input(&s.sync_server_input, design.body())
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
                    text_input(&s.sync_user_input, design.body())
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
                    text_input(&s.sync_key_input, design.body())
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
                            .font(design.label())
                            .color(t.text),
                        )
                        .on_press(|s: &mut State| request_sync(s)),
                ),
        );
    }
    collections = collections.child(conflict_col).child(plugin_sections_col);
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
                    .font(design.label())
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
                    .child(
                        text(tr("Clear"))
                            .font(design.label())
                            .color(t.text_secondary),
                    )
                    .on_press(|s: &mut State| {
                        s.selected_tags.clear();
                        s.selected = 0;
                    }),
            ),
    );
    let mut open_tag_actions_key: Option<String> = None;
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
                            design.body(),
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
                            .child(text("×").font(design.label()).color(t.text))
                            .on_press(|s: &mut State| {
                                s.tag_renaming = None;
                            }),
                    ),
            );
            continue;
        }
        let tag_actions_open = s.tag_actions.as_deref() == Some(tag.as_str());
        let tag_action_ref = tag.clone();
        let action_tag_rename = tag.clone();
        let action_tag_delete = tag.clone();
        let mut tag_row = row()
            .key(format!("tag-filter-{tag_index}"))
            .role("button")
            .label(format!("Filter by tag {tag}"))
            .focusable(true)
            .press_on_return()
            .focus_ring(2.0, 2.0, p.focus)
            .w_full()
            .h(26.0)
            .px(8.0)
            .gap(3.0)
            .radius(radius::SM)
            .center_y()
            .fill(if selected {
                p.selected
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
                s.tag_actions = None;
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
                        .font(design.body())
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
                            text("●").font(design.label()).color(
                                assigned
                                    .as_deref()
                                    .and_then(|hex| parse_hex_color(hex))
                                    .unwrap_or(t.text_secondary),
                            ),
                        ),
                )
                .child(sidebar_gutter(
                    &design,
                    format!("tag-count-{tag_index}"),
                    *count,
                ))
                .child(
                    sidebar_menu_button(
                        &design,
                        format!("tag-actions-{tag_index}"),
                        format!("Tag actions for {tag}"),
                        tag_actions_open,
                    )
                    .on_press(move |s: &mut State| {
                        if s.tag_actions.as_deref() == Some(tag_action_ref.as_str()) {
                            s.tag_actions = None;
                        } else {
                            s.tag_actions = Some(tag_action_ref.clone());
                            s.feed_actions = None;
                            s.sidebar_panel = None;
                        }
                    }),
                ),
        );
        if tag_actions_open {
            open_tag_actions_key = Some(format!("tag-actions-{tag_index}"));
            collections = collections.child(
                row()
                    .key(format!("tag-action-row-{tag_index}"))
                    .w_full()
                    .h(24.0)
                    .px(8.0)
                    .gap(4.0)
                    .center_y()
                    .child(
                        row()
                            .key(format!("tag-action-rename-{tag_index}"))
                            .role("button")
                            .label(format!("Rename tag {tag}"))
                            .h(22.0)
                            .px(6.0)
                            .center()
                            .radius(radius::SM)
                            .fill(t.control_off)
                            .child(text(tr("Rename")).font(design.label()).color(t.text))
                            .on_press(move |s: &mut State| {
                                s.tag_actions = None;
                                s.tag_renaming = Some((
                                    action_tag_rename.clone(),
                                    TextEdit::new(action_tag_rename.clone()),
                                ));
                            }),
                    )
                    .child(
                        row()
                            .key(format!("tag-action-delete-{tag_index}"))
                            .role("button")
                            .label(format!("Delete tag {tag}"))
                            .h(22.0)
                            .px(6.0)
                            .center()
                            .radius(radius::SM)
                            .fill(t.control_off)
                            .child(text(tr("Delete")).font(design.label()).color(t.text))
                            .on_press(move |s: &mut State| {
                                s.tag_actions = None;
                                delete_tag_globally(s, &action_tag_delete);
                            }),
                    ),
            );
        }
    }

    let disclosure_focus = match s.sidebar_panel {
        Some(SidebarPanel::WorkspaceCreate) => Some("workspace-actions".to_owned()),
        Some(SidebarPanel::CollectionActions) => Some("collection-actions".to_owned()),
        Some(SidebarPanel::SavedSearchActions) => Some("saved-search-actions".to_owned()),
        Some(SidebarPanel::FeedSubscribe) => Some("feed-actions".to_owned()),
        Some(SidebarPanel::SyncSettings) => Some("sync-actions".to_owned()),
        None => match s.feed_actions {
            Some(feed_index) => Some(format!("feed-row-actions-{feed_index}")),
            None => open_tag_actions_key,
        },
    };
    if let Some(focus_key) = disclosure_focus {
        collections = collections.on_escape(move |s: &mut State, tx: &mut Tx| {
            s.sidebar_panel = None;
            s.feed_actions = None;
            s.tag_actions = None;
            tx.focus(focus_key.clone(), true);
        });
    }

    let header_h = (design.scaled(16.0) + 12.0).max(28.0);
    let mut header = row()
        .key("item-header")
        .w_full()
        .h(header_h)
        .px(10.0)
        .gap(8.0)
        .center_y()
        .fill(p.quiet)
        .border_sides([0.0, 0.0, 1.0, 0.0], p.rule)
        .on_secondary_press(|s: &mut State, _, _| {
            s.column_picker_open = !s.column_picker_open;
        });
    for (column_index, column) in columns.iter().enumerate() {
        header = header.child(sort_header_button(
            &design,
            match column {
                LibrarySortColumn::Title => "sort-title",
                LibrarySortColumn::Creator => "sort-creator",
                LibrarySortColumn::Date => "sort-date",
                LibrarySortColumn::Publication => "sort-publication",
                LibrarySortColumn::Doi => "sort-doi",
                LibrarySortColumn::Url => "sort-url",
                LibrarySortColumn::Added => "sort-added",
                LibrarySortColumn::Modified => "sort-modified",
            },
            column_label(*column),
            *column,
            s.sort_column,
            s.sort_ascending,
            column_index == 0,
        ));
    }

    let row_count = visible_rows.len();
    let row_h = design.row_height();
    let brief_h = design.scaled(18.0) * 3.0 + 44.0;
    let inline_brief = fieldwork && s.selected_feed.is_none();
    let shared_rows = Arc::new(visible_rows);
    let key_rows = Arc::clone(&shared_rows);
    let height_rows = Arc::clone(&shared_rows);
    let build_rows = Arc::clone(&shared_rows);
    let shared_columns = Arc::new(columns.clone());
    let build_columns = Arc::clone(&shared_columns);
    let mut rows = col().key("items").w_full().growth(GrowthSpec::default());
    if row_count > 0 {
        let mut virtual_rows = rows.virtual_rows(
            row_count,
            row_h,
            move |_: &State, row_index| format!("item-{}", key_rows[row_index].item_index).into(),
            move |s: &State, row_index| {
                let row = build_rows[row_index].clone();
                let row_el = library_row_view(s, &row, row_index, &design, &build_columns, row_h);
                if inline_brief && library_row_has_inline_brief(s, &design, row.item_index) {
                    col()
                        .w_full()
                        .child(row_el.h(row_h))
                        .child(fieldwork_inline_brief(s, row.item_index, &design, brief_h))
                } else {
                    row_el
                }
            },
        );
        if inline_brief {
            virtual_rows = virtual_rows
                .virtual_row_heights(move |s: &State, row_index| {
                    Some(library_row_height(s, &design, &height_rows[row_index]))
                })
                .virtual_row_heights_version((
                    s.selected,
                    s.selection.len(),
                    s.selection.iter().next().copied(),
                    s.selected_workspace,
                    s.selected_feed,
                    design.preset,
                    design.text_scale.to_bits(),
                ));
        }
        rows = virtual_rows;
    }
    if shared_rows.is_empty() {
        let empty_message = if !query.is_empty()
            || advanced_query.is_some()
            || !s.selected_tags.is_empty()
            || s.selected_collection.is_some()
            || s.special_view.is_some()
        {
            tr("No items match this view")
        } else {
            tr("Your library is empty")
        };
        rows = rows.child(
            el().key("empty-items")
                .w_full()
                .h(180.0)
                .center()
                .child(text(empty_message).font(design.body()).color(p.supporting)),
        );
    }
    let mut center = col()
        .key("item-table")
        .grow(1.0)
        .shrink()
        .h_full()
        .min_w(0.0)
        .fill(p.ground);
    if s.advanced_builder_open {
        center = center.child(advanced_search_panel(s, &design));
    }
    if let Some(feed_index) = s.selected_feed {
        center = center.child(feed_entries_pane(s, feed_index, &design));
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
                            let ids = rubber_band_item_ids(s, &design, band[1], band[3]);
                            if !ids.is_empty() {
                                s.selection = ids;
                            }
                        }
                    }
                    Phase::Up => {
                        if let Some(band) = s.rubber_band.take() {
                            if !drag.cancelled() {
                                let ids = rubber_band_item_ids(s, &design, band[1], band[3]);
                                s.selection = ids.clone();
                                let count = ids.len();
                                if count > 1 {
                                    s.status = selected_items(count);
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
                    .fill(p.selected)
                    .border(1.0, p.lead),
            );
        }
        center = center.child(header).child(scroll_col);
    }

    if let Some((title, review, merge_count)) = duplicate_focus {
        center = center.child(
            col()
                .key("duplicate-main-review")
                .w_full()
                .max_h(360.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .padding(12.0)
                .gap(8.0)
                .fill(p.quiet)
                .border_sides([0.0, 0.0, 1.0, 0.0], p.rule)
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .center_y()
                        .child(icon("graph", p.lead, 16.0))
                        .child(
                            text(format!("Duplicate review · {title}"))
                                .font(design.heading())
                                .color(p.ink)
                                .wrap()
                                .grow(1.0),
                        ),
                )
                .child(review)
                .child(
                    action_button(
                        &design,
                        "merge-duplicate",
                        format!("Merge {merge_count} duplicate items"),
                        format!("Merge {merge_count} items"),
                        true,
                    )
                    .on_press(|s: &mut State| merge_selected_duplicate(s)),
                ),
        );
    }
    let workspace_content = s.selected_feed.is_none() && s.selected_workspace.is_some();
    let detail = if s.selected_feed.is_some() {
        feed_entry_detail_pane(s, &design).w_full().h_full()
    } else if let Some(workspace_index) = s.selected_workspace {
        workspace_pane(workspace_index, s, &design)
            .h_full()
            .grow(1.0)
            .min_w(0.0)
    } else {
        detail_pane(s, &design).w_full().h_full()
    };
    let close_inspector: Box<dyn Fn(&mut State)> = match design.preset {
        LayoutPreset::Marginalia => {
            if can_pin_inspector {
                Box::new(|s: &mut State| s.details_visible = false)
            } else {
                Box::new(|s: &mut State| s.details_peek = false)
            }
        }
        LayoutPreset::Register => Box::new(|s: &mut State| s.details_visible = false),
        LayoutPreset::Fieldwork => Box::new(|s: &mut State| s.details_peek = false),
    };
    let inspector_panel_width = if design.preset == LayoutPreset::Register {
        table_width
    } else {
        inspector_w
    };
    let inspector = inspector_panel(
        &design,
        inspector_panel_width,
        detail.clone(),
        move |s: &mut State| close_inspector(s),
    );

    let scope_name = if let Some(index) = s.selected_workspace {
        s.workspaces
            .get(index)
            .map(|workspace| workspace.name.clone())
            .unwrap_or_else(|| tr("Workspace").to_owned())
    } else if let Some(index) = s.selected_collection {
        s.collections
            .get(index)
            .map(|collection| collection.name.clone())
            .unwrap_or_else(|| tr("Collection").to_owned())
    } else if let Some(index) = s.selected_saved_search {
        s.saved_searches
            .get(index)
            .map(|search| search.name.clone())
            .unwrap_or_else(|| tr("Saved search").to_owned())
    } else if let Some(feed_index) = s.selected_feed {
        s.feeds
            .get(feed_index)
            .map(|feed| feed.url.clone())
            .unwrap_or_else(|| tr("Feed").to_owned())
    } else if s.special_view == Some(LibrarySpecialView::Trash) {
        tr("Trash").to_owned()
    } else if s.special_view == Some(LibrarySpecialView::Unfiled) {
        tr("Unfiled Items").to_owned()
    } else if s.special_view == Some(LibrarySpecialView::Duplicates) {
        tr("Duplicate Items").to_owned()
    } else {
        tr("My Library").to_owned()
    };
    let question_text = s
        .selected_workspace
        .and_then(|index| s.workspaces.get(index))
        .and_then(|workspace| workspace.questions.first())
        .map(|question| question.text.clone())
        .filter(|text| !text.trim().is_empty());

    let content = if workspace_content {
        let workspace_el = detail;
        match design.preset {
            LayoutPreset::Fieldwork => {
                let band =
                    fieldwork_context_band(s, &design, &scope_name, question_text.as_deref());
                let mut body = col()
                    .key("library-content")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .fill(p.ground)
                    .child(band)
                    .child(workspace_el.w_full());
                if s.nav_open {
                    body = body.child(nav_drawer(&design, nav_w, collections.clone(), false));
                }
                body
            }
            _ => {
                let mut row_content = row()
                    .key("library-content")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .fill(p.ground);
                if inline_nav {
                    row_content = row_content.child(collections.clone()).child(resize_handle(
                        &design,
                        "nav-resize",
                        tr("Resize navigation"),
                        ResizePane::Nav,
                        nav_w,
                    ));
                }
                row_content = row_content.child(workspace_el);
                if narrow_nav && s.nav_open {
                    row_content =
                        row_content.child(nav_drawer(&design, nav_w, collections.clone(), false));
                }
                row_content
            }
        }
    } else if design.preset == LayoutPreset::Register {
        let mut row_content = row()
            .key("library-content")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .fill(p.ground);
        if inline_nav {
            row_content = row_content.child(collections.clone()).child(resize_handle(
                &design,
                "nav-resize",
                tr("Resize navigation"),
                ResizePane::Nav,
                nav_w,
            ));
        }
        let mut main_col = col()
            .grow(1.0)
            .min_w(0.0)
            .h_full()
            .min_h(0.0)
            .child(center.grow(1.0).min_h(0.0));
        if show_inspector {
            main_col = main_col.child(
                col()
                    .key("record-ledger")
                    .w_full()
                    .h(design.ledger_height())
                    .min_h(0.0)
                    .fill(p.quiet)
                    .border_sides([0.0, 2.0, 0.0, 0.0], p.strong_rule)
                    .child(inspector.h_full()),
            );
        }
        row_content = row_content.child(main_col);
        if narrow_nav && s.nav_open {
            row_content = row_content.child(nav_drawer(&design, nav_w, collections.clone(), false));
        }
        row_content
    } else if design.preset == LayoutPreset::Fieldwork {
        let band = fieldwork_context_band(s, &design, &scope_name, question_text.as_deref());
        let mut row_content = row()
            .key("library-content")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .fill(p.ground)
            .child(center.grow(1.0).min_h(0.0));
        if show_inspector {
            row_content = row_content
                .child(resize_handle(
                    &design,
                    "inspector-resize",
                    tr("Resize details"),
                    ResizePane::Inspector,
                    inspector_w,
                ))
                .child(inspector);
        }
        let mut col_content = col()
            .key("fieldwork-column")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(band)
            .child(row_content);
        if s.nav_open {
            col_content = col_content.child(nav_drawer(&design, nav_w, collections.clone(), false));
        }
        col_content
    } else {
        let mut row_content = row()
            .key("library-content")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .fill(p.ground);
        if inline_nav {
            row_content = row_content.child(collections.clone()).child(resize_handle(
                &design,
                "nav-resize",
                tr("Resize navigation"),
                ResizePane::Nav,
                nav_w,
            ));
        }
        row_content = row_content.child(center);
        if show_inspector {
            row_content = row_content
                .child(resize_handle(
                    &design,
                    "inspector-resize",
                    tr("Resize details"),
                    ResizePane::Inspector,
                    inspector_w,
                ))
                .child(inspector);
        }
        if narrow_nav && s.nav_open {
            row_content = row_content.child(nav_drawer(&design, nav_w, collections.clone(), false));
        }
        row_content
    };

    let mut status_row = row()
        .key("status")
        .w_full()
        .h(28.0)
        .px(16.0)
        .gap(12.0)
        .center_y()
        .fill(p.quiet)
        .border_sides([0.0, 1.0, 0.0, 0.0], p.rule)
        .child(
            text(scope_name.clone())
                .key("scope-label")
                .font(design.label())
                .color(p.ink),
        )
        .child(
            text(format!("{} {}", count_items(row_count), tr("in view")))
                .key("result-count")
                .font(design.numeric())
                .color(p.supporting),
        );
    if !s.selection.is_empty() {
        status_row = status_row.child(
            text(format!("{} {}", s.selection.len(), tr("selected")))
                .key("selection-count")
                .font(design.numeric())
                .color(p.lead),
        );
    }
    if hidden_sort {
        status_row = status_row.child(
            text(format!(
                "Sorted by {} {}",
                column_label(s.sort_column),
                if s.sort_ascending { "↑" } else { "↓" }
            ))
            .key("sort-hidden-indicator")
            .font(design.caption())
            .color(p.muted),
        );
    }
    status_row = status_row.child(el().grow(1.0)).child(
        text(s.status.clone())
            .key("status-text")
            .font(design.caption())
            .color(p.supporting)
            .truncate(),
    );

    let add_hidden = s.toolbar_menu != Some("add");
    let more_hidden = s.toolbar_menu != Some("more");
    let mut root = col()
        .key("library-root")
        .w_full()
        .h_full()
        .fill(p.ground)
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
        .child(status_row)
        .child(item_context_menu_overlay(s, &design))
        .child(collection_context_menu_overlay(s, &design))
        .child(tag_context_menu_overlay(s, &design))
        .child(column_picker_overlay(s, &design));
    if matches!(s.toolbar_menu, Some("add" | "more")) {
        root = root.child(
            el().key("toolbar-menu-scrim")
                .w_full()
                .h_full()
                .absolute(0.0, 0.0)
                .on_press(|s: &mut State| s.toolbar_menu = None),
        );
    }
    root = root
        .child(library_add_panel(s, &design).hidden(add_hidden))
        .child(library_more_panel(s, &design).hidden(more_hidden));
    root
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
    let inset = 16.0f32;
    let pane_count = 1.0 + f32::from(reader.secondary.is_some() as u8);
    let gaps = 12.0 * (pane_count - 1.0);
    let width = (viewport[0] - inset * 2.0 - gaps) / pane_count;
    let height = viewport[1] - inset * 2.0;
    (width.max(50.0), height.max(50.0))
}

pub(crate) fn reader_pane_fit_zoom_for(
    reader: &ReaderState,
    pane_kind: ReaderPane,
    fit_page: bool,
) -> Option<f32> {
    let viewport = reader.viewport_size.get();
    if viewport[0] < 1.0 || viewport[1] < 1.0 {
        return None;
    }
    let (pane_width, pane_height) = reader_pane_viewport(reader, viewport);
    let base_width = PDF_DISPLAY_WIDTH;
    let pane = reader.pane(pane_kind);
    if fit_page {
        let base_height = base_width * pane.page_height / pane.page_width.max(1.0);
        Some(pane_height / base_height.max(1.0))
    } else {
        Some(pane_width / base_width)
    }
}

pub(crate) fn reader_fit_zoom(reader: &ReaderState, fit_page: bool) -> Option<f32> {
    reader_pane_fit_zoom_for(reader, reader.active_pane, fit_page)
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
    set_reader_zoom_with_min(s, zoom, 0.25);
    if let Some(reader) = s.reader.as_mut() {
        reader.active_mut().fit_mode = Some(fit_page);
    }
    persist_reader_view_state(s);
}
