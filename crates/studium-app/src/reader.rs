// Module extracted from main.rs during modularization.
use super::*;

fn reader_menu_item(
    design: &Design,
    key: &'static str,
    label: &'static str,
    visible: &str,
    icon_name: &str,
    active: bool,
) -> El {
    let p = design.palette;
    let icon_color = if active { p.lead } else { p.supporting };
    row()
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
        .fill(if active {
            p.selected
        } else {
            Color::TRANSPARENT
        })
        .hover(p.inset)
        .child(icon(icon_name, icon_color, 15.0))
        .child(text(visible).font(design.body()).color(p.ink))
}

pub(crate) fn reader_overflow_panel(s: &State, design: &Design) -> El {
    let p = design.palette;
    let Some(reader) = s.reader.as_ref() else {
        return el();
    };
    let split = reader.secondary.is_some();
    let read_aloud_pdf = s
        .read_aloud
        .as_ref()
        .map(|state| state.pdf)
        .unwrap_or(false);
    let mut panel = col()
        .key("reader-overflow-menu")
        .role("menu")
        .label(tr("Reader tools"))
        .keeps_text_selection()
        .w(272.0)
        .padding(8.0)
        .gap(2.0)
        .radius(5.0)
        .fill(p.quiet)
        .border(1.0, p.strong_rule)
        .shadow(8.0, 18.0, p.shadow)
        .transition(Transition::none())
        .anchored_fit("reader-more", Side::Bottom, Align::End, 4.0)
        .child(section_heading(design, tr("Layout")))
        .child(
            reader_menu_item(
                design,
                "reader-split",
                if split { "Join panes" } else { "Split view" },
                if split { "Join panes" } else { "Split view" },
                "split",
                split,
            )
            .on_press(|s: &mut State| {
                s.toolbar_menu = None;
                let mut request_secondary = false;
                if let Some(reader) = s.reader.as_mut() {
                    if reader.secondary.is_some() {
                        reader.secondary = None;
                        activate_reader_pane(reader, ReaderPane::Primary);
                        s.secondary_pdf_results.cancel();
                        if s.reader_annotations_visible {
                            s.reader_rail = 2;
                        } else if s.reader_rail == 2 {
                            s.reader_rail = 0;
                        }
                    } else {
                        let fit_mode = reader.active().fit_mode;
                        let mut secondary = PdfPaneState::default();
                        secondary.page = if reader.primary.page_count > 1 {
                            (reader.primary.page + 1).min(reader.primary.page_count - 1)
                        } else {
                            reader.primary.page
                        };
                        secondary.page_count = reader.primary.page_count;
                        secondary.fit_mode = fit_mode;
                        reader.secondary = Some(Box::new(secondary));
                        if let Some(fit_page) = fit_mode {
                            if let Some(zoom) =
                                reader_pane_fit_zoom_for(reader, ReaderPane::Secondary, fit_page)
                            {
                                if let Some(secondary) = reader.secondary.as_deref_mut() {
                                    secondary.zoom.set(zoom.clamp(0.25, 4.0));
                                }
                            }
                        }
                        activate_reader_pane(reader, ReaderPane::Secondary);
                        request_secondary = true;
                    }
                }
                if request_secondary {
                    request_pdf_page(s, ReaderPane::Secondary);
                }
                refit_reader_panes(s);
            }),
        )
        .child(
            reader_menu_item(
                design,
                "reader-focus-mode",
                tr("Focus mode"),
                tr("Focus mode"),
                "fit",
                s.reader_focus_mode,
            )
            .on_press(|s: &mut State, tx: &mut Tx| {
                s.toolbar_menu = None;
                s.open_menu = None;
                let next = !s.reader_focus_mode;
                s.reader_focus_mode = next;
                if next {
                    if let Some(reader) = s.reader.as_mut() {
                        reader.placing_text_annotation = false;
                        reader.ink_tool_active = false;
                        reader.active_ink = None;
                        reader.image_tool_active = false;
                        reader.active_image = None;
                        reader.eraser_tool_active = false;
                        reader.eraser_drag_active = false;
                    }
                    tx.focus("reader-focus-exit", true);
                } else {
                    tx.focus("reader-more", true);
                }
            }),
        )
        .child(
            reader_menu_item(
                design,
                "reader-rotate-left",
                "Rotate left",
                "Rotate left",
                "rotate",
                false,
            )
            .on_press(|s: &mut State| {
                s.toolbar_menu = None;
                request_pdf_rotation(s, 270);
            }),
        )
        .child(
            reader_menu_item(
                design,
                "reader-rotate-right",
                "Rotate right",
                "Rotate right",
                "rotate",
                false,
            )
            .on_press(|s: &mut State| {
                s.toolbar_menu = None;
                request_pdf_rotation(s, 90);
            }),
        )
        .child(el().w_full().h(1.0).fill(p.rule))
        .child(section_heading(design, tr("Tools")))
        .child(
            reader_menu_item(
                design,
                "reader-highlight",
                "Highlight",
                "Highlight",
                "highlight",
                false,
            )
            .on_press(|s: &mut State, tx: &mut Tx| {
                s.toolbar_menu = None;
                create_annotation(s, AnnotationKind::Highlight);
                tx.clear_text_selection();
            }),
        )
        .child(
            reader_menu_item(
                design,
                "reader-underline",
                "Underline",
                "Underline",
                "underline",
                false,
            )
            .on_press(|s: &mut State, tx: &mut Tx| {
                s.toolbar_menu = None;
                create_annotation(s, AnnotationKind::Underline);
                tx.clear_text_selection();
            }),
        )
        .child(
            reader_menu_item(
                design,
                "reader-text-note",
                "Text note",
                "Text note",
                "note",
                reader.placing_text_annotation,
            )
            .on_press(|s: &mut State| {
                s.toolbar_menu = None;
                if let Some(reader) = s.reader.as_mut() {
                    reader.placing_text_annotation = !reader.placing_text_annotation;
                    if reader.placing_text_annotation {
                        reader.ink_tool_active = false;
                        reader.active_ink = None;
                        reader.image_tool_active = false;
                        reader.active_image = None;
                        reader.eraser_tool_active = false;
                        reader.eraser_drag_active = false;
                    }
                }
            }),
        )
        .child(
            reader_menu_item(
                design,
                "reader-ink",
                "Ink",
                if reader.ink_tool_active {
                    "Ink on"
                } else {
                    "Ink"
                },
                "highlight",
                reader.ink_tool_active,
            )
            .on_press(|s: &mut State| {
                s.toolbar_menu = None;
                if let Some(reader) = s.reader.as_mut() {
                    reader.ink_tool_active = !reader.ink_tool_active;
                    if reader.ink_tool_active {
                        reader.placing_text_annotation = false;
                        reader.image_tool_active = false;
                        reader.active_image = None;
                        reader.eraser_tool_active = false;
                        reader.eraser_drag_active = false;
                    } else {
                        reader.active_ink = None;
                    }
                }
            }),
        )
        .child(
            reader_menu_item(
                design,
                "reader-image",
                "Image region",
                if reader.image_tool_active {
                    "Image on"
                } else {
                    "Image region"
                },
                "details",
                reader.image_tool_active,
            )
            .on_press(|s: &mut State| {
                s.toolbar_menu = None;
                if let Some(reader) = s.reader.as_mut() {
                    reader.image_tool_active = !reader.image_tool_active;
                    if reader.image_tool_active {
                        reader.placing_text_annotation = false;
                        reader.ink_tool_active = false;
                        reader.active_ink = None;
                        reader.eraser_tool_active = false;
                        reader.eraser_drag_active = false;
                    } else {
                        reader.active_image = None;
                    }
                }
            }),
        )
        .child(
            reader_menu_item(
                design,
                "reader-eraser",
                "Eraser",
                if reader.eraser_tool_active {
                    "Eraser on"
                } else {
                    "Eraser"
                },
                "close",
                reader.eraser_tool_active,
            )
            .on_press(|s: &mut State| {
                s.toolbar_menu = None;
                if let Some(reader) = s.reader.as_mut() {
                    reader.eraser_tool_active = !reader.eraser_tool_active;
                    if reader.eraser_tool_active {
                        reader.placing_text_annotation = false;
                        reader.ink_tool_active = false;
                        reader.active_ink = None;
                        reader.image_tool_active = false;
                        reader.active_image = None;
                    } else {
                        reader.eraser_drag_active = false;
                    }
                }
            }),
        );
    if !read_aloud_pdf {
        panel = panel.child(
            reader_menu_item(
                design,
                "reader-read-aloud",
                "Read aloud",
                "Read aloud",
                "speech",
                false,
            )
            .on_press(|s: &mut State| {
                s.toolbar_menu = None;
                if s.read_aloud
                    .as_ref()
                    .map(|state| state.pdf)
                    .unwrap_or(false)
                {
                    toggle_read_aloud_pause(s);
                } else {
                    start_pdf_read_aloud(s);
                }
            }),
        );
    }
    panel
}

fn reader_fieldwork_workspace(s: &State) -> Option<usize> {
    s.selected_workspace
        .filter(|index| *index < s.workspaces.len())
        .or_else(|| {
            s.workspaces
                .iter()
                .position(|workspace| {
                    !workspace.reading_queue.is_empty() && !workspace.questions.is_empty()
                })
                .or_else(|| {
                    s.workspaces
                        .iter()
                        .position(|workspace| !workspace.questions.is_empty())
                })
                .or_else(|| (!s.workspaces.is_empty()).then_some(0))
        })
}

fn fieldwork_reader_context(s: &State, design: &Design, workspace_index: usize) -> El {
    let p = design.palette;
    let Some(workspace) = s.workspaces.get(workspace_index) else {
        return el();
    };
    let read = workspace
        .reading_queue
        .iter()
        .filter(|entry| {
            matches!(
                entry.status,
                studium_core::ReadingStatus::Read | studium_core::ReadingStatus::Skimmed
            )
        })
        .count();
    let question = workspace
        .questions
        .iter()
        .find(|question| matches!(question.status, studium_core::ResearchQuestionStatus::Open))
        .or_else(|| workspace.questions.first())
        .map(|question| question.text.clone())
        .filter(|text| !text.trim().is_empty());
    let mut band = row()
        .key("fieldwork-reader-context")
        .w_full()
        .min_h(36.0)
        .px(14.0)
        .py(5.0)
        .gap(10.0)
        .center_y()
        .fill(p.quiet)
        .border_sides([0.0, 0.0, 1.0, 0.0], p.rule)
        .child(icon("workspace", p.lead, 15.0))
        .child(
            text(tr("Research question"))
                .font(design.caption())
                .color(p.muted),
        )
        .child(
            text(question.unwrap_or_else(|| tr("No open research question").to_owned()))
                .key("fieldwork-reader-question")
                .font(design.label())
                .color(p.ink)
                .grow(1.0)
                .truncate(),
        )
        .child(
            text(format!(
                "{} · {} / {} read",
                tr("Reading queue"),
                read,
                workspace.reading_queue.len()
            ))
            .font(design.numeric())
            .color(p.supporting),
        );
    if let Some(subject) = workspace.questions.first() {
        band = band.label(format!("{}: {}", workspace.name, subject.text));
    }
    band
}

fn reader_queue_context(s: &State, design: &Design, workspace_index: usize, item_id: ItemId) -> El {
    let p = design.palette;
    let Some(workspace) = s.workspaces.get(workspace_index) else {
        return el();
    };
    let read = workspace
        .reading_queue
        .iter()
        .filter(|entry| {
            matches!(
                entry.status,
                studium_core::ReadingStatus::Read | studium_core::ReadingStatus::Skimmed
            )
        })
        .count();
    let mut list = col()
        .key("reader-queue-context")
        .w_full()
        .gap(4.0)
        .padding(10.0)
        .border_sides([0.0, 1.0, 0.0, 0.0], p.rule)
        .child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(
                    text(tr("Reading queue"))
                        .font(design.section_label())
                        .color(p.muted)
                        .grow(1.0),
                )
                .child(
                    text(format!("{read} / {}", workspace.reading_queue.len()))
                        .font(design.numeric())
                        .color(p.muted),
                ),
        );
    let mut entries = col()
        .key("reader-queue-list")
        .w_full()
        .gap(2.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .max_h(104.0);
    if workspace.reading_queue.is_empty() {
        entries = entries.child(
            text(tr("No reading queue entries yet."))
                .font(design.caption())
                .color(p.muted),
        );
    }
    for (index, entry) in workspace.reading_queue.iter().enumerate() {
        let status = match entry.status {
            studium_core::ReadingStatus::Queued => "Queued",
            studium_core::ReadingStatus::Reading => "Reading",
            studium_core::ReadingStatus::Skimmed => "Skimmed",
            studium_core::ReadingStatus::Read => "Read",
            studium_core::ReadingStatus::Archived => "Archived",
        };
        let title = s
            .items
            .iter()
            .find(|item| item.id == entry.item_id)
            .map(Item::title)
            .unwrap_or_else(|| tr("Missing item").to_owned());
        let current = entry.item_id == item_id;
        entries = entries.child(
            row()
                .key(format!("reader-queue-entry-{index}"))
                .w_full()
                .h(22.0)
                .gap(5.0)
                .center_y()
                .child(
                    el().w(2.0)
                        .h(14.0)
                        .fill(if current { p.lead } else { Color::TRANSPARENT }),
                )
                .child(
                    text(title)
                        .font(design.caption())
                        .color(if current { p.ink } else { p.supporting })
                        .grow(1.0)
                        .truncate(),
                )
                .child(
                    text(format!("{status} · P{}", entry.priority))
                        .font(design.caption())
                        .color(p.muted),
                ),
        );
    }
    list = list.child(entries);
    list
}

