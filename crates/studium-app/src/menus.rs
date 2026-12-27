use super::*;
pub(crate) fn menu_definitions() -> [(
    &'static str,
    &'static str,
    Vec<(&'static str, &'static str)>,
); 4] {
    [
        (
            "file",
            "File",
            vec![
                ("file-new-item", "New Item"),
                ("file-new-note", "New Child Note"),
                ("file-import", "Import PDF…"),
                ("file-import-folder", tr("Import Folder…")),
                ("file-import-clipboard", "Import from Clipboard"),
                ("file-export", "Export Library…"),
                ("file-close-tab", "Close Tab"),
            ],
        ),
        (
            "edit",
            "Edit",
            vec![
                ("edit-undo", "Undo"),
                ("edit-redo", "Redo"),
                ("edit-select-all", "Select All"),
                ("edit-copy-citation", "Copy Citation"),
                ("edit-copy-bibliography", "Copy Bibliography"),
                ("edit-style-apa", tr("Style: APA")),
                ("edit-style-mla", tr("Style: MLA")),
                ("edit-style-chicago", tr("Style: Chicago")),
                ("edit-style-ieee", tr("Style: IEEE")),
                ("edit-duplicate", "Duplicate Item"),
                ("edit-trash", "Move to Trash"),
            ],
        ),
        (
            "view",
            "View",
            vec![
                ("view-advanced-search", "Advanced Search"),
                ("view-unfiled", tr("Unfiled Items")),
                ("view-duplicates", tr("Duplicate Items")),
                ("view-trash", tr("Trash")),
                ("view-zoom-in", "Zoom In"),
                ("view-zoom-out", "Zoom Out"),
                ("view-fit-width", "Fit Width"),
                ("view-fit-page", "Fit Page"),
                ("view-appearance", "Appearance…"),
                ("view-theme-system", "Theme: System"),
                ("view-theme-dark", "Theme: Dark"),
                ("view-theme-light", "Theme: Light"),
            ],
        ),
        (
            "tools",
            "Tools",
            vec![
                ("tools-pdf", "PDF Tools"),
                ("tools-sync", "Sync"),
                ("tools-empty-trash", "Empty Trash"),
            ],
        ),
    ]
}

pub(crate) fn citation_style(s: &State) -> String {
    Store::open(s.db_path.clone())
        .ok()
        .and_then(|store| store.ui_state("citation.style").ok().flatten())
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "apa".to_owned())
}

pub(crate) fn set_citation_style(s: &mut State, style: &str) {
    if let Ok(store) = Store::open(s.db_path.clone()) {
        let _ = store.set_ui_state("citation.style", style);
    }
    s.status = format!("Citation style: {style}");
}

pub(crate) fn menu_command_enabled(s: &State, command: &str) -> bool {
    match command {
        "file-close-tab" => s.reader.is_some() || s.ebook.is_some() || s.pdf_tools.open,
        "edit-undo" => !s.undo_stack.is_empty() && !s.pdf_tools.open,
        "edit-redo" => !s.redo_stack.is_empty() && !s.pdf_tools.open,
        "edit-select-all" | "edit-copy-citation" | "edit-copy-bibliography" => {
            s.reader.is_none() && s.ebook.is_none() && !s.pdf_tools.open && !s.items.is_empty()
        }
        "edit-duplicate" | "edit-trash" => {
            s.reader.is_none() && s.ebook.is_none() && !s.pdf_tools.open && !s.items.is_empty()
        }
        "file-new-note" => {
            s.reader.is_none()
                && s.ebook.is_none()
                && !s.pdf_tools.open
                && s.items.get(s.selected).is_some_and(|item| {
                    !matches!(
                        item.kind,
                        ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
                    )
                })
        }
        "view-advanced-search" | "view-unfiled" | "view-duplicates" => {
            s.reader.is_none() && s.ebook.is_none() && !s.pdf_tools.open
        }
        "view-trash" => !s.pdf_tools.open,
        "view-zoom-in" | "view-zoom-out" | "view-fit-width" | "view-fit-page" => s.reader.is_some(),
        "tools-sync" => !s.syncing,
        "tools-empty-trash" => s.special_view == Some(LibrarySpecialView::Trash),
        _ => true,
    }
}

pub(crate) fn import_clipboard_bibliographic(s: &mut State, text: &str) {
    if text.trim().is_empty() {
        s.status = "Clipboard is empty".to_owned();
        return;
    }
    let Some(library) = state_library_id(s) else {
        s.status = "No library is open".to_owned();
        return;
    };
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library".to_owned();
        return;
    };
    match studium_import::import_bibliographic_text(&mut store, library, text) {
        Ok(Some((format, imported, duplicates))) => {
            if let Ok(mut items) = store.list_items(10_000) {
                if let Ok(mut trashed) = store.list_trash_items(10_000) {
                    items.append(&mut trashed);
                    s.items = items;
                }
            }
            s.child_links = store.child_item_links().unwrap_or_default();
            s.refresh_graph_context();
            let format_name = match format {
                studium_import::BibliographicFormat::Ris => "RIS",
                studium_import::BibliographicFormat::Bibtex => "BibTeX",
                studium_import::BibliographicFormat::CslJson => "CSL JSON",
                studium_import::BibliographicFormat::Csv => "CSV",
                studium_import::BibliographicFormat::Mods => "MODS",
            };
            s.status = if duplicates > 0 {
                format!(
                    "Imported {imported} {format_name} items from clipboard ({duplicates} duplicates skipped)"
                )
            } else {
                format!("Imported {imported} {format_name} items from clipboard")
            };
        }
        Ok(None) => {
            s.status = "Clipboard does not hold bibliographic data".to_owned();
        }
        Err(error) => {
            s.status = format!("Clipboard import failed: {error}");
        }
    }
}

pub(crate) fn run_menu_command(s: &mut State, tx: &mut Tx, command: &str) {
    if !menu_command_enabled(s, command) {
        return;
    }
    match command {
        "file-new-item" => create_library_item(s),
        "file-new-note" => create_child_note_for_selected(s),
        "file-import" => request_pdf_picker(tx),
        "file-import-folder" => request_folder_picker(tx),
        "file-import-clipboard" => {
            tx.read_clipboard(|s: &mut State, content, _tx| {
                let text = content.text().to_owned();
                import_clipboard_bibliographic(s, &text);
            });
        }
        "file-export" => request_library_export(tx),
        "file-close-tab" => {
            if s.pdf_tools.open {
                close_pdf_tools(s);
                s.status = "PDF Tools closed".to_owned();
            } else {
                let active = s
                    .reader
                    .as_ref()
                    .map(|reader| reader.attachment_item_id)
                    .or_else(|| s.ebook.as_ref().map(|ebook| ebook.attachment_item_id));
                if let Some(id) = active {
                    close_reader_tab(s, id);
                }
            }
        }
        "edit-undo" => undo_last(s),
        "edit-redo" => redo_last(s),
        "edit-select-all" => {
            let rows = library_visible_rows(s);
            if rows.len() > 1 {
                s.selection = rows
                    .iter()
                    .filter_map(|row| s.items.get(row.item_index))
                    .map(|item| item.id)
                    .collect();
                s.status = selected_items(s.selection.len());
            }
        }
        "edit-copy-citation" => copy_selected_citation(s, tx, false),
        "edit-copy-bibliography" => copy_selected_citation(s, tx, true),
        "edit-duplicate" => duplicate_selected_item(s),
        "edit-trash" => trash_selected_item(s),
        "view-advanced-search" => {
            s.advanced_builder_open = !s.advanced_builder_open;
            if s.advanced_builder_open {
                seed_advanced_builder_from_quicksearch(s);
            }
        }
        "view-unfiled" => {
            s.special_view = Some(LibrarySpecialView::Unfiled);
            s.selected = 0;
        }
        "view-duplicates" => {
            s.special_view = Some(LibrarySpecialView::Duplicates);
            s.selected = 0;
        }
        "view-trash" => {
            s.special_view = Some(LibrarySpecialView::Trash);
            s.selected = 0;
        }
        "edit-style-apa" => set_citation_style(s, "apa"),
        "edit-style-mla" => set_citation_style(s, "modern-language-association"),
        "edit-style-chicago" => set_citation_style(s, "chicago-author-date"),
        "edit-style-ieee" => set_citation_style(s, "ieee"),
        "view-zoom-in" => {
            let zoom = s
                .reader
                .as_ref()
                .map(|reader| reader.active().zoom.get() + 0.25)
                .unwrap_or(1.0);
            set_active_reader_zoom(s, zoom);
        }
        "view-zoom-out" => {
            let zoom = s
                .reader
                .as_ref()
                .map(|reader| reader.active().zoom.get() - 0.25)
                .unwrap_or(1.0);
            set_active_reader_zoom(s, zoom);
        }
        "view-fit-width" => apply_reader_fit(s, false),
        "view-fit-page" => apply_reader_fit(s, true),
        "view-theme-system" => set_theme_override(s, None),
        "view-theme-dark" => set_theme_override(s, Some(true)),
        "view-theme-light" => set_theme_override(s, Some(false)),
        "view-appearance" => {
            s.settings_open = true;
            s.settings_return_focus = "menu-trigger-2";
            s.toolbar_menu = None;
        }
        "tools-pdf" => {
            if s.pdf_tools.open {
                close_pdf_tools(s);
                s.status = "PDF Tools closed".to_owned();
            } else {
                park_active_reader(s);
                open_pdf_tools(s);
            }
        }
        "tools-sync" => request_sync(s),
        "tools-empty-trash" => empty_trash(s),
        _ => {}
    }
}