pub(crate) fn reader_view(s: &State, cx: &mut Cx<State>) -> El {
    let design = design_for(s, cx);
    let p = design.palette;
    let accent = p.action;
    let (viewport_w, _viewport_h) = cx.window_size();
    let Some(reader) = s.reader.as_ref() else {
        return el().w_full().h_full();
    };
    let active = reader.active();
    let split = reader.secondary.is_some();
    let focus_mode = s.reader_focus_mode;
    let annotations_present = !reader.document_annotations.is_empty();
    let annotations_visible = s.reader_annotations_visible && annotations_present;
    let narrow_reader = viewport_w < 1040.0 || split;
    let narrow_single = viewport_w < 1040.0 && !split;
    let rail_has_pages = active.page_count > 1;
    let rail_has_outline = !reader.outline.is_empty();
    let rail_has_annotations = narrow_reader && annotations_present;
    let rail_tab = if s.reader_rail == 1 && rail_has_outline {
        1
    } else if s.reader_rail == 2 && rail_has_annotations && annotations_visible {
        2
    } else {
        0
    };
    let split_annotations = split && annotations_visible;
    let annotations_active = annotations_present
        && if split {
            annotations_visible
        } else if narrow_single {
            rail_tab == 2
        } else {
            s.reader_annotations_visible
        };

    let back = icon_text_button(
        &design,
        "reader-back",
        tr("Back to library"),
        "page-prev",
        tr("Library"),
        false,
    )
    .on_press(|s: &mut State| {
        park_active_reader(s);
    });
    let previous = icon_button(
        &design,
        "reader-previous",
        tr("Previous page"),
        "page-prev",
        false,
    )
    .on_press(|s: &mut State| change_reader_page(s, -1));
    let next = icon_button(&design, "reader-next", tr("Next page"), "page-next", false)
        .on_press(|s: &mut State| change_reader_page(s, 1));
    let zoom_out = icon_button(
        &design,
        "reader-zoom-out",
        tr("Zoom out"),
        "zoom-out",
        false,
    )
    .on_press(|s: &mut State, _: &mut Tx| {
        let current = s
            .reader
            .as_ref()
            .map(|reader| reader.active().zoom.get())
            .unwrap_or(1.0);
        let min_zoom = if current < 0.5 { 0.25 } else { 0.5 };
        set_reader_zoom_with_min(s, current - 0.25, min_zoom);
    });
    let zoom_in = icon_button(&design, "reader-zoom-in", tr("Zoom in"), "zoom-in", false).on_press(
        |s: &mut State, _: &mut Tx| {
            let zoom = s
                .reader
                .as_ref()
                .map(|reader| reader.active().zoom.get() + 0.25)
                .unwrap_or(1.0);
            set_active_reader_zoom(s, zoom);
        },
    );
    let fit_width = if viewport_w >= 1040.0 {
        quiet_button(&design, "reader-fit-width", "Fit width", "Fit width")
            .on_press(|s: &mut State, _: &mut Tx| apply_reader_fit(s, false))
    } else {
        icon_button(&design, "reader-fit-width", "Fit width", "fit", false)
            .on_press(|s: &mut State, _: &mut Tx| apply_reader_fit(s, false))
    };
    let fit_page = if viewport_w >= 1040.0 {
        quiet_button(&design, "reader-fit-page", "Fit page", "Fit page")
            .on_press(|s: &mut State, _: &mut Tx| apply_reader_fit(s, true))
    } else {
        icon_button(&design, "reader-fit-page", "Fit page", "fit", false)
            .on_press(|s: &mut State, _: &mut Tx| apply_reader_fit(s, true))
    };
    let title = s
        .items
        .iter()
        .find(|item| item.id == reader.item_id)
        .map(Item::title)
        .unwrap_or_else(|| "PDF reader".to_owned());
    let page_label = if active.page_count == 0 {
        "…".to_owned()
    } else {
        format!("{} / {}", active.page + 1, active.page_count)
    };
    let search_field = text_input(&reader.search, design.body())
        .key("reader-search")
        .label(tr("Find in document"))
        .placeholder(tr("Find in document"), p.muted)
        .single_line()
        .color(p.ink)
        .w(if viewport_w < 1040.0 { 112.0 } else { 148.0 })
        .h(design.control_height())
        .px(8.0)
        .radius(3.0)
        .fill(p.ground)
        .border(1.0, p.rule)
        .focus_border(p.action)
        .on_submit(|s: &mut State, _| request_pdf_document_search(s))
        .on_edit(|s: &mut State| {
            let reader = s
                .reader
                .as_mut()
                .expect("reader search input only exists while a reader is open");
            &mut reader.search
        });
    let search_go = icon_button(
        &design,
        "reader-search-go",
        "Find in document",
        "search",
        false,
    )
    .on_press(|s: &mut State| request_pdf_document_search(s));

    let annotation_count = reader.document_annotations.len();
    let annotations_button = icon_text_button(
        &design,
        "reader-annotations-toggle",
        tr("Annotations"),
        "note",
        if annotation_count > 0 {
            format!("Marks {annotation_count}")
        } else {
            "Marks".to_owned()
        },
        annotations_active,
    )
    .on_press(move |s: &mut State, tx: &mut Tx| {
        let count = s
            .reader
            .as_ref()
            .map(|reader| reader.document_annotations.len())
            .unwrap_or(0);
        if count == 0 {
            s.status = tr("No annotations in this document").to_owned();
            return;
        }
        tx.instant();
        let split_now = s
            .reader
            .as_ref()
            .is_some_and(|reader| reader.secondary.is_some());
        if split_now {
            let next = !s.reader_annotations_visible;
            s.reader_annotations_visible = next;
            if next {
                s.reader_rail = 2;
            } else if s.reader_rail == 2 {
                s.reader_rail = 0;
            }
        } else if viewport_w < 1040.0 {
            if s.reader_rail == 2 && s.reader_annotations_visible {
                s.reader_rail = 0;
            } else {
                s.reader_rail = 2;
                s.reader_annotations_visible = true;
            }
        } else {
            s.reader_annotations_visible = !s.reader_annotations_visible;
        }
    });

    let read_aloud_pdf = s
        .read_aloud
        .as_ref()
        .map(|state| state.pdf)
        .unwrap_or(false);
    let read_aloud_paused = s
        .read_aloud
        .as_ref()
        .map(|state| state.paused)
        .unwrap_or(false);
    let read_aloud_label = if read_aloud_pdf {
        if read_aloud_paused {
            "Resume reading"
        } else {
            "Pause reading"
        }
    } else {
        "Read aloud"
    };
    let read_aloud = icon_text_button(
        &design,
        "reader-read-aloud",
        read_aloud_label,
        "speech",
        read_aloud_label,
        false,
    )
    .on_press(|s: &mut State| {
        if s.read_aloud
            .as_ref()
            .map(|state| state.pdf)
            .unwrap_or(false)
        {
            toggle_read_aloud_pause(s);
        } else {
            start_pdf_read_aloud(s);
        }
    });
    let stop_reading = icon_text_button(
        &design,
        "reader-stop-reading",
        "Stop reading",
        "close",
        "Stop",
        false,
    )
    .on_press(|s: &mut State| stop_read_aloud(s));

    let tool_active = reader.placing_text_annotation
        || reader.ink_tool_active
        || reader.image_tool_active
        || reader.eraser_tool_active;
    let more_button = tool_toggle_button(
        &design,
        "reader-more",
        tr("More reader tools"),
        "more",
        s.toolbar_menu == Some("reader") || tool_active,
    )
    .on_press(|s: &mut State| {
        s.toolbar_menu = if s.toolbar_menu == Some("reader") {
            None
        } else {
            Some("reader")
        };
        s.open_menu = None;
    });

    let mut toolbar = row()
        .key("reader-toolbar")
        .keeps_text_selection()
        .w_full()
        .h(design.control_height() + 24.0)
        .px(12.0)
        .gap(6.0)
        .center_y()
        .fill(p.quiet)
        .border_sides([0.0, 0.0, 0.0, 1.0], p.rule)
        .child(back)
        .child(
            text(title.clone())
                .key("reader-title")
                .role("heading")
                .level(1)
                .font(design.row_title())
                .color(p.ink)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        );
    if split {
        toolbar = toolbar
            .child(
                tool_toggle_button(
                    &design,
                    "reader-focus-primary",
                    tr("Focus left pane"),
                    "page-prev",
                    reader.active_pane == ReaderPane::Primary,
                )
                .w(38.0)
                .child(text("L").font(design.numeric()).color(p.supporting).ml(2.0))
                .on_press(|s: &mut State| {
                    if let Some(reader) = s.reader.as_mut() {
                        activate_reader_pane(reader, ReaderPane::Primary);
                    }
                }),
            )
            .child(
                tool_toggle_button(
                    &design,
                    "reader-focus-secondary",
                    tr("Focus right pane"),
                    "page-next",
                    reader.active_pane == ReaderPane::Secondary,
                )
                .w(38.0)
                .child(text("R").font(design.numeric()).color(p.supporting).ml(2.0))
                .on_press(|s: &mut State| {
                    if let Some(reader) = s.reader.as_mut() {
                        activate_reader_pane(reader, ReaderPane::Secondary);
                    }
                }),
            );
    }
    toolbar = toolbar
        .child(previous)
        .child(
            text(page_label.clone())
                .key("reader-page-position")
                .role("status")
                .label(if active.page_count == 0 {
                    "Page position pending".to_owned()
                } else {
                    format!("Page {} of {}", active.page + 1, active.page_count)
                })
                .font(design.numeric())
                .color(p.supporting),
        )
        .child(next)
        .child(el().w(1.0).h(18.0).fill(p.rule))
        .child(zoom_out)
        .child(
            text(format!("{:.0}%", active.zoom.get() * 100.0))
                .key("reader-zoom-value")
                .font(design.numeric())
                .color(p.supporting),
        )
        .child(zoom_in)
        .child(fit_width)
        .child(fit_page)
        .child(el().w(1.0).h(18.0).fill(p.rule))
        .child(search_field)
        .child(search_go)
        .child(
            quiet_button(
                &design,
                "reader-scroll-mode",
                tr("Toggle scroll mode"),
                if reader.scroll_mode == ReaderScrollMode::Continuous {
                    tr("Continuous")
                } else {
                    tr("Single page")
                },
            )
            .on_press(|s: &mut State| toggle_reader_scroll_mode(s)),
        );
    if reader.searching_document || !reader.document_matches.is_empty() {
        toolbar = toolbar.child(
            row()
                .key("reader-hit-nav")
                .gap(2.0)
                .center_y()
                .child(
                    icon_button(
                        &design,
                        "reader-search-previous",
                        "Previous match",
                        "page-prev",
                        false,
                    )
                    .on_press(|s: &mut State| go_to_previous_search_match(s)),
                )
                .child(
                    icon_button(
                        &design,
                        "reader-search-next",
                        "Next match",
                        "page-next",
                        false,
                    )
                    .on_press(|s: &mut State| go_to_next_search_match(s)),
                ),
        );
    }
    toolbar = toolbar.child(annotations_button);
    if read_aloud_pdf {
        toolbar = toolbar.child(read_aloud).child(stop_reading);
    }
    toolbar = toolbar.child(more_button);
    if focus_mode {
        let exit_focus = quiet_button(
            &design,
            "reader-focus-exit",
            tr("Exit focus mode"),
            tr("Exit focus"),
        )
        .on_press(|s: &mut State, tx: &mut Tx| {
            s.reader_focus_mode = false;
            tx.focus("reader-more", true);
        });
        let focus_prev = icon_button(
            &design,
            "reader-previous",
            tr("Previous page"),
            "page-prev",
            false,
        )
        .on_press(|s: &mut State| change_reader_page(s, -1));
        let focus_next = icon_button(&design, "reader-next", tr("Next page"), "page-next", false)
            .on_press(|s: &mut State| change_reader_page(s, 1));
        toolbar = row()
            .key("reader-toolbar")
            .keeps_text_selection()
            .w_full()
            .h(design.control_height() + 24.0)
            .px(12.0)
            .gap(8.0)
            .center_y()
            .fill(p.quiet)
            .border_sides([0.0, 0.0, 0.0, 1.0], p.rule)
            .child(exit_focus)
            .child(
                text(title.clone())
                    .key("reader-focus-title")
                    .role("heading")
                    .level(1)
                    .font(design.row_title())
                    .color(p.ink)
                    .grow(1.0)
                    .min_w(0.0)
                    .truncate(),
            )
            .child(focus_prev)
            .child(
                text(page_label.clone())
                    .key("reader-page-position")
                    .role("status")
                    .label(if active.page_count == 0 {
                        "Page position pending".to_owned()
                    } else {
                        format!("Page {} of {}", active.page + 1, active.page_count)
                    })
                    .font(design.numeric())
                    .color(p.supporting),
            )
            .child(focus_next)
            .child(
                icon_button(
                    &design,
                    "reader-focus-appearance",
                    tr("Appearance settings"),
                    "settings",
                    false,
                )
                .on_press(|s: &mut State| {
                    s.settings_open = true;
                    s.settings_return_focus = "reader-focus-appearance";
                    s.open_menu = None;
                    s.toolbar_menu = None;
                }),
            );
    }

    let search_match_count = pdf_search_ranges(&active.page_text, &reader.search.text).len();
    let trimmed_query = reader.search.text.trim();
    let status = if let Some(error) = &active.error {
        reader_error_status(error, &reader.path)
    } else if let Some(error) = &reader.search_error {
        format!("Search failed: {error}")
    } else if reader.searching_document {
        "Searching document…".to_owned()
    } else if !trimmed_query.is_empty()
        && reader.document_search_query.as_deref() == Some(trimmed_query)
    {
        let total = reader
            .document_matches
            .values()
            .map(Vec::len)
            .sum::<usize>();
        format!("{total} document matches; {search_match_count} visible here")
    } else if !trimmed_query.is_empty() {
        format!("{search_match_count} visible matches; press Return for document search")
    } else if reader.placing_text_annotation {
        "Click the PDF page to place a text annotation".to_owned()
    } else if reader.ink_tool_active {
        "Drag on the PDF page to draw an ink annotation".to_owned()
    } else if reader.image_tool_active {
        "Drag on the PDF page to mark an image region".to_owned()
    } else if reader.eraser_tool_active {
        "Drag across ink strokes to erase them".to_owned()
    } else if active.loading {
        "Rendering page…".to_owned()
    } else if active.selected_text.is_empty() {
        "Drag to select text. Split mode keeps independent page state per pane.".to_owned()
    } else {
        format!(
            "Selected: {}",
            active.selected_text.chars().take(80).collect::<String>()
        )
    };

    let rail_needed = !split && (rail_has_pages || rail_has_outline || rail_has_annotations);
    let rail_width = reader_rail_display_width(s, &design, viewport_w);
    let register_dock =
        design.preset == LayoutPreset::Register && !narrow_reader && annotations_visible;
    let show_ann_margin = if design.preset == LayoutPreset::Register {
        split_annotations
    } else {
        (annotations_visible && !narrow_reader) || split_annotations
    };
    let ann_margin_w = if show_ann_margin { 276.0 } else { 0.0 };
    let fieldwork_workspace = if design.preset == LayoutPreset::Fieldwork && !split {
        reader_fieldwork_workspace(s)
    } else {
        None
    };
    let rail_total = if rail_needed && !focus_mode {
        rail_width + RESIZE_HANDLE_WIDTH
    } else {
        0.0
    };
    let margin_total = if show_ann_margin && !focus_mode {
        ann_margin_w
    } else {
        0.0
    };
    let viewport_inner_w = (viewport_w - rail_total - margin_total - 32.0).max(0.0);
    let split_pane_width = if split {
        ((viewport_w - margin_total - 32.0 - 12.0) / 2.0).max(120.0)
    } else {
        0.0
    };

    let base_width = PDF_DISPLAY_WIDTH;
    let primary_width = base_width * reader.primary.zoom.get();
    let secondary_width = reader
        .secondary
        .as_ref()
        .map(|pane| base_width * pane.zoom.get());
    let content_width = primary_width + secondary_width.unwrap_or(0.0);
    let continuous_scroll_offset = reader.continuous_scroll_offset.clone();
    let continuous_scroll_source = reader.continuous_scroll_source.clone();
    let pages = {
        let mut pages = row()
            .key("reader-pages")
            .w_full()
            .gap(12.0)
            .justify_center();
        if split {
            pages = pages
                .min_w((split_pane_width * 2.0 + 12.0).max(1.0))
                .h_full()
                .min_h(0.0)
                .items_stretch();
        } else {
            pages = pages
                .min_w(content_width.max(viewport_inner_w).max(1.0))
                .items_start();
        }
        if active.error.is_some() && studium_pdf::pdf_needs_password(&reader.path) {
            pages = pages.child(
                col()
                    .key("pdf-password-prompt")
                    .w(320.0)
                    .gap(8.0)
                    .padding(14.0)
                    .radius(6.0)
                    .fill(p.quiet)
                    .border(1.0, p.rule)
                    .child(
                        text(tr("This PDF is password protected"))
                            .font(design.heading())
                            .color(p.ink),
                    )
                    .child(
                        text_input(&s.pdf_password_input, design.body())
                            .key("pdf-password-input")
                            .label(tr("PDF password"))
                            .placeholder(tr("Password"), p.muted)
                            .secure()
                            .single_line()
                            .color(p.ink)
                            .w_full()
                            .h(design.control_height())
                            .px(8.0)
                            .radius(3.0)
                            .fill(p.ground)
                            .border(1.0, p.rule)
                            .on_edit(|s: &mut State| &mut s.pdf_password_input)
                            .on_submit(|s: &mut State, _| unlock_active_pdf(s)),
                    )
                    .child(
                        action_button(&design, "pdf-unlock", tr("Unlock PDF"), tr("Unlock"), true)
                            .on_press(|s: &mut State| unlock_active_pdf(s)),
                    ),
            );
        }
        if split {
            for pane_kind in [ReaderPane::Primary, ReaderPane::Secondary] {
                if pane_kind == ReaderPane::Secondary && reader.secondary.is_none() {
                    continue;
                }
                let suffix = pane_kind.suffix();
                let content = col()
                    .key(format!("pdf-pane-content-{suffix}"))
                    .min_w(split_pane_width)
                    .items_center()
                    .child(pdf_pane_view(
                        reader,
                        pane_kind,
                        base_width,
                        accent,
                        p.ink,
                        p.supporting,
                        p.rule,
                    ));
                let mut slot = col()
                    .key(format!("pdf-pane-slot-{suffix}"))
                    .w(split_pane_width)
                    .shrink_by(0.0)
                    .h_full()
                    .min_h(0.0)
                    .min_w(0.0)
                    .scroll_xy()
                    .child(content);
                if reader.scroll_mode == ReaderScrollMode::Continuous
                    && reader.active_pane == pane_kind
                {
                    let offset = continuous_scroll_offset.clone();
                    let source = continuous_scroll_source.clone();
                    slot = slot.on_scroll_offset(move |pos: rune::ScrollPos| {
                        offset.set(pos.offset[1]);
                        source.set(match pos.source {
                            rune::ScrollSource::Direct => 1.0,
                            rune::ScrollSource::Momentum => 0.5,
                            _ => 0.0,
                        });
                    });
                }
                pages = pages.child(slot);
            }
        } else {
            pages = pages.child(pdf_pane_view(
                reader,
                ReaderPane::Primary,
                base_width,
                accent,
                p.ink,
                p.supporting,
                p.rule,
            ));
        }
        pages
    };

    let viewport_size = reader.viewport_size.clone();
    let mut viewport = col()
        .key("reader-viewport")
        .w_full()
        .grow(1.0)
        .h_full()
        .min_h(0.0)
        .fill(p.desk)
        .padding(16.0)
        .on_layout(move |s: &mut State, rect: [f32; 4]| {
            if let Some(reader) = s.reader.as_ref() {
                let size = [rect[2], rect[3]];
                if (reader.viewport_size.get()[0] - size[0]).abs() > 0.5
                    || (reader.viewport_size.get()[1] - size[1]).abs() > 0.5
                {
                    viewport_size.set(size);
                    refit_reader_panes(s);
                }
            }
        });
    if !split {
        let offset = continuous_scroll_offset.clone();
        let source = continuous_scroll_source.clone();
        viewport = viewport
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .scroll_xy()
            .on_scroll_offset(move |pos: rune::ScrollPos| {
                offset.set(pos.offset[1]);
                source.set(match pos.source {
                    rune::ScrollSource::Direct => 1.0,
                    rune::ScrollSource::Momentum => 0.5,
                    _ => 0.0,
                });
            });
    }
    let viewport = viewport
        .on_magnify(|s: &mut State, event, _| {
            let factor = (1.0 + event.delta).clamp(0.25, 4.0);
            let zoom = s
                .reader
                .as_ref()
                .map(|reader| reader.active().zoom.get() * factor)
                .unwrap_or(1.0);
            set_active_reader_zoom(s, zoom);
            true
        })
        .child(pages);

    let mut body = row()
        .key("reader-body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .items_stretch();
    if rail_needed && !focus_mode {
        body = body
            .child(reader_rail_panel(
                s,
                reader,
                &design,
                rail_width,
                rail_tab,
                rail_has_pages,
                rail_has_outline,
                rail_has_annotations,
            ))
            .child(resize_handle(
                &design,
                "reader-rail-resize",
                tr("Resize reading rail"),
                ResizePane::ReaderRail,
                rail_width,
            ));
    }
    body = body.child(viewport);
    if show_ann_margin && !focus_mode {
        let mut margin = col()
            .key("reader-annotations-margin")
            .w(ann_margin_w)
            .h_full()
            .min_h(0.0)
            .fill(p.quiet)
            .border_sides([1.0, 0.0, 0.0, 0.0], p.rule);
        if design.preset == LayoutPreset::Fieldwork && !split {
            if let Some(workspace_index) = reader_fieldwork_workspace(s) {
                margin = margin
                    .child(reader_queue_context(
                        s,
                        &design,
                        workspace_index,
                        reader.item_id,
                    ))
                    .child(
                        col()
                            .grow(1.0)
                            .min_h(0.0)
                            .child(annotation_sidebar(s, reader, &design)),
                    );
            } else {
                margin = margin.child(annotation_sidebar(s, reader, &design));
            }
        } else {
            margin = margin.child(annotation_sidebar(s, reader, &design));
        }
        body = body.child(margin);
    }

    let status_row = row()
        .key("reader-status")
        .w_full()
        .h(28.0)
        .px(16.0)
        .gap(12.0)
        .center_y()
        .fill(p.quiet)
        .border_sides([0.0, 1.0, 0.0, 0.0], p.rule)
        .child(
            text(status)
                .key("reader-status-text")
                .font(design.caption())
                .color(p.supporting)
                .grow(1.0)
                .truncate(),
        )
        .child(text(page_label).font(design.numeric()).color(p.muted));

    let menu_open = s.toolbar_menu == Some("reader") && !focus_mode;
    let mut root = col()
        .key("reader-root")
        .w_full()
        .h_full()
        .fill(p.ground)
        .selection_group(true)
        .caret_browsing(true)
        .on_selection_change(|s: &mut State, change, _| {
            let selected_pdf = change.selection().and_then(|selection| {
                [ReaderPane::Primary, ReaderPane::Secondary]
                    .into_iter()
                    .find_map(|pane| {
                        let key = format!("pdf-text-layer-{}", pane.suffix());
                        selection
                            .texts()
                            .iter()
                            .find(|text| text.key() == Some(key.as_str()))
                            .map(|text| (pane, text.range(), text.text().to_owned()))
                    })
            });
            if let Some(reader) = s.reader.as_mut() {
                apply_pdf_selection(reader, selected_pdf);
            }
        })
        .child(toolbar);
    if !focus_mode {
        if let Some(workspace_index) = fieldwork_workspace {
            root = root.child(fieldwork_reader_context(s, &design, workspace_index));
        }
    }
    root = root.child(body);
    if !focus_mode {
        if register_dock {
            root = root.child(annotation_dock(s, reader, &design));
        }
        root = root.child(status_row);
        if menu_open {
            root = root.child(
                el().key("reader-menu-scrim")
                    .w_full()
                    .h_full()
                    .absolute(0.0, 0.0)
                    .on_press(|s: &mut State| s.toolbar_menu = None),
            );
        }
        root = root.child(reader_overflow_panel(s, &design).hidden(!menu_open));
    }
    root
}

pub(crate) fn continuous_pdf_page_view(
    reader: &ReaderState,
    pane_kind: ReaderPane,
    page_number: u32,
    width: f32,
    accent: Color,
    secondary: Color,
    border: Color,
) -> El {
    let pane = reader.pane(pane_kind);
    let suffix = pane_kind.suffix();
    let content = pane.continuous_pages.get(&page_number);
    let page_width = content
        .map(|content| content.page_width)
        .unwrap_or(pane.page_width);
    let page_height = content
        .map(|content| content.page_height)
        .unwrap_or(pane.page_height);
    let ratio = if page_height > 0.0 {
        page_width / page_height
    } else {
        612.0 / 792.0
    };
    let height = width / ratio.max(0.1);
    let is_current = page_number == pane.page;
    let page_key = if is_current {
        format!("pdf-page-{suffix}")
    } else {
        format!("continuous-page-content-{suffix}-{page_number}")
    };
    let text_key = if is_current {
        format!("pdf-text-layer-{suffix}")
    } else {
        format!("pdf-text-layer-{suffix}-{page_number}")
    };
    let empty = PositionedText::new("", Vec::new()).view_box(page_width, page_height);
    let positioned = content.map(|content| &content.positioned).unwrap_or(&empty);
    let bitmap = content.map(|content| &content.bitmap);
    let page_annotations = reader
        .document_annotations
        .iter()
        .filter(|annotation| annotation.page_label == (page_number + 1).to_string())
        .cloned()
        .collect::<Vec<_>>();
    let (highlights, underline_rects) = annotation_visuals(&page_annotations);
    let mut page = el()
        .key(page_key)
        .size(width, height)
        .fill(Color::WHITE)
        .child({
            let mut layer = positioned_text(positioned)
                .key(text_key)
                .w_full()
                .h_full()
                .selection_color(accent.alpha(0.3));
            for highlight in highlights {
                layer = layer.text_highlight(highlight);
            }
            if let Some(content) = content {
                for range in pdf_search_ranges(&content.page_text, &reader.search.text) {
                    layer =
                        layer.text_highlight(TextHighlight::new(range, search_highlight_color()));
                }
            }
            if reader.ink_tool_active || reader.eraser_tool_active || reader.image_tool_active {
                let eraser_active = reader.eraser_tool_active;
                let image_active = reader.image_tool_active;
                let tool = if eraser_active {
                    "eraser"
                } else if image_active {
                    "image"
                } else {
                    "ink"
                };
                let target_key = if is_current {
                    format!("{tool}-target-{suffix}")
                } else {
                    format!("{tool}-target-{suffix}-{page_number}")
                };
                el().key(target_key)
                    .w_full()
                    .h_full()
                    .selection_enabled(false)
                    .cursor(Cursor::Crosshair)
                    .on_drag(move |s: &mut State, drag, _| {
                        if eraser_active {
                            handle_eraser_drag(
                                s,
                                pane_kind,
                                page_number,
                                page_width,
                                page_height,
                                width,
                                height,
                                drag,
                            );
                        } else if image_active {
                            handle_image_drag(
                                s,
                                pane_kind,
                                page_number,
                                page_width,
                                page_height,
                                width,
                                height,
                                drag,
                            );
                        } else {
                            handle_ink_drag(
                                s,
                                pane_kind,
                                page_number,
                                page_width,
                                page_height,
                                width,
                                height,
                                drag,
                            );
                        }
                    })
                    .child(layer)
            } else {
                layer
            }
        });
    if let Some(bitmap) = bitmap {
        page = page.pixels(bitmap);
    } else {
        page = page.child(
            text(format!("Rendering page {}…", page_number + 1))
                .font(type_::LABEL)
                .color(secondary),
        );
    }
    if let Some(shape) = ink_overlay_shape(
        reader,
        pane_kind,
        page_number,
        &page_annotations,
        page_width,
        page_height,
        width,
        height,
    ) {
        let overlay_key = if is_current {
            format!("ink-overlay-{suffix}")
        } else {
            format!("ink-overlay-{suffix}-{page_number}")
        };
        page = page.child(
            canvas(shape)
                .key(overlay_key)
                .absolute(0.0, 0.0)
                .size(width, height),
        );
    }
    if !movable_annotation_tool_active(reader) {
        for (annotation_index, annotation) in page_annotations
            .iter()
            .enumerate()
            .filter(|(_, annotation)| annotation.kind == AnnotationKind::Ink)
        {
            if let Some(region) = ink_move_region(
                annotation,
                pane_kind,
                page_number,
                page_width,
                page_height,
                width,
                height,
                format!("ink-move-{suffix}-{page_number}-{annotation_index}"),
            ) {
                page = page.child(region);
            }
        }
    }
    if reader.placing_text_annotation {
        page = page.child(
            el().key(format!("text-annotation-target-{suffix}-{page_number}"))
                .absolute(0.0, 0.0)
                .size(width, height)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    if let Some(point) = tx.press_point() {
                        create_text_annotation_at(
                            s,
                            pane_kind,
                            page_number,
                            point.x,
                            point.y,
                            width,
                            height,
                        );
                    }
                }),
        );
    }
    for (annotation_index, annotation) in page_annotations.iter().enumerate() {
        if annotation.kind != AnnotationKind::Text {
            continue;
        }
        let Some(x_pdf) = annotation
            .position
            .get("x")
            .and_then(|value| value.as_f64())
        else {
            continue;
        };
        let Some(y_pdf) = annotation
            .position
            .get("y")
            .and_then(|value| value.as_f64())
        else {
            continue;
        };
        let x = x_pdf as f32 / page_width.max(1.0) * width;
        let y = y_pdf as f32 / page_height.max(1.0) * height;
        let marker = el()
            .key(format!(
                "continuous-text-note-{suffix}-{page_number}-{annotation_index}"
            ))
            .absolute((x - 7.0).max(0.0), (y - 7.0).max(0.0))
            .size(14.0, 14.0)
            .center()
            .radius(7.0)
            .fill(annotation_color(annotation, 0xff))
            .child(text("T").font(type_::LABEL).color(Color::WHITE));
        page = page.child(movable_overlay(
            marker,
            !movable_annotation_tool_active(reader),
            annotation.id,
            pane_kind,
            page_number,
            page_width,
            page_height,
            width,
            height,
        ));
        if let Some(content) = annotation
            .text
            .as_ref()
            .filter(|content| !content.trim().is_empty())
        {
            let font_size = 12.0 * width / page_width.max(1.0);
            page = page.child(
                text(content.clone())
                    .key(format!(
                        "continuous-text-content-{suffix}-{page_number}-{annotation_index}"
                    ))
                    .font(TextStyle::new(font_size.max(6.0), 400.0))
                    .color(annotation_color(annotation, 0xff))
                    .absolute(x + 9.0, y - 2.0)
                    .w((200.0 * width / page_width.max(1.0)).min(width)),
            );
        }
    }
    for (annotation_index, (color, rects)) in underline_rects.iter().enumerate() {
        for (rect_index, rect) in rects.iter().enumerate() {
            let x = rect[0] / page_width.max(1.0) * width;
            let y = (rect[1] + rect[3]) / page_height.max(1.0) * height - 2.0;
            let w = (rect[2] / page_width.max(1.0) * width).max(1.0);
            page = page.child(
                el().key(format!(
                    "continuous-underline-{suffix}-{page_number}-{annotation_index}-{rect_index}"
                ))
                .absolute(x, y.max(0.0))
                .size(w, 2.0)
                .fill(*color),
            );
        }
    }
    for (annotation_index, annotation) in page_annotations
        .iter()
        .enumerate()
        .filter(|(_, annotation)| annotation.kind == AnnotationKind::Image)
    {
        let Some(rect) = image_annotation_rect(&annotation.position) else {
            continue;
        };
        let [x, y, rect_width, rect_height] =
            image_rect_display(rect, page_width, page_height, width, height);
        let key = if is_current {
            format!("image-annotation-{suffix}-{annotation_index}")
        } else {
            format!("image-annotation-{suffix}-{page_number}-{annotation_index}")
        };
        let overlay = el()
            .key(key)
            .absolute(x, y)
            .size(rect_width, rect_height)
            .border(
                (3.0 / page_width.max(1.0) * width).max(1.0),
                annotation_color(annotation, 0xff),
            );
        page = page.child(movable_overlay(
            overlay,
            !movable_annotation_tool_active(reader),
            annotation.id,
            pane_kind,
            page_number,
            page_width,
            page_height,
            width,
            height,
        ));
        let resize_movable = !movable_annotation_tool_active(reader);
        if resize_movable {
            page = page.child(annotation_resize_handle(
                resize_movable,
                annotation.id,
                pane_kind,
                page_number,
                page_width,
                page_height,
                width,
                height,
                x,
                y,
                rect_width,
                rect_height,
                format!("image-resize-{suffix}-{page_number}-{annotation_index}"),
            ));
        }
    }
    if let Some(active_image) = reader
        .active_image
        .as_ref()
        .filter(|image| image.pane == pane_kind && image.page == page_number)
    {
        let bounds = normalized_image_rect(active_image.start, active_image.current);
        let rect = [
            bounds[0],
            bounds[1],
            bounds[2] - bounds[0],
            bounds[3] - bounds[1],
        ];
        let [x, y, rect_width, rect_height] =
            image_rect_display(rect, page_width, page_height, width, height);
        page = page.child(
            el().key(format!("active-image-annotation-{suffix}"))
                .absolute(x, y)
                .size(rect_width, rect_height)
                .border(
                    (3.0 / page_width.max(1.0) * width).max(1.0),
                    Color::srgba(0xffd400ff),
                ),
        );
    }
    let frame_key = if is_current {
        format!("pdf-page-frame-{suffix}")
    } else {
        format!("continuous-frame-{suffix}-{page_number}")
    };
    el().key(frame_key)
        .size(width, height)
        .clip_soft(0.0)
        .radius(radius::SM)
        .border(
            if is_current { 2.0 } else { 1.0 },
            if is_current { accent } else { border },
        )
        .child(page)
}

pub(crate) fn continuous_pdf_pane_view(
    reader: &ReaderState,
    pane_kind: ReaderPane,
    width: f32,
    accent: Color,
    text_color: Color,
    secondary: Color,
    border: Color,
) -> El {
    let pane = reader.pane(pane_kind);
    let suffix = pane_kind.suffix();
    let active = reader.active_pane == pane_kind;
    let zoom = pane.zoom.get();
    let width = width * zoom;
    let estimated_height = continuous_page_height(pane, width);
    let continuous = col()
        .key(format!("continuous-pages-{suffix}"))
        .w(width)
        .gap(CONTINUOUS_PAGE_GAP)
        .growth(GrowthSpec::default())
        .virtual_rows(
            pane.page_count as usize,
            estimated_height,
            move |_: &State, page_index| format!("continuous-page-{suffix}-{page_index}").into(),
            move |s: &State, page_index| {
                let Some(reader) = s.reader.as_ref() else {
                    return el();
                };
                continuous_pdf_page_view(
                    reader,
                    pane_kind,
                    page_index as u32,
                    width,
                    accent,
                    secondary,
                    border,
                )
            },
        );

    let mut view = col()
        .key(format!("pdf-pane-{suffix}"))
        .w(width)
        .shrink_by(0.0)
        .gap(6.0);
    if reader.secondary.is_some() {
        view = view.child(
            row()
                .key(format!("pdf-pane-activate-{suffix}"))
                .role("button")
                .label(format!("Focus {} PDF pane", suffix))
                .h(24.0)
                .px(8.0)
                .center_y()
                .radius(radius::SM)
                .fill(if active {
                    accent.alpha(0.18)
                } else {
                    Color::TRANSPARENT
                })
                .on_press(move |s: &mut State| {
                    if let Some(reader) = s.reader.as_mut() {
                        activate_reader_pane(reader, pane_kind);
                    }
                })
                .child(
                    text(if pane.page_count == 0 {
                        format!("{} · page …", suffix)
                    } else {
                        format!("{} · page {} of {}", suffix, pane.page + 1, pane.page_count)
                    })
                    .font(type_::LABEL)
                    .color(if active { text_color } else { secondary }),
                ),
        );
    }
    view.child(continuous)
}