pub(crate) fn menu_bar(s: &State, design: &Design) -> El {
    let p = design.palette;
    let mut bar = row()
        .key("menu-bar")
        .w_full()
        .h(28.0)
        .px(6.0)
        .center_y()
        .fill(p.quiet)
        .border_sides([0.0, 0.0, 0.0, 1.0], p.rule);
    for (menu_index, (menu_key, label, _)) in menu_definitions().iter().enumerate() {
        let open = s.open_menu == Some(*menu_key);
        let key = *menu_key;
        bar = bar.child(
            row()
                .key(format!("menu-trigger-{menu_index}"))
                .role("button")
                .label(format!("{} menu", tr(label)))
                .focusable(true)
                .press_on_return()
                .focus_ring(2.0, 2.0, p.focus)
                .w(64.0)
                .h(22.0)
                .center()
                .radius(3.0)
                .fill(if open { p.selected } else { Color::TRANSPARENT })
                .hover(p.inset)
                .on_press(move |s: &mut State| {
                    s.open_menu = if s.open_menu == Some(key) {
                        None
                    } else {
                        Some(key)
                    };
                    s.toolbar_menu = None;
                    s.context_menu = None;
                })
                .child(text(tr(label)).font(design.label()).color(p.ink)),
        );
    }
    bar.child(el().grow(1.0)).child(
        icon_button(
            design,
            "appearance-open",
            tr("Appearance settings"),
            "settings",
            false,
        )
        .h(22.0)
        .w(26.0)
        .on_press(|s: &mut State| {
            s.settings_open = true;
            s.settings_return_focus = "appearance-open";
            s.open_menu = None;
            s.toolbar_menu = None;
        }),
    )
}

pub(crate) fn menu_bar_overlay(s: &State, design: &Design) -> El {
    let Some(open_key) = s.open_menu else {
        return el();
    };
    let p = design.palette;
    let definitions = menu_definitions();
    let Some((menu_index, (_, _, entries))) = definitions
        .iter()
        .enumerate()
        .find(|(_, (key, _, _))| *key == open_key)
    else {
        return el();
    };
    let mut menu_entries: Vec<El> = Vec::new();
    for (command, label) in entries {
        let enabled = menu_command_enabled(s, command);
        let command = *command;
        let checked = match command {
            "view-theme-system" => s.theme_override.is_none(),
            "view-theme-dark" => s.theme_override == Some(true),
            "view-theme-light" => s.theme_override == Some(false),
            _ => false,
        };
        let color = if enabled { p.ink } else { p.muted };
        let mut entry = row()
            .key(format!("menu-entry-{command}"))
            .role(if checked { "menuitemradio" } else { "button" })
            .label(tr(label))
            .focusable(enabled)
            .checked(checked)
            .w_full()
            .h(28.0)
            .px(10.0)
            .center_y()
            .gap(6.0)
            .focus_ring(2.0, -2.0, p.focus);
        if checked {
            entry = entry.child(
                row()
                    .key(format!("menu-check-{command}"))
                    .w(12.0)
                    .h(12.0)
                    .center()
                    .child(icon("check", p.lead, 12.0)),
            );
        } else {
            entry = entry.child(el().w(12.0).h(12.0));
        }
        entry = entry
            .child(text(tr(label)).font(design.body()).color(color))
            .on_press(move |s: &mut State, tx: &mut Tx| {
                if menu_command_enabled(s, command) {
                    s.open_menu = None;
                    run_menu_command(s, tx, command);
                }
            });
        menu_entries.push(entry);
    }
    // anchor below the trigger: bar height 28 plus trigger offsets of 64px per menu
    let x = 6.0 + menu_index as f32 * 64.0;
    el().key("menu-bar-layer")
        .w_full()
        .h_full()
        .absolute(0.0, 0.0)
        .on_press(|s: &mut State| {
            s.open_menu = None;
        })
        .child(
            col()
                .key("menu-bar-dropdown")
                .role("menu")
                .label(tr("Application menu"))
                .absolute(x, 28.0)
                .w(204.0)
                .py(4.0)
                .gap(1.0)
                .radius(5.0)
                .fill(p.quiet)
                .border(1.0, p.strong_rule)
                .shadow(6.0, 16.0, p.shadow)
                .children(menu_entries),
        )
}