pub(crate) fn pdf_pane_view(
    reader: &ReaderState,
    pane_kind: ReaderPane,
    width: f32,
    accent: Color,
    text_color: Color,
    secondary: Color,
    border: Color,
) -> El {
    if reader.scroll_mode == ReaderScrollMode::Continuous {
        return continuous_pdf_pane_view(
            reader, pane_kind, width, accent, text_color, secondary, border,
        );
    }
    let pane = reader.pane(pane_kind);
    let suffix = pane_kind.suffix();
    let ratio = if pane.page_height > 0.0 {
        pane.page_width / pane.page_height
    } else {
        612.0 / 792.0
    };
    let zoom = pane.zoom.get();
    let width = width * zoom;
    let height = width / ratio.max(0.1);
    let active = reader.active_pane == pane_kind;
    let current_page_number = pane.page;
    let current_page_width = pane.page_width;
    let current_page_height = pane.page_height;

    let mut page = el()
        .key(format!("pdf-page-{suffix}"))
        .size(width, height)
        .fill(Color::WHITE)
        .pixels(&pane.bitmap)
        .child({
            let mut layer = positioned_text(&pane.positioned)
                .key(format!("pdf-text-layer-{suffix}"))
                .w_full()
                .h_full()
                .selection_color(accent.alpha(0.3));
            for highlight in &pane.highlights {
                layer = layer.text_highlight(highlight.clone());
            }
            for range in pdf_search_ranges(&pane.page_text, &reader.search.text) {
                layer = layer.text_highlight(TextHighlight::new(range, search_highlight_color()));
            }
            if reader.ink_tool_active || reader.eraser_tool_active || reader.image_tool_active {
                let eraser_active = reader.eraser_tool_active;
                let image_active = reader.image_tool_active;
                let tool = if eraser_active {
                    "eraser"
                } else if image_active {
                    "image"
                } else {
                    "ink"
                };
                el().key(format!("{tool}-target-{suffix}"))
                    .w_full()
                    .h_full()
                    .selection_enabled(false)
                    .cursor(Cursor::Crosshair)
                    .on_drag(move |s: &mut State, drag, _| {
                        if eraser_active {
                            handle_eraser_drag(
                                s,
                                pane_kind,
                                current_page_number,
                                current_page_width,
                                current_page_height,
                                width,
                                height,
                                drag,
                            );
                        } else if image_active {
                            handle_image_drag(
                                s,
                                pane_kind,
                                current_page_number,
                                current_page_width,
                                current_page_height,
                                width,
                                height,
                                drag,
                            );
                        } else {
                            handle_ink_drag(
                                s,
                                pane_kind,
                                current_page_number,
                                current_page_width,
                                current_page_height,
                                width,
                                height,
                                drag,
                            );
                        }
                    })
                    .child(layer)
            } else {
                layer
            }
        });
    if let Some(shape) = ink_overlay_shape(
        reader,
        pane_kind,
        pane.page,
        &pane.annotations,
        pane.page_width,
        pane.page_height,
        width,
        height,
    ) {
        page = page.child(
            canvas(shape)
                .key(format!("ink-overlay-{suffix}"))
                .absolute(0.0, 0.0)
                .size(width, height),
        );
    }
    if !movable_annotation_tool_active(reader) {
        for (annotation_index, annotation) in pane
            .annotations
            .iter()
            .enumerate()
            .filter(|(_, annotation)| annotation.kind == AnnotationKind::Ink)
        {
            if let Some(region) = ink_move_region(
                annotation,
                pane_kind,
                pane.page,
                pane.page_width,
                pane.page_height,
                width,
                height,
                format!("ink-move-{suffix}-{annotation_index}"),
            ) {
                page = page.child(region);
            }
        }
    }
    if reader.placing_text_annotation {
        page = page.child(
            el().key(format!("text-annotation-target-{suffix}"))
                .absolute(0.0, 0.0)
                .size(width, height)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    if let Some(point) = tx.press_point() {
                        create_text_annotation_at(
                            s,
                            pane_kind,
                            current_page_number,
                            point.x,
                            point.y,
                            width,
                            height,
                        );
                    }
                }),
        );
    }
    for (annotation_index, annotation) in pane.annotations.iter().enumerate() {
        if annotation.kind != AnnotationKind::Text {
            continue;
        }
        let Some(x_pdf) = annotation
            .position
            .get("x")
            .and_then(|value| value.as_f64())
        else {
            continue;
        };
        let Some(y_pdf) = annotation
            .position
            .get("y")
            .and_then(|value| value.as_f64())
        else {
            continue;
        };
        let x = x_pdf as f32 / pane.page_width.max(1.0) * width;
        let y = y_pdf as f32 / pane.page_height.max(1.0) * height;
        let marker = el()
            .key(format!("text-note-{suffix}-{annotation_index}"))
            .absolute((x - 7.0).max(0.0), (y - 7.0).max(0.0))
            .size(14.0, 14.0)
            .center()
            .radius(7.0)
            .fill(annotation_color(annotation, 0xff))
            .child(text("T").font(type_::LABEL).color(Color::WHITE));
        page = page.child(movable_overlay(
            marker,
            !movable_annotation_tool_active(reader),
            annotation.id,
            pane_kind,
            pane.page,
            pane.page_width,
            pane.page_height,
            width,
            height,
        ));
        if let Some(content) = annotation
            .text
            .as_ref()
            .filter(|content| !content.trim().is_empty())
        {
            let font_size = 12.0 * width / pane.page_width.max(1.0);
            page = page.child(
                text(content.clone())
                    .key(format!("text-content-{suffix}-{annotation_index}"))
                    .font(TextStyle::new(font_size.max(6.0), 400.0))
                    .color(annotation_color(annotation, 0xff))
                    .absolute(x + 9.0, y - 2.0)
                    .w((200.0 * width / pane.page_width.max(1.0)).min(width)),
            );
        }
    }
    for (annotation_index, (color, rects)) in pane.underline_rects.iter().enumerate() {
        for (rect_index, rect) in rects.iter().enumerate() {
            let x = rect[0] / pane.page_width.max(1.0) * width;
            let y = (rect[1] + rect[3]) / pane.page_height.max(1.0) * height - 2.0;
            let w = (rect[2] / pane.page_width.max(1.0) * width).max(1.0);
            page = page.child(
                el().key(format!(
                    "underline-{suffix}-{annotation_index}-{rect_index}"
                ))
                .absolute(x, y.max(0.0))
                .size(w, 2.0)
                .fill(*color),
            );
        }
    }
    for (annotation_index, annotation) in pane
        .annotations
        .iter()
        .enumerate()
        .filter(|(_, annotation)| annotation.kind == AnnotationKind::Image)
    {
        let Some(rect) = image_annotation_rect(&annotation.position) else {
            continue;
        };
        let [x, y, rect_width, rect_height] =
            image_rect_display(rect, pane.page_width, pane.page_height, width, height);
        let overlay = el()
            .key(format!("image-annotation-{suffix}-{annotation_index}"))
            .absolute(x, y)
            .size(rect_width, rect_height)
            .border(
                (3.0 / pane.page_width.max(1.0) * width).max(1.0),
                annotation_color(annotation, 0xff),
            );
        page = page.child(movable_overlay(
            overlay,
            !movable_annotation_tool_active(reader),
            annotation.id,
            pane_kind,
            pane.page,
            pane.page_width,
            pane.page_height,
            width,
            height,
        ));
        let resize_movable = !movable_annotation_tool_active(reader);
        if resize_movable {
            page = page.child(annotation_resize_handle(
                resize_movable,
                annotation.id,
                pane_kind,
                pane.page,
                pane.page_width,
                pane.page_height,
                width,
                height,
                x,
                y,
                rect_width,
                rect_height,
                format!("image-resize-{suffix}-{annotation_index}"),
            ));
        }
    }
    if let Some(active_image) = reader
        .active_image
        .as_ref()
        .filter(|image| image.pane == pane_kind && image.page == pane.page)
    {
        let bounds = normalized_image_rect(active_image.start, active_image.current);
        let rect = [
            bounds[0],
            bounds[1],
            bounds[2] - bounds[0],
            bounds[3] - bounds[1],
        ];
        let [x, y, rect_width, rect_height] =
            image_rect_display(rect, pane.page_width, pane.page_height, width, height);
        page = page.child(
            el().key(format!("active-image-annotation-{suffix}"))
                .absolute(x, y)
                .size(rect_width, rect_height)
                .border(
                    (3.0 / pane.page_width.max(1.0) * width).max(1.0),
                    Color::srgba(0xffd400ff),
                ),
        );
    }

    let mut view = col()
        .key(format!("pdf-pane-{suffix}"))
        .w(width)
        .shrink_by(0.0)
        .gap(6.0);
    if reader.secondary.is_some() {
        view = view.child(
            row()
                .key(format!("pdf-pane-activate-{suffix}"))
                .role("button")
                .label(format!("Focus {} PDF pane", suffix))
                .h(24.0)
                .px(8.0)
                .center_y()
                .radius(radius::SM)
                .fill(if active {
                    accent.alpha(0.18)
                } else {
                    Color::TRANSPARENT
                })
                .on_press(move |s: &mut State| {
                    if let Some(reader) = s.reader.as_mut() {
                        activate_reader_pane(reader, pane_kind);
                    }
                })
                .child(
                    text(if pane.page_count == 0 {
                        format!("{} · page …", suffix)
                    } else {
                        format!("{} · page {} of {}", suffix, pane.page + 1, pane.page_count)
                    })
                    .font(type_::LABEL)
                    .color(if active { text_color } else { secondary }),
                ),
        );
    }
    view.child(
        el().key(format!("pdf-page-frame-{suffix}"))
            .size(width, height)
            .clip_soft(0.0)
            .radius(radius::SM)
            .border(
                if active { 2.0 } else { 1.0 },
                if active { accent } else { border },
            )
            .child(page),
    )
}

pub(crate) const THUMBNAIL_CACHE_MARGIN: usize = 24;

pub(crate) fn thumbnail_keep_window(first: usize, end: usize, page_count: usize) -> (usize, usize) {
    (
        first.saturating_sub(THUMBNAIL_CACHE_MARGIN),
        (end + THUMBNAIL_CACHE_MARGIN).min(page_count),
    )
}

pub(crate) fn reader_rail_panel(
    s: &State,
    reader: &ReaderState,
    design: &Design,
    width: f32,
    active_tab: u8,
    has_pages: bool,
    has_outline: bool,
    has_annotations: bool,
) -> El {
    let p = design.palette;
    let tabs = [
        (0u8, "reader-rail-pages", tr("Pages"), "document", has_pages),
        (
            1u8,
            "reader-rail-outline",
            tr("Outline"),
            "queue",
            has_outline,
        ),
        (
            2u8,
            "reader-rail-notes",
            tr("Notes"),
            "note",
            has_annotations,
        ),
    ];
    let mut tab_row = row()
        .key("reader-rail-tabs")
        .role("tablist")
        .w_full()
        .h(34.0)
        .gap(2.0)
        .center_y()
        .padding(4.0)
        .fill(p.quiet)
        .border_sides([0.0, 0.0, 0.0, 1.0], p.rule);
    for (tab, key, label, icon_name, visible) in tabs {
        if !visible {
            continue;
        }
        let selected = active_tab == tab;
        tab_row = tab_row.child(
            row()
                .key(key)
                .role("tab")
                .label(label)
                .checked(selected)
                .focusable(true)
                .press_on_return()
                .focus_ring(2.0, 2.0, p.focus)
                .grow(1.0)
                .h(26.0)
                .px(6.0)
                .center()
                .gap(4.0)
                .radius(3.0)
                .fill(if selected {
                    p.ground
                } else {
                    Color::TRANSPARENT
                })
                .border_sides([0.0, 0.0, 0.0, if selected { 2.0 } else { 0.0 }], p.lead)
                .hover(p.inset)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    s.reader_rail = tab;
                    if tab == 2 {
                        s.reader_annotations_visible = true;
                    }
                    tx.instant();
                })
                .child(icon(
                    icon_name,
                    if selected { p.lead } else { p.supporting },
                    14.0,
                ))
                .child(
                    text(label)
                        .font(design.caption())
                        .color(if selected { p.ink } else { p.supporting })
                        .truncate(),
                ),
        );
    }
    let content = match active_tab {
        1 => outline_sidebar(reader, design),
        2 if has_annotations => annotation_sidebar(s, reader, design),
        _ => thumbnail_sidebar(reader, design, width),
    };
    col()
        .key("reader-rail")
        .w(width)
        .h_full()
        .min_h(0.0)
        .fill(p.quiet)
        .border_sides([0.0, 0.0, 0.0, 1.0], p.rule)
        .child(tab_row)
        .child(
            col()
                .key("reader-rail-content")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(content),
        )
}

pub(crate) fn thumbnail_row(
    s: &State,
    page: u32,
    bitmap_width: f32,
    bitmap_height: f32,
    design: &Design,
) -> El {
    let Some(reader) = s.reader.as_ref() else {
        return el();
    };
    let p = design.palette;
    let selected = page == reader.active().page;
    let mut image = el()
        .size(bitmap_width, bitmap_height)
        .fill(Color::WHITE)
        .border(1.0, if selected { p.lead } else { p.rule });
    if let Some(pixels) = reader.thumbnails.get(&page) {
        image = image.pixels(pixels);
    }
    col()
        .w_full()
        .padding(5.0)
        .gap(3.0)
        .center()
        .radius(3.0)
        .fill(if selected {
            p.selected
        } else {
            Color::TRANSPARENT
        })
        .role("button")
        .label(format!("Go to page {}", page + 1))
        .on_press(move |s: &mut State| go_to_reader_page(s, page))
        .child(image)
        .child(
            text(format!("{}", page + 1))
                .font(design.numeric())
                .color(if selected { p.lead } else { p.muted }),
        )
}

pub(crate) fn thumbnail_visible_range_changed(s: &mut State, range: Range<usize>) {
    let Some((first, end, all_present)) = s.reader.as_ref().map(|reader| {
        let page_count = reader.active().page_count as usize;
        let end = range.end.min(page_count);
        let first = range.start.min(end);
        let all_present = (first..end).all(|page| reader.thumbnails.contains_key(&(page as u32)));
        (first, end, all_present)
    }) else {
        return;
    };
    if let Some(reader) = s.reader.as_mut() {
        reader.thumbnail_visible = (first, end);
    }
    if first >= end || all_present {
        return;
    }
    request_pdf_thumbnails_range(s, first as u32, end.saturating_sub(1) as u32);
}

pub(crate) fn thumbnail_sidebar(reader: &ReaderState, design: &Design, width: f32) -> El {
    let p = design.palette;
    let active = reader.active();
    let page_count = active.page_count as usize;
    let ratio = if active.page_height > 0.0 {
        active.page_width / active.page_height
    } else {
        612.0 / 792.0
    };
    let bitmap_width = (width - 38.0).clamp(64.0, 118.0);
    let bitmap_height = bitmap_width / ratio.max(0.1);
    let row_height = bitmap_height + 34.0;
    let design = *design;
    let mut panel = col()
        .key("reader-thumbnails")
        .w_full()
        .h_full()
        .min_h(0.0)
        .padding(8.0)
        .gap(6.0);
    if page_count == 0 {
        return panel.child(
            text(tr("Rendering thumbnails…"))
                .font(design.caption())
                .color(p.muted),
        );
    }
    let rows = col()
        .key("reader-thumbnail-rows")
        .w_full()
        .gap(4.0)
        .growth(GrowthSpec::default())
        .virtual_rows(
            page_count,
            row_height,
            move |_: &State, page| format!("reader-thumbnail-{page}").into(),
            move |s: &State, page| {
                thumbnail_row(s, page as u32, bitmap_width, bitmap_height, &design)
            },
        )
        .on_visible_rows(|s: &mut State, range| {
            thumbnail_visible_range_changed(s, range);
            false
        });
    panel = panel.child(
        col()
            .key("reader-thumbnails-scroll")
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .grow(1.0)
            .min_h(0.0)
            .child(rows),
    );
    panel
}

pub(crate) fn outline_sidebar(reader: &ReaderState, design: &Design) -> El {
    let p = design.palette;
    let mut panel = col()
        .key("reader-outline")
        .w_full()
        .h_full()
        .min_h(0.0)
        .padding(8.0)
        .gap(2.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    if reader.outline.is_empty() {
        return panel.child(
            text(tr("No outline in this document"))
                .font(design.caption())
                .color(p.muted)
                .padding(4.0),
        );
    }
    for (index, entry) in reader.outline.iter().enumerate() {
        let page = entry.page;
        let selected = page == Some(reader.active().page);
        let mut entry_row = row()
            .key(format!("reader-outline-entry-{index}"))
            .w_full()
            .min_h(28.0)
            .pl((8.0 + entry.depth as f32 * 12.0).min(64.0))
            .pr(6.0)
            .gap(4.0)
            .center_y()
            .radius(3.0)
            .fill(if selected {
                p.selected
            } else {
                Color::TRANSPARENT
            })
            .child(selection_mark(design, selected))
            .child(
                text(entry.title.clone())
                    .font(design.caption())
                    .color(if selected { p.ink } else { p.supporting })
                    .truncate()
                    .grow(1.0),
            );
        if let Some(page) = page {
            entry_row = entry_row
                .role("button")
                .label(format!("Go to {} on page {}", entry.title, page + 1))
                .focusable(true)
                .press_on_return()
                .focus_ring(2.0, 2.0, p.focus)
                .hover(p.inset)
                .on_press(move |s: &mut State| go_to_reader_page(s, page));
        }
        panel = panel.child(entry_row);
    }
    panel
}

pub(crate) fn upsert_document_annotation(reader: &mut ReaderState, annotation: &Annotation) {
    if let Some(existing) = reader
        .document_annotations
        .iter_mut()
        .find(|existing| existing.id == annotation.id)
    {
        *existing = annotation.clone();
    } else {
        reader.document_annotations.push(annotation.clone());
    }
    reader
        .document_annotations
        .sort_by(|left, right| left.sort_index.cmp(&right.sort_index));
}

pub(crate) fn annotation_matches_filter(annotation: &Annotation, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return true;
    }
    [
        annotation.text.as_deref().unwrap_or_default(),
        annotation.comment.as_deref().unwrap_or_default(),
        annotation.page_label.as_str(),
        annotation.color.as_str(),
    ]
    .iter()
    .any(|value| value.to_lowercase().contains(&query))
        || format!("{:?}", annotation.kind)
            .to_lowercase()
            .contains(&query)
}

pub(crate) fn open_reader_annotation(s: &mut State, annotation_id: ItemId) {
    let Some(page) = s
        .reader
        .as_ref()
        .and_then(|reader| {
            reader
                .document_annotations
                .iter()
                .find(|annotation| annotation.id == annotation_id)
        })
        .and_then(|annotation| annotation.page_label.parse::<u32>().ok())
        .and_then(|page| page.checked_sub(1))
    else {
        return;
    };
    go_to_reader_page(s, page);
}

fn annotation_sorted_filtered(reader: &ReaderState) -> Vec<Annotation> {
    let filter_query = reader.annotation_filter.text.clone();
    let mut sorted_annotations = reader.document_annotations.clone();
    match reader.annotation_sort {
        AnnotationSidebarSort::Page => {}
        AnnotationSidebarSort::Kind => sorted_annotations.sort_by(|a, b| {
            format!("{:?}", a.kind)
                .cmp(&format!("{:?}", b.kind))
                .then_with(|| a.sort_index.cmp(&b.sort_index))
        }),
        AnnotationSidebarSort::Color => sorted_annotations.sort_by(|a, b| {
            a.color
                .cmp(&b.color)
                .then_with(|| a.sort_index.cmp(&b.sort_index))
        }),
    }
    sorted_annotations
        .into_iter()
        .filter(|annotation| annotation_matches_filter(annotation, &filter_query))
        .collect()
}

fn annotation_active_index(state: &State, filtered: &[Annotation]) -> Option<usize> {
    filtered
        .iter()
        .position(|annotation| state.annotation_selection.contains(&annotation.id))
        .or_else(|| if filtered.is_empty() { None } else { Some(0) })
}

fn annotation_header(design: &Design, reader: &ReaderState) -> El {
    let p = design.palette;
    let mut header = row()
        .key("reader-annotations-header")
        .w_full()
        .gap(6.0)
        .center_y()
        .child(
            text(tr("Annotations"))
                .role("heading")
                .level(2)
                .font(design.row_title())
                .color(p.ink)
                .grow(1.0),
        )
        .child(
            text(format!("{}", reader.document_annotations.len()))
                .font(design.numeric())
                .color(p.muted),
        );
    if !reader.document_annotations.is_empty() {
        header = header.child(
            row()
                .key("annotations-to-note")
                .role("button")
                .label(tr("Create note from annotations"))
                .focusable(true)
                .press_on_return()
                .focus_ring(2.0, 2.0, p.focus)
                .h(24.0)
                .px(6.0)
                .center()
                .gap(3.0)
                .radius(3.0)
                .fill(p.quiet)
                .hover(p.inset)
                .on_press(|s: &mut State| create_note_from_annotations(s))
                .child(icon("note", p.supporting, 13.0))
                .child(text(tr("Note")).font(design.caption()).color(p.ink)),
        );
    }
    header
}

fn annotation_controls(design: &Design, reader: &ReaderState) -> El {
    let p = design.palette;
    row()
        .key("reader-annotations-controls")
        .w_full()
        .gap(4.0)
        .center_y()
        .child(
            text_input(&reader.annotation_filter, design.body())
                .key("reader-annotation-filter")
                .label(tr("Filter annotations"))
                .placeholder(tr("Filter annotations"), p.muted)
                .single_line()
                .color(p.ink)
                .w_full()
                .h(design.control_height())
                .px(7.0)
                .radius(3.0)
                .fill(p.ground)
                .border(1.0, p.rule)
                .focus_border(p.action)
                .on_edit(|s: &mut State| {
                    let reader = s
                        .reader
                        .as_mut()
                        .expect("annotation filter only exists while a reader is open");
                    &mut reader.annotation_filter
                }),
        )
        .child(
            row()
                .key("annotation-sort-cycle")
                .role("button")
                .label(tr("Cycle annotation sort order"))
                .focusable(true)
                .press_on_return()
                .focus_ring(2.0, 2.0, p.focus)
                .h(design.control_height())
                .w(design.control_height())
                .center()
                .radius(3.0)
                .fill(p.quiet)
                .hover(p.inset)
                .on_press(|s: &mut State| {
                    let reader = s
                        .reader
                        .as_mut()
                        .expect("sort control only exists while a reader is open");
                    reader.annotation_sort = reader.annotation_sort.next();
                })
                .child(icon("sort", p.supporting, 14.0)),
        )
}

fn annotation_empty_state(design: &Design, reader: &ReaderState) -> El {
    let p = design.palette;
    col()
        .key("annotation-empty")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .center()
        .gap(4.0)
        .child(
            text(if reader.document_annotations.is_empty() {
                tr("No annotations in this document")
            } else {
                tr("No annotations match this filter")
            })
            .font(design.body())
            .color(p.supporting),
        )
}

fn annotation_index_scroll(
    design: &Design,
    filtered: &[Annotation],
    active_page: u32,
    fixed_height: Option<f32>,
) -> El {
    let row_height = 46.0;
    let row_annotations = filtered.to_vec();
    let design = *design;
    let rows = col()
        .key("annotation-index-rows")
        .w_full()
        .gap(2.0)
        .growth(GrowthSpec::default())
        .virtual_rows(
            filtered.len(),
            row_height,
            move |_: &State, index| format!("annotation-{index}").into(),
            move |s: &State, index| {
                let Some(annotation) = row_annotations.get(index) else {
                    return el();
                };
                annotation_index_row(s, annotation, index, active_page, &design)
            },
        );
    let mut scroll = col()
        .key("annotation-index-scroll")
        .w_full()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(rows);
    if let Some(height) = fixed_height {
        scroll = scroll.h(height);
    } else {
        scroll = scroll.grow(1.0).min_h(0.0);
    }
    scroll
}

fn annotation_sort_line(design: &Design, reader: &ReaderState, filtered_len: usize) -> El {
    text(format!(
        "{} · {} of {}",
        reader.annotation_sort.label(),
        filtered_len,
        reader.document_annotations.len()
    ))
    .key("annotation-sort-label")
    .font(design.caption())
    .color(design.palette.muted)
}

pub(crate) fn annotation_sidebar(state: &State, reader: &ReaderState, design: &Design) -> El {
    let active = reader.active();
    let filtered = annotation_sorted_filtered(reader);
    let active_index = annotation_active_index(state, &filtered);
    let mut panel = col()
        .key("reader-annotations")
        .w_full()
        .h_full()
        .min_h(0.0)
        .padding(10.0)
        .gap(8.0)
        .child(annotation_header(design, reader))
        .child(annotation_controls(design, reader))
        .child(annotation_sort_line(design, reader, filtered.len()));
    if filtered.is_empty() {
        return panel.child(annotation_empty_state(design, reader));
    }
    let index_height = (filtered.len() as f32 * 46.0).clamp(46.0, 160.0);
    panel = panel.child(annotation_index_scroll(
        design,
        &filtered,
        active.page,
        Some(index_height),
    ));
    if let Some(index) = active_index {
        if let Some(annotation) = filtered.get(index) {
            panel = panel.child(annotation_editor_card(
                state, reader, annotation, index, design,
            ));
        }
    }
    panel
}

pub(crate) fn annotation_dock(state: &State, reader: &ReaderState, design: &Design) -> El {
    let p = design.palette;
    let active = reader.active();
    let filtered = annotation_sorted_filtered(reader);
    let active_index = annotation_active_index(state, &filtered);
    let mut editor_pane = col()
        .key("reader-annotation-editor-pane")
        .w(408.0)
        .h_full()
        .min_h(0.0)
        .padding(10.0)
        .gap(6.0)
        .child(annotation_header(design, reader))
        .child(annotation_controls(design, reader));
    if filtered.is_empty() {
        editor_pane = editor_pane.child(annotation_empty_state(design, reader));
    } else if let Some(index) = active_index {
        if let Some(annotation) = filtered.get(index) {
            editor_pane = editor_pane.child(annotation_editor_card(
                state, reader, annotation, index, design,
            ));
        }
    }
    let mut index_pane = col()
        .key("reader-annotation-index-pane")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .min_h(0.0)
        .padding(10.0)
        .gap(6.0)
        .border_sides([0.0, 0.0, 0.0, 1.0], p.rule)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(
                    text(tr("Marks & notes"))
                        .font(design.section_label())
                        .color(p.muted)
                        .grow(1.0),
                )
                .child(annotation_sort_line(design, reader, filtered.len())),
        );
    if filtered.is_empty() {
        index_pane = index_pane.child(annotation_empty_state(design, reader));
    } else {
        index_pane = index_pane.child(annotation_index_scroll(
            design,
            &filtered,
            active.page,
            None,
        ));
    }
    col()
        .key("reader-note-dock")
        .w_full()
        .h(design.reader_dock_height())
        .min_h(0.0)
        .fill(p.quiet)
        .border_sides([1.0, 0.0, 0.0, 0.0], p.strong_rule)
        .child(
            row()
                .key("reader-annotations")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .items_stretch()
                .child(editor_pane)
                .child(index_pane),
        )
}

fn annotation_index_row(
    state: &State,
    annotation: &Annotation,
    index: usize,
    active_page: u32,
    design: &Design,
) -> El {
    let p = design.palette;
    let annotation_id = annotation.id;
    let selected = state.annotation_selection.contains(&annotation_id);
    let on_active_page = annotation.page_label == (active_page + 1).to_string();
    let excerpt = annotation
        .text
        .clone()
        .unwrap_or_else(|| tr("Annotation").to_owned());
    let excerpt: String = excerpt.chars().take(96).collect();
    let kind_label = format!("{:?}", annotation.kind);
    row()
        .w_full()
        .h(44.0)
        .gap(6.0)
        .center_y()
        .padding(4.0)
        .radius(3.0)
        .fill(if selected { p.selected } else { p.quiet })
        .border(
            1.0,
            if on_active_page {
                p.rule
            } else {
                Color::TRANSPARENT
            },
        )
        .role("button")
        .label(format!("{kind_label} on page {}", annotation.page_label))
        .focusable(true)
        .press_on_return()
        .focus_ring(2.0, 2.0, p.focus)
        .hover(p.inset)
        .on_press(move |s: &mut State, tx: &mut Tx| {
            if tx.mods().cmd {
                if !s.annotation_selection.remove(&annotation_id) {
                    s.annotation_selection.insert(annotation_id);
                }
            } else {
                s.annotation_selection.clear();
                s.annotation_selection.insert(annotation_id);
            }
        })
        .child(
            el().w(3.0)
                .h(30.0)
                .radius(1.0)
                .fill(annotation_color_swatch(&annotation.color, p.rule)),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(
                    text(excerpt)
                        .font(design.caption())
                        .color(if selected { p.ink } else { p.supporting })
                        .truncate(),
                )
                .child(
                    text(format!("{kind_label} · p. {}", annotation.page_label))
                        .font(design.caption())
                        .color(p.muted)
                        .truncate(),
                ),
        )
        .child(
            row()
                .key(format!("annotation-open-{index}"))
                .role("button")
                .label(format!("Open annotation on page {}", annotation.page_label))
                .focusable(true)
                .press_on_return()
                .focus_ring(2.0, 2.0, p.focus)
                .size(24.0, 24.0)
                .center()
                .radius(3.0)
                .hover(p.inset)
                .on_press(move |s: &mut State| open_reader_annotation(s, annotation_id))
                .child(icon("arrow-right", p.muted, 14.0)),
        )
}

fn annotation_color_swatch(color: &str, fallback: Color) -> Color {
    let raw = color.trim().trim_start_matches('#');
    if raw.len() == 6 && raw.chars().all(|c| c.is_ascii_hexdigit()) {
        Color::srgb(u32::from_str_radix(raw, 16).unwrap())
    } else {
        fallback
    }
}

fn annotation_editor_card(
    state: &State,
    reader: &ReaderState,
    annotation: &Annotation,
    index: usize,
    design: &Design,
) -> El {
    let p = design.palette;
    let annotation_id = annotation.id;
    let kind_label = format!("{:?}", annotation.kind);
    let mut card = col()
        .key("annotation-editor")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(7.0)
        .padding(8.0)
        .radius(4.0)
        .fill(p.ground)
        .border(1.0, p.rule)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(
            row()
                .w_full()
                .gap(5.0)
                .center_y()
                .child(
                    text(format!("{kind_label} · page {}", annotation.page_label))
                        .font(design.section_label())
                        .color(p.muted)
                        .grow(1.0),
                )
                .child(
                    el().size(10.0, 10.0)
                        .radius(5.0)
                        .fill(annotation_color_swatch(&annotation.color, p.rule))
                        .border(1.0, p.rule),
                ),
        );
    if annotation.kind == AnnotationKind::Image {
        if let Some((crop_width, crop_height, pixels)) = reader.image_previews.get(&annotation_id) {
            let preview_width = 220.0f32;
            let preview_height =
                preview_width * (*crop_height as f32) / (*crop_width as f32).max(1.0);
            card = card
                .child(
                    el().key(format!("annotation-image-preview-{index}"))
                        .size(preview_width, preview_height.min(180.0))
                        .fill(Color::WHITE)
                        .pixels(pixels)
                        .border(1.0, p.rule),
                )
                .child(
                    row()
                        .key(format!("annotation-image-to-note-{index}"))
                        .role("button")
                        .label(tr("Add image to extracted-images note"))
                        .focusable(true)
                        .press_on_return()
                        .focus_ring(2.0, 2.0, p.focus)
                        .h(24.0)
                        .px(7.0)
                        .center()
                        .radius(3.0)
                        .fill(p.quiet)
                        .hover(p.inset)
                        .on_press(move |s: &mut State| {
                            add_image_annotation_to_note(s, annotation_id)
                        })
                        .child(text(tr("Add to note")).font(design.caption()).color(p.ink)),
                );
        }
    }
    if annotation.kind == AnnotationKind::Text {
        if let Some(edit) = state.annotation_texts.get(&annotation_id) {
            card = card.child(
                text_input(edit, design.body())
                    .key(format!("annotation-text-{index}"))
                    .label(tr("Annotation text"))
                    .placeholder(tr("Text content"), p.muted)
                    .color(p.ink)
                    .w_full()
                    .min_h(48.0)
                    .px(7.0)
                    .py(5.0)
                    .radius(3.0)
                    .fill(p.quiet)
                    .border(1.0, p.rule)
                    .focus_border(p.action)
                    .return_inserts_newline(true)
                    .on_edit(move |s: &mut State| {
                        s.annotation_texts
                            .entry(annotation_id)
                            .or_insert_with(|| TextEdit::new(""))
                    })
                    .on_input_change(move |s: &mut State, _| {
                        persist_annotation_text(s, annotation_id)
                    }),
            );
        }
    }
    if let Some(edit) = state.annotation_comments.get(&annotation_id) {
        card = card.child(
            text_input(edit, design.body())
                .key(format!("annotation-comment-{index}"))
                .label(tr("Annotation comment"))
                .placeholder(tr("Add a comment"), p.muted)
                .color(p.ink)
                .w_full()
                .min_h(64.0)
                .px(7.0)
                .py(5.0)
                .radius(3.0)
                .fill(p.quiet)
                .border(1.0, p.rule)
                .focus_border(p.action)
                .return_inserts_newline(true)
                .on_edit(move |s: &mut State| {
                    s.annotation_comments
                        .entry(annotation_id)
                        .or_insert_with(|| TextEdit::new(""))
                })
                .on_input_change(move |s: &mut State, _| {
                    persist_annotation_comment(s, annotation_id)
                }),
        );
    }
    let mut colors = row()
        .key(format!("annotation-colors-{index}"))
        .w_full()
        .gap(5.0)
        .center_y();
    for (color_name, color_value) in [
        ("yellow", "#ffd400"),
        ("blue", "#2ea8ff"),
        ("green", "#5fb236"),
        ("red", "#e5484d"),
        ("purple", "#a28ae5"),
    ] {
        let selected = annotation.color.eq_ignore_ascii_case(color_value);
        colors = colors.child(
            el().key(format!("annotation-color-{index}-{color_name}"))
                .role("button")
                .label(format!("Set annotation color {color_name}"))
                .checked(selected)
                .focusable(true)
                .press_on_return()
                .focus_ring(2.0, 2.0, p.focus)
                .size(22.0, 22.0)
                .center()
                .radius(11.0)
                .fill(annotation_color_swatch(color_value, p.rule))
                .border(
                    if selected { 2.0 } else { 1.0 },
                    if selected { p.ink } else { p.rule },
                )
                .on_press(move |s: &mut State| set_annotation_color(s, annotation_id, color_value)),
        );
    }
    card = card.child(colors);
    let custom_id = annotation_id;
    card = card.child(
        row()
            .key(format!("annotation-custom-color-row-{index}"))
            .w_full()
            .gap(4.0)
            .center_y()
            .child(
                text_input(
                    &state
                        .annotation_custom_colors
                        .get(&annotation_id)
                        .cloned()
                        .unwrap_or_default(),
                    design.caption(),
                )
                .key(format!("annotation-custom-color-{index}"))
                .label(tr("Custom annotation color"))
                .placeholder("#rrggbb", p.muted)
                .color(p.ink)
                .w(86.0)
                .h(24.0)
                .px(5.0)
                .radius(3.0)
                .fill(p.quiet)
                .border(1.0, p.rule)
                .focus_border(p.action)
                .single_line()
                .on_edit(move |s: &mut State| {
                    s.annotation_custom_colors
                        .entry(custom_id)
                        .or_insert_with(|| TextEdit::new(""))
                })
                .on_submit(move |s: &mut State, _| apply_custom_annotation_color(s, custom_id)),
            )
            .child(
                row()
                    .key(format!("annotation-custom-color-apply-{index}"))
                    .role("button")
                    .label(tr("Apply custom annotation color"))
                    .focusable(true)
                    .press_on_return()
                    .focus_ring(2.0, 2.0, p.focus)
                    .h(24.0)
                    .px(7.0)
                    .center()
                    .radius(3.0)
                    .fill(p.quiet)
                    .hover(p.inset)
                    .on_press(move |s: &mut State| apply_custom_annotation_color(s, custom_id))
                    .child(text(tr("Apply")).font(design.caption()).color(p.ink)),
            ),
    );
    let delete_id = annotation_id;
    card = card.child(
        row().w_full().gap(6.0).center_y().child(
            row()
                .key(format!("annotation-delete-{index}"))
                .role("button")
                .label(tr("Delete annotation"))
                .focusable(true)
                .press_on_return()
                .focus_ring(2.0, 2.0, p.focus)
                .h(26.0)
                .px(8.0)
                .center()
                .gap(4.0)
                .radius(3.0)
                .fill(p.quiet)
                .hover(p.inset)
                .on_press(move |s: &mut State| delete_reader_annotation(s, delete_id))
                .child(icon("trash", p.muted, 13.0))
                .child(text(tr("Delete")).font(design.caption()).color(p.ink)),
        ),
    );
    card
}

pub(crate) fn apply_custom_ebook_color(s: &mut State, annotation_id: ItemId) {
    let Some(editor) = s.annotation_custom_colors.get(&annotation_id) else {
        return;
    };
    let raw = editor.text.trim().trim_start_matches('#').to_owned();
    if raw.len() != 6 || !raw.chars().all(|c| c.is_ascii_hexdigit()) {
        s.status = "Enter a hex color like #ff8800".to_owned();
        return;
    }
    let color = format!("#{}", raw.to_lowercase());
    set_ebook_annotation_color(s, annotation_id, &color);
    s.status = format!("Highlight color set to {color}");
}

pub(crate) fn apply_custom_annotation_color(s: &mut State, annotation_id: ItemId) {
    let Some(editor) = s.annotation_custom_colors.get(&annotation_id) else {
        return;
    };
    let raw = editor.text.trim().trim_start_matches('#').to_owned();
    if raw.len() != 6 || !raw.chars().all(|c| c.is_ascii_hexdigit()) {
        s.status = "Enter a hex color like #ff8800".to_owned();
        return;
    }
    let color = format!("#{}", raw.to_lowercase());
    set_annotation_color(s, annotation_id, &color);
    s.status = format!("Annotation color set to {color}");
}

pub(crate) fn set_annotation_color(s: &mut State, annotation_id: ItemId, color: &str) {
    for target in annotation_action_targets(s, annotation_id) {
        set_annotation_color_one(s, target, color);
    }
}

pub(crate) fn set_annotation_color_one(s: &mut State, annotation_id: ItemId, color: &str) {
    let mut changed = None;
    if let Some(reader) = s.reader.as_mut() {
        if let Some(annotation) = reader
            .document_annotations
            .iter_mut()
            .find(|annotation| annotation.id == annotation_id)
        {
            annotation.color = color.to_owned();
            changed = Some(annotation.clone());
        }
        for pane_kind in [ReaderPane::Primary, ReaderPane::Secondary] {
            if pane_kind == ReaderPane::Secondary && reader.secondary.is_none() {
                continue;
            }
            let pane = reader.pane_mut(pane_kind);
            if let Some(annotation) = pane
                .annotations
                .iter_mut()
                .find(|annotation| annotation.id == annotation_id)
            {
                annotation.color = color.to_owned();
                if changed.is_none() {
                    changed = Some(annotation.clone());
                }
            }
        }
        if let Some(annotation) = changed.as_ref() {
            upsert_document_annotation(reader, annotation);
        }
    }
    let Some(annotation) = changed else {
        return;
    };
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        if !apply_undoable(
            s,
            &mut store,
            studium_core::LibraryCommand::UpsertAnnotation { annotation },
            "annotation edit",
        ) {
            return;
        }
    } else {
        return;
    }
    if let Some(reader) = s.reader.as_mut() {
        for pane_kind in [ReaderPane::Primary, ReaderPane::Secondary] {
            if pane_kind == ReaderPane::Secondary && reader.secondary.is_none() {
                continue;
            }
            let pane = reader.pane_mut(pane_kind);
            let (highlights, underlines) = annotation_visuals(&pane.annotations);
            pane.highlights = highlights;
            pane.underline_rects = underlines;
        }
    }
}

pub(crate) fn persist_annotation_comment(s: &mut State, annotation_id: ItemId) {
    let Some(comment) = s
        .annotation_comments
        .get(&annotation_id)
        .map(|edit| edit.text.clone())
    else {
        return;
    };
    let mut changed = BTreeMap::new();
    if let Some(reader) = s.reader.as_mut() {
        if let Some(annotation) = reader
            .primary
            .annotations
            .iter_mut()
            .find(|annotation| annotation.id == annotation_id)
        {
            annotation.comment = Some(comment.clone());
            changed.insert(annotation.id, annotation.clone());
        }
        if let Some(pane) = reader.secondary.as_deref_mut() {
            if let Some(annotation) = pane
                .annotations
                .iter_mut()
                .find(|annotation| annotation.id == annotation_id)
            {
                annotation.comment = Some(comment.clone());
                changed.insert(annotation.id, annotation.clone());
            }
        }
        if let Some(annotation) = reader
            .document_annotations
            .iter_mut()
            .find(|annotation| annotation.id == annotation_id)
        {
            annotation.comment = Some(comment.clone());
            changed.insert(annotation.id, annotation.clone());
        }
        if let Some(annotation) = changed.get(&annotation_id) {
            upsert_document_annotation(reader, annotation);
        }
    }
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        for annotation in changed.values() {
            apply_undoable(
                s,
                &mut store,
                studium_core::LibraryCommand::UpsertAnnotation {
                    annotation: annotation.clone(),
                },
                "annotation edit",
            );
        }
    }
}

pub(crate) fn persist_annotation_text(s: &mut State, annotation_id: ItemId) {
    let Some(text_content) = s
        .annotation_texts
        .get(&annotation_id)
        .map(|edit| edit.text.clone())
    else {
        return;
    };
    let mut changed = BTreeMap::new();
    if let Some(reader) = s.reader.as_mut() {
        let text_value = if text_content.trim().is_empty() {
            None
        } else {
            Some(text_content.clone())
        };
        for annotation in reader
            .document_annotations
            .iter_mut()
            .chain(reader.primary.annotations.iter_mut())
            .chain(
                reader
                    .secondary
                    .as_deref_mut()
                    .map(|pane| pane.annotations.iter_mut())
                    .into_iter()
                    .flatten(),
            )
        {
            if annotation.id == annotation_id {
                annotation.text = text_value.clone();
                changed.insert(annotation.id, annotation.clone());
            }
        }
    }
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        for annotation in changed.values() {
            apply_undoable(
                s,
                &mut store,
                studium_core::LibraryCommand::UpsertAnnotation {
                    annotation: annotation.clone(),
                },
                "annotation edit",
            );
        }
    }
}

/// The annotations a color/delete action applies to: the whole selection when
/// the acted annotation is part of it, otherwise just the acted annotation.
pub(crate) fn annotation_action_targets(s: &State, annotation_id: ItemId) -> Vec<ItemId> {
    if s.annotation_selection.contains(&annotation_id) && s.annotation_selection.len() > 1 {
        s.annotation_selection.iter().copied().collect()
    } else {
        vec![annotation_id]
    }
}

pub(crate) fn delete_reader_annotation(s: &mut State, annotation_id: ItemId) {
    let targets = annotation_action_targets(s, annotation_id);
    let mut deleted = 0usize;
    let mut inverses = Vec::new();
    for target in targets {
        let Ok(mut store) = Store::open(s.db_path.clone()) else {
            return;
        };
        let command = studium_core::LibraryCommand::DeleteAnnotation {
            annotation_item_id: target,
        };
        let inversion = invert_command(&store, &command);
        if store.apply(command).is_err() {
            continue;
        }
        if let Some(mut inversion) = inversion {
            inverses.append(&mut inversion);
        }
        deleted += 1;
        if let Some(reader) = s.reader.as_mut() {
            remove_annotation_from_pane(&mut reader.primary, target);
            if let Some(pane) = reader.secondary.as_deref_mut() {
                remove_annotation_from_pane(pane, target);
            }
            reader
                .document_annotations
                .retain(|annotation| annotation.id != target);
            reader.image_previews.remove(&target);
        }
        s.items.retain(|item| item.id != target);
        s.child_links.retain(|link| link.child_item_id != target);
        s.annotation_comments.remove(&target);
        s.annotation_texts.remove(&target);
        s.annotation_selection.remove(&target);
    }
    if deleted > 0 {
        s.undo_stack.push(UndoEntry {
            label: if deleted == 1 {
                "annotation deletion".to_owned()
            } else {
                format!("deleting {deleted} annotations")
            },
            inverses,
        });
        s.redo_stack.clear();
    }
    if deleted > 1 {
        s.status = format!("Deleted {deleted} annotations");
    }
}

pub(crate) fn remove_annotation_from_pane(pane: &mut PdfPaneState, annotation_id: ItemId) {
    pane.annotations
        .retain(|annotation| annotation.id != annotation_id);
    let (highlights, underlines) = annotation_visuals(&pane.annotations);
    pane.highlights = highlights;
    pane.underline_rects = underlines;
}

pub(crate) fn apply_pdf_selection(
    reader: &mut ReaderState,
    selected_pdf: Option<(ReaderPane, Range<usize>, String)>,
) {
    for pane in [ReaderPane::Primary, ReaderPane::Secondary] {
        if pane == ReaderPane::Secondary && reader.secondary.is_none() {
            continue;
        }
        let state = reader.pane_mut(pane);
        if selected_pdf
            .as_ref()
            .is_some_and(|(selected, _, _)| *selected == pane)
        {
            let (_, range, text) = selected_pdf.clone().unwrap();
            state.selection_range = Some(range);
            state.selected_text = text;
            reader.active_pane = pane;
        } else {
            state.selection_range = None;
            state.selected_text.clear();
        }
    }
}

pub(crate) fn state_library_id(s: &State) -> Option<studium_core::LibraryId> {
    s.items
        .first()
        .map(|item| item.library_id)
        .or_else(|| {
            s.collections
                .first()
                .map(|collection| collection.library_id)
        })
        .or_else(|| s.saved_searches.first().map(|search| search.library_id))
        .or_else(|| s.feeds.first().map(|feed| feed.library_id))
        .or_else(|| open_store(s).and_then(|store| store.ensure_library("My Library").ok()))
}

pub(crate) fn request_identifier_lookup(s: &mut State) {
    let identifier = s.identifier_input.text.trim().to_owned();
    if identifier.is_empty() {
        s.status = "Enter a DOI, PMID, arXiv id, or ISBN before lookup".to_owned();
        return;
    }
    if identifier.starts_with("http://") || identifier.starts_with("https://") {
        s.status = format!("Importing webpage {identifier}…");
        let db_path = s.db_path.clone();
        s.webpage_import_results
            .request(identifier.clone(), move |url| {
                let (body, meta) =
                    studium_import::fetch_webpage(&url).map_err(|error| error.to_string())?;
                let files_dir = db_path
                    .parent()
                    .unwrap_or_else(|| std::path::Path::new("."))
                    .join("files");
                let snapshot_target =
                    files_dir.join(format!("snapshot-{}.html", uuid::Uuid::now_v7()));
                let snapshot = std::fs::create_dir_all(&files_dir)
                    .and_then(|()| std::fs::write(&snapshot_target, body.as_bytes()))
                    .ok()
                    .map(|()| snapshot_target);
                let pdf = meta.pdf_url.as_ref().and_then(|pdf_url| {
                    let target = files_dir.join(format!("web-{}.pdf", uuid::Uuid::now_v7()));
                    if pdf_url.starts_with("http") {
                        studium_import::download_pdf(pdf_url, &target)
                            .ok()
                            .and_then(|_| studium_import::prepare_pdf_import(&target).ok())
                    } else {
                        None
                    }
                });
                Ok((url, meta, pdf, snapshot))
            });
        return;
    }
    s.status = format!("Looking up {identifier}…");
    s.identifier_lookup_results
        .request(identifier, |identifier| {
            lookup_identifier_background(identifier)
        });
}

pub(crate) fn apply_webpage_import(
    s: &mut State,
    result: Result<
        (
            String,
            studium_import::WebpageMetadata,
            Option<PreparedPdfImport>,
            Option<PathBuf>,
        ),
        String,
    >,
) -> bool {
    let (url, meta, prepared_pdf, snapshot_path) = match result {
        Ok(pair) => pair,
        Err(error) => {
            s.status = format!("Webpage import failed: {error}");
            return true;
        }
    };
    if let Some(existing) = s.items.iter().find(|item| {
        item.fields
            .get("url")
            .map(|value| value.as_text() == url)
            .unwrap_or(false)
    }) {
        s.status = format!("'{}' is already in the library", existing.title());
        return true;
    }
    let Some(library_id) = state_library_id(s) else {
        s.status = "Could not determine library for webpage import".to_owned();
        return true;
    };
    let item = match studium_import::item_from_webpage_metadata(library_id, &url, &meta) {
        Ok(item) => item,
        Err(error) => {
            s.status = format!("Webpage metadata was invalid: {error}");
            return true;
        }
    };
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library".to_owned();
        return true;
    };
    if store
        .apply(studium_core::LibraryCommand::CreateItem { item: item.clone() })
        .is_err()
    {
        s.status = "Could not save webpage item".to_owned();
        return true;
    }
    let title = item.title();
    let mut attached_pdf = false;
    if let Some(prepared) = prepared_pdf {
        if let Ok(mut store) = Store::open(s.db_path.clone()) {
            if let Ok((attachment_item, _attachment)) =
                studium_import::attach_pdf_to_item(&mut store, &item, prepared)
            {
                s.child_links.push(ChildItemLink {
                    parent_item_id: item.id,
                    child_item_id: attachment_item.id,
                    kind: studium_core::ChildItemKind::Attachment,
                });
                s.items.push(attachment_item);
                attached_pdf = true;
            }
        }
    }
    let mut attached_snapshot = false;
    if let Some(snapshot_path) = snapshot_path {
        if let Ok(mut store) = Store::open(s.db_path.clone()) {
            if let Ok((snapshot_item, _snapshot)) = studium_import::persist_snapshot_attachment(
                &mut store,
                &item,
                &snapshot_path,
                &format!("Snapshot of {title}"),
            ) {
                s.child_links.push(ChildItemLink {
                    parent_item_id: item.id,
                    child_item_id: snapshot_item.id,
                    kind: studium_core::ChildItemKind::Attachment,
                });
                s.items.push(snapshot_item);
                attached_snapshot = true;
            }
        }
    }
    s.items.insert(0, item);
    s.selected = 0;
    s.selected_workspace = None;
    s.selected_collection = None;
    s.selected_saved_search = None;
    s.special_view = None;
    s.identifier_input = TextEdit::default();
    s.refresh_graph_context();
    s.status = match (attached_pdf, attached_snapshot) {
        (true, true) => format!("Imported '{title}' with PDF and snapshot"),
        (true, false) => format!("Imported '{title}' with its PDF"),
        (false, true) => format!("Imported '{title}' with a snapshot"),
        (false, false) => format!("Imported '{title}' from webpage"),
    };
    true
}

pub(crate) fn lookup_identifier_background(identifier: String) -> Result<ExternalWork, String> {
    if let Some(isbn) = studium_import::detect_isbn(&identifier) {
        if let Some(book) = studium_import::fetch_openlibrary_book("https://openlibrary.org", &isbn)
            .map_err(|error| error.to_string())?
        {
            return Ok(studium_import::external_work_from_book(&book));
        }
        return Err(format!("no book matched ISBN '{isbn}'"));
    }
    let client = OpenAlexClient::default();
    work_by_identifier(&client, &identifier)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("no scholarly work matched '{identifier}'"))
}

pub(crate) fn request_pdf_imports(s: &mut State, paths: Vec<PathBuf>) {
    if paths.is_empty() {
        return;
    }
    s.status = if paths.len() == 1 {
        format!("Importing {}…", paths[0].display())
    } else {
        format!("Importing {} PDFs…", paths.len())
    };
    s.pdf_import_results.request(paths, |paths| {
        paths
            .into_iter()
            .map(|path| prepare_pdf_import(&path).map_err(|error| error.to_string()))
            .collect()
    });
}

pub(crate) fn apply_pdf_import_results(
    s: &mut State,
    results: Vec<Result<PreparedPdfImport, String>>,
) -> bool {
    let count = results.len();
    let mut changed = false;
    for result in results {
        changed |= apply_pdf_import(s, result);
    }
    if count > 1 {
        s.status = format!("Processed {count} PDF imports; latest: {}", s.status);
    }
    changed
}

pub(crate) fn apply_pdf_import(s: &mut State, result: Result<PreparedPdfImport, String>) -> bool {
    let prepared = match result {
        Ok(prepared) => prepared,
        Err(error) => {
            s.status = format!("PDF import failed: {error}");
            return true;
        }
    };
    let title = prepared.title.clone();
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library for PDF import".to_owned();
        return true;
    };
    let Some(library) = s
        .items
        .first()
        .map(|item| item.library_id)
        .or_else(|| store.ensure_library("My Library").ok())
    else {
        s.status = "Could not determine library for PDF import".to_owned();
        return true;
    };
    match persist_pdf_import(&mut store, library, prepared) {
        Ok(PdfImportOutcome::Imported {
            parent_item,
            attachment_item,
            attachment,
        }) => {
            let parent_id = parent_item.id;
            let attachment_item_id = attachment_item.id;
            s.items.push(parent_item);
            s.items.push(attachment_item);
            s.child_links.push(ChildItemLink {
                child_item_id: attachment_item_id,
                parent_item_id: parent_id,
                kind: studium_core::ChildItemKind::Attachment,
            });
            if let Some(collection_index) = s.selected_collection {
                if let Some(collection) = s.collections.get(collection_index) {
                    let _ = store.apply(studium_core::LibraryCommand::MoveItemToCollection {
                        item_id: parent_id,
                        collection_id: collection.id,
                    });
                }
            }
            s.selected = s
                .items
                .iter()
                .position(|item| item.id == parent_id)
                .unwrap_or(0);
            s.refresh_graph_context();
            s.status = format!("Imported '{title}' ({})", attachment.path);
        }
        Ok(PdfImportOutcome::Duplicate { .. }) => {
            s.status = format!("Skipped duplicate PDF '{title}'");
        }
        Err(error) => {
            s.status = format!("PDF import failed: {error}");
        }
    }
    true
}

pub(crate) fn apply_identifier_lookup(s: &mut State, result: Result<ExternalWork, String>) -> bool {
    let work = match result {
        Ok(work) => work,
        Err(error) => {
            s.status = format!("Identifier lookup failed: {error}");
            return true;
        }
    };
    if let Some(doi) = &work.doi {
        if let Some(existing) = s.items.iter().find(|item| {
            item.fields
                .get("DOI")
                .or_else(|| item.fields.get("doi"))
                .map(|value| value.as_text().eq_ignore_ascii_case(doi))
                .unwrap_or(false)
        }) {
            s.status = format!("'{}' is already in the library", existing.title());
            return true;
        }
    }
    let Some(library_id) = state_library_id(s) else {
        s.status = "Could not determine library for identifier import".to_owned();
        return true;
    };
    let item = match item_from_external_work(library_id, &work) {
        Ok(item) => item,
        Err(error) => {
            s.status = format!("Identifier metadata was invalid: {error}");
            return true;
        }
    };
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library".to_owned();
        return true;
    };
    if store
        .apply(studium_core::LibraryCommand::CreateItem { item: item.clone() })
        .is_err()
        || store.upsert_external_work(&work).is_err()
        || store.link_external_work(item.id, &work.id).is_err()
    {
        s.status = "Could not save looked-up item".to_owned();
        return true;
    }
    let title = item.title();
    s.items.insert(0, item);
    s.selected = 0;
    s.selected_workspace = None;
    s.selected_collection = None;
    s.selected_saved_search = None;
    s.special_view = None;
    s.identifier_input = TextEdit::default();
    s.refresh_graph_context();
    s.status = format!("Imported '{title}' from identifier");
    true
}

pub(crate) fn request_item_enrichment(s: &mut State) {
    if s.enriching_item.is_some() {
        return;
    }
    let Some(item) = s.items.get(s.selected) else {
        return;
    };
    if matches!(
        item.kind,
        ItemKind::Attachment | ItemKind::Annotation | ItemKind::Note
    ) {
        s.status = "Select a bibliographic item before discovery".to_owned();
        return;
    }
    let item_id = item.id;
    s.enriching_item = Some(item_id);
    s.status = "Discovering related research…".to_owned();
    s.enrichment_results
        .request((s.db_path.clone(), item_id), |(db, item_id)| {
            enrich_item_background(db, item_id)
        });
}

pub(crate) fn enrich_item_background(
    db: PathBuf,
    item_id: ItemId,
) -> Result<ItemEnrichment, String> {
    let mut store = Store::open(db).map_err(|error| error.to_string())?;
    let item = store
        .item(item_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "item no longer exists".to_owned())?;
    let client = OpenAlexClient::default();
    let enrichment = enrich_item_metadata(&client, &item, 8)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("OpenAlex had no match for '{}'", item.title()))?;
    let work = enrichment.work;
    store
        .upsert_external_work(&work)
        .map_err(|error| error.to_string())?;
    store
        .link_external_work(item_id, &work.id)
        .map_err(|error| error.to_string())?;
    let discovered_count = enrichment.discovered.len();
    for referenced in enrichment.discovered {
        store
            .upsert_external_work(&referenced)
            .map_err(|error| error.to_string())?;
        store
            .link_external_work(item_id, &referenced.id)
            .map_err(|error| error.to_string())?;
    }
    if work.is_retracted {
        let fields = [(
            "retracted".to_owned(),
            MetadataValue::Text("true".to_owned()),
        )]
        .into_iter()
        .collect();
        let _ = store.apply(studium_core::LibraryCommand::UpdateItemFields { item_id, fields });
    }
    let is_retracted = work.is_retracted;
    Ok(ItemEnrichment {
        item_id,
        work_title: work.title,
        discovered_count,
        discovery_failures: enrichment.discovery_failures,
        is_retracted,
    })
}

pub(crate) fn apply_item_enrichment(s: &mut State, result: Result<ItemEnrichment, String>) -> bool {
    match result {
        Ok(result) => {
            if s.enriching_item == Some(result.item_id) {
                s.enriching_item = None;
            }
            s.status = format!(
                "Matched '{}'; cached {} related works",
                result.work_title, result.discovered_count
            );
            if result.is_retracted {
                reload_item_state(s, result.item_id);
                s.status
                    .push_str(" — warning: this work has been retracted");
            }
            if result.discovery_failures > 0 {
                s.status.push_str(&format!(
                    " ({} discovery failures)",
                    result.discovery_failures
                ));
            }
            if s.items
                .get(s.selected)
                .is_some_and(|item| item.id == result.item_id)
            {
                s.refresh_graph_context();
            }
        }
        Err(error) => {
            s.enriching_item = None;
            s.status = format!("Discovery failed: {error}");
        }
    }
    true
}

pub(crate) fn request_pdf_document_search(s: &mut State) {
    let Some((path, item_id, query)) = s.reader.as_ref().map(|reader| {
        (
            reader.path.clone(),
            reader.item_id,
            reader.search.text.trim().to_owned(),
        )
    }) else {
        return;
    };
    if query.is_empty() {
        if let Some(reader) = s.reader.as_mut() {
            reader.searching_document = false;
            reader.document_search_query = None;
            reader.document_matches.clear();
            reader.search_error = None;
        }
        return;
    }
    if let Some(reader) = s.reader.as_mut() {
        reader.searching_document = true;
        reader.search_error = None;
    }
    s.pdf_search_results
        .request((path, item_id, query), |(path, item_id, query)| {
            search_pdf_document(path, item_id, query)
        });
}

pub(crate) fn search_pdf_document(
    path: PathBuf,
    item_id: ItemId,
    query: String,
) -> Result<PdfDocumentSearch, String> {
    let mut engine = PdfiumEngine;
    let page_count = engine
        .page_count(&path)
        .map_err(|error| error.to_string())?;
    let mut matches = BTreeMap::new();
    for page in 0..page_count {
        let Ok(glyphs) = engine.extract_text_positions(&path, page) else {
            continue;
        };
        let text = glyphs
            .iter()
            .map(|glyph| glyph.character)
            .collect::<String>();
        let page_matches = pdf_search_ranges(&text, &query);
        if !page_matches.is_empty() {
            matches.insert(page, page_matches);
        }
    }
    Ok(PdfDocumentSearch {
        item_id,
        query,
        matches,
    })
}

pub(crate) fn prepare_pdf_page_navigation(
    reader: &mut ReaderState,
    db: PathBuf,
    pane_kind: ReaderPane,
    page: u32,
) -> Option<bool> {
    let attachment_item_id = reader.attachment_item_id;
    let continuous = reader.scroll_mode == ReaderScrollMode::Continuous;
    let pane = reader.pane_mut(pane_kind);
    if pane.page_count == 0 || page >= pane.page_count || pane.page == page {
        return None;
    }
    pane.page = page;
    pane.error = None;
    pane.selection_range = None;
    pane.selected_text.clear();
    let copied = continuous && copy_continuous_page_into_pane(pane, page);
    if copied {
        pane.annotations = load_page_annotation_models(db, attachment_item_id, page);
        let (highlights, underlines) = annotation_visuals(&pane.annotations);
        pane.highlights = highlights;
        pane.underline_rects = underlines;
    }
    pane.loading = !copied;
    Some(!copied)
}

pub(crate) fn go_to_search_match(s: &mut State, direction: i32) {
    let Some((pane_kind, current_page, pages)) = s.reader.as_ref().and_then(|reader| {
        let query = reader.search.text.trim();
        if reader.document_search_query.as_deref() != Some(query)
            || reader.document_matches.is_empty()
        {
            return None;
        }
        Some((
            reader.active_pane,
            reader.active().page,
            reader.document_matches.keys().copied().collect::<Vec<_>>(),
        ))
    }) else {
        return;
    };
    let target_page = if direction < 0 {
        pages
            .iter()
            .rev()
            .copied()
            .find(|page| *page < current_page)
            .or_else(|| pages.last().copied())
    } else {
        pages
            .iter()
            .copied()
            .find(|page| *page > current_page)
            .or_else(|| pages.first().copied())
    };
    let Some(target_page) = target_page else {
        return;
    };
    let navigation = s.reader.as_mut().and_then(|reader| {
        prepare_pdf_page_navigation(reader, s.db_path.clone(), pane_kind, target_page)
    });
    if let Some(needs_render) = navigation {
        if needs_render {
            request_pdf_page(s, pane_kind);
        } else {
            request_continuous_fill(s);
        }
        persist_reader_view_state(s);
    }
}

pub(crate) fn go_to_next_search_match(s: &mut State) {
    go_to_search_match(s, 1);
}

pub(crate) fn go_to_previous_search_match(s: &mut State) {
    go_to_search_match(s, -1);
}

pub(crate) fn pdf_read_aloud_utterances(
    path: &std::path::Path,
    page: u32,
    page_count: u32,
) -> Vec<String> {
    let mut engine = PdfiumEngine;
    let last = (page + 24).min(page_count.saturating_sub(1));
    let mut utterances = Vec::new();
    for index in page..=last {
        if let Ok(text) = engine.extract_text(path, index) {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                utterances.push(trimmed.chars().take(30_000).collect::<String>());
            }
        }
    }
    utterances
}

pub(crate) fn speak_utterances(s: &mut State, utterances: &[String]) -> bool {
    if s.speech.is_none() {
        s.speech = Some(rune::Speech::new());
    }
    let Some(speech) = s.speech.as_ref() else {
        return false;
    };
    if !speech.is_available() {
        return false;
    }
    speech.stop();
    let mut iter = utterances.iter();
    if let Some(first) = iter.next() {
        speech.speak(first.clone(), &rune::SpeechOptions::new());
    }
    for rest in iter {
        speech.enqueue(rest.clone(), &rune::SpeechOptions::new());
    }
    true
}

pub(crate) fn start_pdf_read_aloud(s: &mut State) {
    let Some((item_id, path, page, page_count)) = s.reader.as_ref().map(|reader| {
        let active = reader.active();
        (
            reader.item_id,
            reader.path.clone(),
            active.page,
            active.page_count,
        )
    }) else {
        return;
    };
    let utterances = pdf_read_aloud_utterances(&path, page, page_count);
    if utterances.is_empty() {
        s.read_aloud = None;
        s.status = "No readable text on this page".to_owned();
        return;
    }
    s.read_aloud = Some(ReadAloudState {
        item_id,
        pdf: true,
        page,
        paused: false,
    });
    if speak_utterances(s, &utterances) {
        s.status = format!("Reading aloud from page {}", page + 1);
    } else {
        s.status = "Read aloud unavailable: no platform speech engine".to_owned();
    }
}

pub(crate) fn start_ebook_read_aloud(s: &mut State) {
    let Some((item_id, utterances)) = s.ebook.as_ref().map(|ebook| {
        (
            ebook.item_id,
            ebook
                .sections
                .iter()
                .map(|section| section.text.trim().to_owned())
                .filter(|text| !text.is_empty())
                .map(|text| text.chars().take(30_000).collect::<String>())
                .collect::<Vec<_>>(),
        )
    }) else {
        return;
    };
    if utterances.is_empty() {
        s.read_aloud = None;
        s.status = "No readable text in this document".to_owned();
        return;
    }
    s.read_aloud = Some(ReadAloudState {
        item_id,
        pdf: false,
        page: 0,
        paused: false,
    });
    if speak_utterances(s, &utterances) {
        s.status = "Reading aloud".to_owned();
    } else {
        s.status = "Read aloud unavailable: no platform speech engine".to_owned();
    }
}

pub(crate) fn toggle_read_aloud_pause(s: &mut State) {
    let Some(paused) = s.read_aloud.as_ref().map(|state| state.paused) else {
        return;
    };
    if let Some(speech) = s.speech.as_ref() {
        if speech.is_available() {
            if paused {
                speech.resume();
            } else {
                speech.pause();
            }
        }
    }
    if let Some(state) = s.read_aloud.as_mut() {
        state.paused = !paused;
    }
    s.status = if paused {
        "Read aloud resumed"
    } else {
        "Read aloud paused"
    }
    .to_owned();
}

pub(crate) fn stop_read_aloud(s: &mut State) {
    if s.read_aloud.is_none() {
        return;
    }
    if let Some(speech) = s.speech.as_ref() {
        if speech.is_available() {
            speech.stop();
        }
    }
    s.read_aloud = None;
    s.status = "Read aloud stopped".to_owned();
}

pub(crate) fn restart_read_aloud_if_active(s: &mut State) {
    let restart = s
        .read_aloud
        .as_ref()
        .map(|state| {
            state.pdf
                && !state.paused
                && s.reader
                    .as_ref()
                    .map(|reader| reader.item_id == state.item_id)
                    .unwrap_or(false)
        })
        .unwrap_or(false);
    if restart {
        start_pdf_read_aloud(s);
    }
}

pub(crate) fn change_reader_page(s: &mut State, delta: i32) {
    let Some((pane_kind, page)) = s.reader.as_ref().map(|reader| {
        let active = reader.active();
        (reader.active_pane, active.page as i32)
    }) else {
        return;
    };
    let next_page = (page + delta).max(0) as u32;
    let navigation = s.reader.as_mut().and_then(|reader| {
        prepare_pdf_page_navigation(reader, s.db_path.clone(), pane_kind, next_page)
    });
    if let Some(needs_render) = navigation {
        if needs_render {
            request_pdf_page(s, pane_kind);
        } else {
            request_continuous_fill(s);
        }
        persist_reader_view_state(s);
        restart_read_aloud_if_active(s);
    }
}

pub(crate) fn go_to_reader_page(s: &mut State, page: u32) {
    let Some(pane_kind) = s.reader.as_ref().map(|reader| reader.active_pane) else {
        return;
    };
    let navigation = s
        .reader
        .as_mut()
        .and_then(|reader| prepare_pdf_page_navigation(reader, s.db_path.clone(), pane_kind, page));
    if let Some(needs_render) = navigation {
        if needs_render {
            request_pdf_page(s, pane_kind);
        } else {
            request_continuous_fill(s);
        }
        persist_reader_view_state(s);
        restart_read_aloud_if_active(s);
    }
}

pub(crate) fn activate_reader_pane(reader: &mut ReaderState, pane_kind: ReaderPane) {
    reader.active_pane = pane_kind;
    if reader.scroll_mode == ReaderScrollMode::Continuous {
        reader.pane_mut(pane_kind).scroll_synced_page = None;
    }
}

pub(crate) fn toggle_reader_scroll_mode(s: &mut State) {
    let Some(reader) = s.reader.as_mut() else {
        return;
    };
    reader.scroll_mode = match reader.scroll_mode {
        ReaderScrollMode::Continuous => ReaderScrollMode::Paginated,
        ReaderScrollMode::Paginated => ReaderScrollMode::Continuous,
    };
    reader.primary.scroll_synced_page = None;
    if let Some(secondary) = reader.secondary.as_deref_mut() {
        secondary.scroll_synced_page = None;
    }
    persist_reader_view_state(s);
    request_continuous_fill(s);
}

pub(crate) fn epoch_ms_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

pub(crate) const INK_MERGE_WINDOW_MS: i64 = 10_000;

pub(crate) fn cancel_reader_channels(s: &mut State) {
    s.primary_pdf_results.cancel();
    s.secondary_pdf_results.cancel();
    s.pdf_search_results.cancel();
    s.pdf_outline_results.cancel();
    s.pdf_thumbnail_results.cancel();
    s.pdf_image_crop_results.cancel();
}

pub(crate) fn park_active_reader(s: &mut State) {
    s.reader_focus_mode = false;
    persist_reader_view_state(s);
    cancel_reader_channels(s);
    if let Some(reader) = s.reader.take() {
        s.parked_readers.insert(reader.attachment_item_id, reader);
    }
    if let Some(ebook) = s.ebook.as_ref() {
        if let Ok(store) = Store::open(s.db_path.clone()) {
            let _ = store.set_ui_state(
                &format!("ebook.scroll.{}", ebook.attachment_item_id),
                &ebook_position_value(ebook),
            );
        }
    }
    if let Some(ebook) = s.ebook.take() {
        s.parked_ebooks.insert(ebook.attachment_item_id, ebook);
    }
    persist_reader_tabs(s);
}

pub(crate) fn reorder_reader_tab(s: &mut State, dragged: ItemId, target: ItemId) {
    if dragged == target {
        return;
    }
    let Some(from) = s.reader_tabs.iter().position(|id| *id == dragged) else {
        return;
    };
    let Some(to) = s.reader_tabs.iter().position(|id| *id == target) else {
        return;
    };
    let id = s.reader_tabs.remove(from);
    s.reader_tabs.insert(to, id);
    persist_reader_tabs(s);
}

pub(crate) fn close_reader_tab(s: &mut State, attachment_id: ItemId) {
    s.reader_tabs.retain(|id| *id != attachment_id);
    s.parked_readers.remove(&attachment_id);
    s.parked_ebooks.remove(&attachment_id);
    if s.reader
        .as_ref()
        .is_some_and(|reader| reader.attachment_item_id == attachment_id)
    {
        persist_reader_view_state(s);
        cancel_reader_channels(s);
        s.reader = None;
    }
    if s.ebook
        .as_ref()
        .is_some_and(|ebook| ebook.attachment_item_id == attachment_id)
    {
        persist_ebook_position(s);
        s.ebook = None;
    }
    persist_reader_tabs(s);
}

pub(crate) fn activate_reader_tab(s: &mut State, attachment_id: ItemId) {
    if s.reader
        .as_ref()
        .is_some_and(|reader| reader.attachment_item_id == attachment_id)
        || s.ebook
            .as_ref()
            .is_some_and(|ebook| ebook.attachment_item_id == attachment_id)
    {
        return;
    }
    if !s.reader_tabs.contains(&attachment_id) {
        return;
    }
    let attachment = Store::open(s.db_path.clone())
        .ok()
        .and_then(|store| store.attachment_by_item_id(attachment_id).ok().flatten());
    let content_type = attachment
        .as_ref()
        .map(|attachment| attachment.content_type.clone())
        .unwrap_or_default();
    let fallback = s
        .items
        .get(s.selected)
        .map(|item| item.id)
        .unwrap_or(attachment_id);
    park_active_reader(s);
    // parked state is authoritative and needs no store round-trip
    if let Some(parked) = s.parked_ebooks.remove(&attachment_id) {
        s.ebook = Some(parked);
        persist_reader_tabs(s);
        return;
    }
    if let Some(parked) = s.parked_readers.remove(&attachment_id) {
        s.reader = Some(parked);
        request_pdf_page(s, ReaderPane::Primary);
        request_pdf_outline(s);
        persist_reader_tabs(s);
        return;
    }
    if content_type == "application/epub+zip" || content_type == "text/html" {
        if let Some(attachment) = attachment {
            if content_type == "application/epub+zip" {
                open_ebook_reader(s, &attachment, fallback);
            } else {
                open_snapshot_reader(s, &attachment, fallback);
            }
        }
        return;
    }
    if let Some(attachment) = attachment {
        open_pdf_attachment_reader(s, &attachment, fallback);
    }
}

pub(crate) fn persist_reader_view_state(s: &State) {
    let Some(reader) = s.reader.as_ref() else {
        return;
    };
    let (last_ink_annotation_id, last_ink_epoch_ms) = reader
        .last_ink_annotation
        .map(|(id, _, epoch)| (Some(id), Some(epoch)))
        .unwrap_or((None, None));
    let state = ReaderViewState {
        attachment_item_id: reader.attachment_item_id,
        page: reader.primary.page,
        zoom: reader.primary.zoom.get(),
        scroll_mode: reader.scroll_mode,
        last_ink_annotation_id,
        last_ink_epoch_ms,
        fit_mode: reader.primary.fit_mode,
    };
    if let Ok(store) = Store::open(s.db_path.clone()) {
        let _ = store.upsert_reader_view_state(state);
    }
}

pub(crate) fn reader_button(
    key: &'static str,
    label: &'static str,
    fill: Color,
    color: Color,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(label)
        .h(30.0)
        .px(6.0)
        .center()
        .radius(radius::SM)
        .fill(fill)
        .child(text(label).font(type_::LABEL).color(color))
}
