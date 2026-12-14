// Module extracted from main.rs during modularization.
use super::*;
use crate::library::*;

pub(crate) fn reader_view(s: &State, cx: &mut Cx<State>) -> El {
    let dark = effective_dark(s, cx);
    let t = tok::theme(dark);
    let accent = tok::accent(0, dark);
    let Some(reader) = s.reader.as_ref() else {
        return el().w_full().h_full();
    };
    let active = reader.active();
    let split = reader.secondary.is_some();

    let back =
        reader_button("reader-back", "Library", accent, Color::WHITE).on_press(|s: &mut State| {
            park_active_reader(s);
        });
    let previous = reader_button("reader-previous", "Previous", t.control_off, t.text)
        .on_press(|s: &mut State| change_reader_page(s, -1));
    let next = reader_button("reader-next", "Next", t.control_off, t.text)
        .on_press(|s: &mut State| change_reader_page(s, 1));
    let split_button = reader_button(
        "reader-split",
        if split { "Join" } else { "Split" },
        t.control_off,
        t.text,
    )
    .on_press(|s: &mut State| {
        let mut request_secondary = false;
        if let Some(reader) = s.reader.as_mut() {
            if reader.secondary.is_some() {
                reader.secondary = None;
                activate_reader_pane(reader, ReaderPane::Primary);
                s.secondary_pdf_results.cancel();
            } else {
                let mut secondary = PdfPaneState::default();
                secondary.page = if reader.primary.page_count > 1 {
                    (reader.primary.page + 1).min(reader.primary.page_count - 1)
                } else {
                    reader.primary.page
                };
                secondary.page_count = reader.primary.page_count;
                reader.secondary = Some(Box::new(secondary));
                activate_reader_pane(reader, ReaderPane::Secondary);
                request_secondary = true;
            }
        }
        if request_secondary {
            request_pdf_page(s, ReaderPane::Secondary);
        }
    });
    let highlight = reader_button("reader-highlight", "Highlight", t.control_off, t.text).on_press(
        |s: &mut State, tx: &mut Tx| {
            create_annotation(s, AnnotationKind::Highlight);
            tx.clear_text_selection();
        },
    );
    let underline = reader_button("reader-underline", "Underline", t.control_off, t.text).on_press(
        |s: &mut State, tx: &mut Tx| {
            create_annotation(s, AnnotationKind::Underline);
            tx.clear_text_selection();
        },
    );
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
    let read_aloud = reader_button("reader-read-aloud", read_aloud_label, t.control_off, t.text)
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
    let stop_reading = reader_button("reader-stop-reading", "Stop reading", t.control_off, t.text)
        .on_press(|s: &mut State| stop_read_aloud(s));
    let text_note = reader_button("reader-text-note", "Text note", t.control_off, t.text).on_press(
        |s: &mut State| {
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
        },
    );
    let ink = reader_button(
        "reader-ink",
        if reader.ink_tool_active {
            "Ink on"
        } else {
            "Ink"
        },
        if reader.ink_tool_active {
            accent
        } else {
            t.control_off
        },
        if reader.ink_tool_active {
            Color::WHITE
        } else {
            t.text
        },
    )
    .on_press(|s: &mut State| {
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
    });
    let image = reader_button(
        "reader-image",
        if reader.image_tool_active {
            "Image on"
        } else {
            "Image"
        },
        if reader.image_tool_active {
            accent
        } else {
            t.control_off
        },
        if reader.image_tool_active {
            Color::WHITE
        } else {
            t.text
        },
    )
    .on_press(|s: &mut State| {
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
    });
    let eraser = reader_button(
        "reader-eraser",
        if reader.eraser_tool_active {
            "Eraser on"
        } else {
            "Eraser"
        },
        if reader.eraser_tool_active {
            accent
        } else {
            t.control_off
        },
        if reader.eraser_tool_active {
            Color::WHITE
        } else {
            t.text
        },
    )
    .on_press(|s: &mut State| {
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
    });
    let zoom_out = reader_button("reader-zoom-out", "−", t.control_off, t.text).on_press(
        |s: &mut State, _: &mut Tx| {
            let zoom = s
                .reader
                .as_ref()
                .map(|reader| reader.active().zoom.get() - 0.25)
                .unwrap_or(1.0);
            set_active_reader_zoom(s, zoom);
        },
    );
    let zoom_in = reader_button("reader-zoom-in", "+", t.control_off, t.text).on_press(
        |s: &mut State, _: &mut Tx| {
            let zoom = s
                .reader
                .as_ref()
                .map(|reader| reader.active().zoom.get() + 0.25)
                .unwrap_or(1.0);
            set_active_reader_zoom(s, zoom);
        },
    );
    let fit_width = reader_button("reader-fit-width", "Fit width", t.control_off, t.text)
        .on_press(|s: &mut State, _: &mut Tx| apply_reader_fit(s, false));
    let fit_page = reader_button("reader-fit-page", "Fit page", t.control_off, t.text)
        .on_press(|s: &mut State, _: &mut Tx| apply_reader_fit(s, true));
    let title = s
        .items
        .iter()
        .find(|item| item.id == reader.item_id)
        .map(Item::title)
        .unwrap_or_else(|| "PDF reader".to_owned());
    let page_label = if active.page_count == 0 {
        "Page …".to_owned()
    } else {
        format!("Page {} of {}", active.page + 1, active.page_count)
    };

    let search_field = text_input(&reader.search, type_::BODY)
        .key("reader-search")
        .label(tr("Search visible PDF page"))
        .placeholder("Search page", t.text_secondary)
        .single_line()
        .color(t.text)
        .w(150.0)
        .h(30.0)
        .px(8.0)
        .radius(radius::SM)
        .fill(t.bg)
        .border(1.0, t.card_border)
        .focus_border(accent)
        .on_submit(|s: &mut State, _| request_pdf_document_search(s))
        .on_edit(|s: &mut State| {
            let reader = s
                .reader
                .as_mut()
                .expect("reader search input only exists while a reader is open");
            &mut reader.search
        });

    let mut toolbar = row()
        .key("reader-toolbar")
        .w_full()
        .h(52.0)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .fill(t.card)
        .scroll_xy()
        .child(back)
        .child(
            text(title)
                .font(type_::TITLE)
                .color(t.text)
                .grow(1.0)
                .truncate(),
        )
        .child(split_button);
    if split {
        toolbar = toolbar
            .child(
                reader_button("reader-focus-primary", "Left", t.control_off, t.text).on_press(
                    |s: &mut State| {
                        if let Some(reader) = s.reader.as_mut() {
                            activate_reader_pane(reader, ReaderPane::Primary);
                        }
                    },
                ),
            )
            .child(
                reader_button("reader-focus-secondary", "Right", t.control_off, t.text).on_press(
                    |s: &mut State| {
                        if let Some(reader) = s.reader.as_mut() {
                            activate_reader_pane(reader, ReaderPane::Secondary);
                        }
                    },
                ),
            );
    }
    toolbar = toolbar
        .child(
            reader_button(
                "reader-scroll-mode",
                if reader.scroll_mode == ReaderScrollMode::Continuous {
                    "Continuous"
                } else {
                    "Single page"
                },
                t.control_off,
                t.text,
            )
            .on_press(|s: &mut State| toggle_reader_scroll_mode(s)),
        )
        .child(
            reader_button("reader-rotate-left", "⟲ Rotate", t.control_off, t.text)
                .on_press(|s: &mut State| request_pdf_rotation(s, 270)),
        )
        .child(
            reader_button("reader-rotate-right", "Rotate ⟳", t.control_off, t.text)
                .on_press(|s: &mut State| request_pdf_rotation(s, 90)),
        )
        .child(search_field)
        .child(
            reader_button("reader-search-go", "Search", t.control_off, t.text)
                .on_press(|s: &mut State| request_pdf_document_search(s)),
        )
        .child(
            if reader.searching_document || !reader.document_matches.is_empty() {
                row()
                    .key("reader-hit-nav")
                    .gap(4.0)
                    .center_y()
                    .child(
                        reader_button(
                            "reader-search-previous",
                            "Previous hit",
                            t.control_off,
                            t.text,
                        )
                        .on_press(|s: &mut State| go_to_previous_search_match(s)),
                    )
                    .child(
                        reader_button("reader-search-next", "Next hit", t.control_off, t.text)
                            .on_press(|s: &mut State| go_to_next_search_match(s)),
                    )
            } else {
                el().key("reader-hit-nav-hidden").w(0.0).h(0.0)
            },
        )
        .child(previous)
        .child(text(page_label).font(type_::LABEL).color(t.text_secondary))
        .child(next)
        .child(highlight)
        .child(underline)
        .child(read_aloud)
        .child(if read_aloud_pdf {
            stop_reading
        } else {
            el().key("reader-stop-hidden").w(0.0).h(0.0)
        })
        .child(text_note)
        .child(ink)
        .child(image)
        .child(eraser)
        .child(zoom_out)
        .child(
            text(format!("{:.0}%", active.zoom.get() * 100.0))
                .font(type_::LABEL)
                .color(t.text_secondary),
        )
        .child(zoom_in)
        .child(fit_width)
        .child(fit_page);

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

    let width = if split { 510.0 } else { PDF_DISPLAY_WIDTH };
    let primary_width = width * reader.primary.zoom.get();
    let secondary_width = reader
        .secondary
        .as_ref()
        .map(|pane| width * pane.zoom.get());
    let mut content_width = primary_width + secondary_width.unwrap_or(0.0);
    let mut panel_count = 1usize + usize::from(secondary_width.is_some());
    if active.page_count > 1 {
        content_width += 112.0;
        panel_count += 1;
    }
    if !reader.outline.is_empty() {
        content_width += 190.0;
        panel_count += 1;
    }
    content_width += 16.0 * panel_count.saturating_sub(1) as f32;
    let mut pages = row()
        .key("reader-pages")
        .w(content_width)
        .gap(16.0)
        .justify_center()
        .items_start();
    if active.page_count > 1 {
        pages = pages.child(thumbnail_sidebar(
            reader,
            t.text,
            t.text_secondary,
            t.card,
            t.card_border,
            accent,
        ));
    }
    if !reader.outline.is_empty() {
        pages = pages.child(outline_sidebar(
            reader,
            t.text,
            t.text_secondary,
            t.card,
            t.card_border,
            accent,
        ));
    }
    if active.error.is_some() && studium_pdf::pdf_needs_password(&reader.path) {
        pages = pages.child(
            col()
                .key("pdf-password-prompt")
                .w(320.0)
                .gap(8.0)
                .padding(14.0)
                .radius(radius::SM)
                .fill(t.card)
                .border(1.0, t.card_border)
                .child(
                    text(tr("This PDF is password protected"))
                        .font(type_::TITLE)
                        .color(t.text),
                )
                .child(
                    text_input(&s.pdf_password_input, type_::BODY)
                        .key("pdf-password-input")
                        .label(tr("PDF password"))
                        .placeholder(tr("Password"), t.text_secondary)
                        .secure()
                        .single_line()
                        .color(t.text)
                        .w_full()
                        .h(30.0)
                        .px(8.0)
                        .radius(radius::SM)
                        .border(1.0, t.card_border)
                        .on_edit(|s: &mut State| &mut s.pdf_password_input)
                        .on_submit(|s: &mut State, _| unlock_active_pdf(s)),
                )
                .child(
                    row()
                        .key("pdf-unlock")
                        .role("button")
                        .label(tr("Unlock PDF"))
                        .h(28.0)
                        .px(10.0)
                        .center()
                        .radius(radius::SM)
                        .fill(accent.alpha(0.2))
                        .child(text(tr("Unlock")).font(type_::LABEL).color(t.text))
                        .on_press(|s: &mut State| unlock_active_pdf(s)),
                ),
        );
    }
    pages = pages.child(pdf_pane_view(
        reader,
        ReaderPane::Primary,
        width,
        accent,
        t.text,
        t.text_secondary,
        t.card_border,
    ));
    if reader.secondary.is_some() {
        pages = pages.child(pdf_pane_view(
            reader,
            ReaderPane::Secondary,
            width,
            accent,
            t.text,
            t.text_secondary,
            t.card_border,
        ));
    }

    let continuous_scroll_offset = reader.continuous_scroll_offset.clone();
    let continuous_scroll_source = reader.continuous_scroll_source.clone();
    let viewport_size = reader.viewport_size.clone();
    let viewport = col()
        .key("reader-viewport")
        .w_full()
        .grow(1.0)
        .h_full()
        .min_h(0.0)
        .padding(18.0)
        .on_layout(move |s: &mut State, rect: [f32; 4]| {
            if let Some(reader) = s.reader.as_ref() {
                let size = [rect[2], rect[3]];
                if (reader.viewport_size.get()[0] - size[0]).abs() > 0.5
                    || (reader.viewport_size.get()[1] - size[1]).abs() > 0.5
                {
                    viewport_size.set(size);
                }
            }
        })
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .scroll_xy()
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
        .on_scroll_offset(move |pos: rune::ScrollPos| {
            continuous_scroll_offset.set(pos.offset[1]);
            continuous_scroll_source.set(match pos.source {
                rune::ScrollSource::Direct => 1.0,
                rune::ScrollSource::Momentum => 0.5,
                _ => 0.0,
            });
        })
        .child(pages);

    col()
        .w_full()
        .h_full()
        .fill(t.bg)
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
        .child(toolbar)
        .child(
            row()
                .key("reader-body")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .items_start()
                .child(viewport)
                .child(if !reader.document_annotations.is_empty() {
                    annotation_sidebar(
                        s,
                        reader,
                        t.text,
                        t.text_secondary,
                        t.card,
                        t.card_border,
                        accent,
                    )
                } else {
                    el().key("reader-annotations-hidden").w(0.0).h(0.0)
                }),
        )
        .child(
            row()
                .key("reader-status")
                .w_full()
                .h(28.0)
                .px(12.0)
                .center_y()
                .fill(t.card)
                .child(text(status).font(type_::LABEL).color(t.text_secondary)),
        )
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

    col()
        .key(format!("pdf-pane-{suffix}"))
        .w(width)
        .shrink_by(0.0)
        .gap(6.0)
        .child(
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
        )
        .child(continuous)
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

    col()
        .key(format!("pdf-pane-{suffix}"))
        .w(width)
        .shrink_by(0.0)
        .gap(6.0)
        .child(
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
        )
        .child(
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

pub(crate) fn thumbnail_row(
    s: &State,
    page: u32,
    bitmap_width: f32,
    bitmap_height: f32,
    text_color: Color,
    secondary: Color,
    border: Color,
    accent: Color,
) -> El {
    let Some(reader) = s.reader.as_ref() else {
        return el();
    };
    let selected = page == reader.active().page;
    let mut image = el()
        .size(bitmap_width, bitmap_height)
        .fill(Color::WHITE)
        .border(1.0, if selected { accent } else { border });
    if let Some(pixels) = reader.thumbnails.get(&page) {
        image = image.pixels(pixels);
    }
    col()
        .w_full()
        .padding(4.0)
        .gap(3.0)
        .center()
        .radius(radius::SM)
        .fill(if selected {
            accent.alpha(0.16)
        } else {
            Color::TRANSPARENT
        })
        .role("button")
        .label(format!("Go to page {}", page + 1))
        .on_press(move |s: &mut State| go_to_reader_page(s, page))
        .child(image)
        .child(
            text(format!("{}", page + 1))
                .font(type_::LABEL)
                .color(if selected { text_color } else { secondary }),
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

pub(crate) fn thumbnail_sidebar(
    reader: &ReaderState,
    text_color: Color,
    secondary: Color,
    card: Color,
    border: Color,
    accent: Color,
) -> El {
    let active = reader.active();
    let page_count = active.page_count as usize;
    let ratio = if active.page_height > 0.0 {
        active.page_width / active.page_height
    } else {
        612.0 / 792.0
    };
    let bitmap_width = 78.0;
    let bitmap_height = bitmap_width / ratio.max(0.1);
    let row_height = bitmap_height + 30.0;
    let mut panel = col()
        .key("reader-thumbnails")
        .w(112.0)
        .h(620.0)
        .padding(8.0)
        .gap(8.0)
        .fill(card)
        .border(1.0, border)
        .child(
            text(tr("Pages"))
                .role("heading")
                .level(2)
                .font(type_::TITLE)
                .color(text_color),
        );
    if page_count == 0 {
        return panel.child(
            text(tr("Rendering thumbnails…"))
                .font(type_::LABEL)
                .color(secondary),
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
                thumbnail_row(
                    s,
                    page as u32,
                    bitmap_width,
                    bitmap_height,
                    text_color,
                    secondary,
                    border,
                    accent,
                )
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

pub(crate) fn outline_sidebar(
    reader: &ReaderState,
    text_color: Color,
    secondary: Color,
    card: Color,
    border: Color,
    accent: Color,
) -> El {
    let mut panel = col()
        .key("reader-outline")
        .w(190.0)
        .h(620.0)
        .padding(10.0)
        .gap(4.0)
        .fill(card)
        .border(1.0, border)
        .child(
            text(tr("Outline"))
                .role("heading")
                .level(2)
                .font(type_::TITLE)
                .color(text_color),
        );
    for (index, entry) in reader.outline.iter().enumerate() {
        let page = entry.page;
        let selected = page == Some(reader.active().page);
        let mut entry_row = row()
            .key(format!("reader-outline-entry-{index}"))
            .w_full()
            .min_h(25.0)
            .pl((6.0 + entry.depth as f32 * 12.0).min(54.0))
            .pr(5.0)
            .center_y()
            .radius(radius::SM)
            .fill(if selected {
                accent.alpha(0.16)
            } else {
                Color::TRANSPARENT
            })
            .child(
                text(entry.title.clone())
                    .font(type_::LABEL)
                    .color(if selected { text_color } else { secondary })
                    .truncate(),
            );
        if let Some(page) = page {
            entry_row = entry_row
                .role("button")
                .label(format!("Go to {} on page {}", entry.title, page + 1))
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

pub(crate) fn annotation_sidebar(
    state: &State,
    reader: &ReaderState,
    text_color: Color,
    secondary: Color,
    card: Color,
    border: Color,
    accent: Color,
) -> El {
    let active = reader.active();
    let mut panel = col()
        .key("reader-annotations")
        .w(240.0)
        .h_full()
        .padding(10.0)
        .gap(10.0)
        .fill(card)
        .border(1.0, border)
        .child(
            text(tr("Annotations"))
                .role("heading")
                .level(2)
                .font(type_::TITLE)
                .color(text_color),
        )
        .child(
            text(format!(
                "{} document annotations",
                reader.document_annotations.len()
            ))
            .font(type_::LABEL)
            .color(secondary),
        )
        .child(
            row()
                .key("annotations-to-note")
                .role("button")
                .label(tr("Create note from annotations"))
                .h(26.0)
                .px(8.0)
                .center()
                .radius(radius::SM)
                .fill(secondary.alpha(0.12))
                .on_press(|s: &mut State| create_note_from_annotations(s))
                .child(
                    text(tr("Note from annotations"))
                        .font(type_::LABEL)
                        .color(text_color),
                ),
        )
        .child(
            text_input(&reader.annotation_filter, type_::BODY)
                .key("reader-annotation-filter")
                .label(tr("Filter annotations"))
                .placeholder(tr("Filter annotations"), secondary)
                .single_line()
                .color(text_color)
                .w_full()
                .h(28.0)
                .px(7.0)
                .radius(radius::SM)
                .fill(Color::TRANSPARENT)
                .border(1.0, border)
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
                .h(24.0)
                .px(8.0)
                .center()
                .radius(radius::SM)
                .fill(secondary.alpha(0.12))
                .on_press(|s: &mut State| {
                    let reader = s
                        .reader
                        .as_mut()
                        .expect("sort control only exists while a reader is open");
                    reader.annotation_sort = reader.annotation_sort.next();
                })
                .child(
                    text(format!("Sort: {}", reader.annotation_sort.label()))
                        .font(type_::LABEL)
                        .color(text_color),
                ),
        );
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
    for (index, annotation) in sorted_annotations
        .iter()
        .enumerate()
        .filter(|(_, annotation)| annotation_matches_filter(annotation, &filter_query))
    {
        let annotation_id = annotation.id;
        let excerpt = annotation
            .text
            .clone()
            .unwrap_or_else(|| "Annotation".to_owned());
        let excerpt = excerpt.chars().take(120).collect::<String>();
        let selected = state.annotation_selection.contains(&annotation_id);
        let mut card = col()
            .key(format!("annotation-{index}"))
            .w_full()
            .gap(5.0)
            .padding(8.0)
            .radius(radius::SM)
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
            .border(
                if selected || annotation.page_label == (active.page + 1).to_string() {
                    2.0
                } else {
                    1.0
                },
                if selected {
                    accent
                } else if annotation.page_label == (active.page + 1).to_string() {
                    accent
                } else {
                    border
                },
            )
            .child(
                text(format!(
                    "{:?} · page {}",
                    annotation.kind, annotation.page_label
                ))
                .font(type_::LABEL)
                .color(secondary),
            )
            .child(text(excerpt).font(type_::BODY).color(text_color));
        if annotation.kind == AnnotationKind::Image {
            if let Some((crop_width, crop_height, pixels)) =
                reader.image_previews.get(&annotation_id)
            {
                let preview_width = 200.0f32;
                let preview_height =
                    preview_width * (*crop_height as f32) / (*crop_width as f32).max(1.0);
                card = card.child(
                    el().key(format!("annotation-image-preview-{index}"))
                        .size(preview_width, preview_height.min(180.0))
                        .fill(Color::WHITE)
                        .pixels(pixels)
                        .border(1.0, border),
                );
                card = card.child(
                    row()
                        .key(format!("annotation-image-to-note-{index}"))
                        .role("button")
                        .label(tr("Add image to extracted-images note"))
                        .h(24.0)
                        .px(7.0)
                        .center()
                        .radius(radius::SM)
                        .fill(secondary.alpha(0.12))
                        .on_press(move |s: &mut State| {
                            add_image_annotation_to_note(s, annotation_id)
                        })
                        .child(text(tr("Add to note")).font(type_::LABEL).color(text_color)),
                );
            }
        }
        card = card.child(
            row()
                .key(format!("annotation-open-{index}"))
                .role("button")
                .label(format!("Open annotation on page {}", annotation.page_label))
                .h(24.0)
                .px(7.0)
                .center()
                .radius(radius::SM)
                .fill(secondary.alpha(0.12))
                .on_press(move |s: &mut State| open_reader_annotation(s, annotation_id))
                .child(
                    text(format!("Open page {}", annotation.page_label))
                        .font(type_::LABEL)
                        .color(text_color),
                ),
        );
        if annotation.kind == AnnotationKind::Text {
            if let Some(edit) = state.annotation_texts.get(&annotation_id) {
                card = card.child(
                    text_input(edit, type_::BODY)
                        .key(format!("annotation-text-{index}"))
                        .label(tr("Annotation text"))
                        .placeholder("Text content", secondary)
                        .color(text_color)
                        .w_full()
                        .min_h(40.0)
                        .px(7.0)
                        .py(5.0)
                        .radius(radius::SM)
                        .fill(Color::TRANSPARENT)
                        .border(1.0, border)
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
                text_input(edit, type_::BODY)
                    .key(format!("annotation-comment-{index}"))
                    .label(tr("Annotation comment"))
                    .placeholder(tr("Add a comment"), secondary)
                    .color(text_color)
                    .w_full()
                    .min_h(54.0)
                    .px(7.0)
                    .py(5.0)
                    .radius(radius::SM)
                    .fill(Color::TRANSPARENT)
                    .border(1.0, border)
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
                    .size(18.0, 18.0)
                    .radius(9.0)
                    .fill(Color::srgb(
                        u32::from_str_radix(color_value.trim_start_matches('#'), 16).unwrap(),
                    ))
                    .border(if selected { 2.0 } else { 1.0 }, border)
                    .on_press(move |s: &mut State| {
                        set_annotation_color(s, annotation_id, color_value)
                    }),
            );
        }
        card = card.child(colors);
        let custom_id = annotation_id;
        card = card.child(
            row()
                .key(format!("annotation-custom-color-row-{index}"))
                .gap(4.0)
                .center_y()
                .child(
                    text_input(
                        &state
                            .annotation_custom_colors
                            .get(&annotation_id)
                            .cloned()
                            .unwrap_or_default(),
                        type_::LABEL,
                    )
                    .key(format!("annotation-custom-color-{index}"))
                    .label(tr("Custom annotation color"))
                    .placeholder("#rrggbb", secondary)
                    .color(text_color)
                    .w(90.0)
                    .h(22.0)
                    .px(5.0)
                    .radius(radius::SM)
                    .fill(secondary.alpha(0.08))
                    .border(1.0, border)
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
                        .h(20.0)
                        .px(6.0)
                        .center()
                        .radius(radius::SM)
                        .fill(secondary.alpha(0.16))
                        .child(text(tr("Apply")).font(type_::LABEL).color(text_color))
                        .on_press(move |s: &mut State| apply_custom_annotation_color(s, custom_id)),
                ),
        );
        card = card.child(
            row()
                .key(format!("annotation-delete-{index}"))
                .role("button")
                .label(tr("Delete annotation"))
                .h(26.0)
                .px(8.0)
                .center()
                .radius(radius::SM)
                .fill(secondary.alpha(0.16))
                .on_press(move |s: &mut State| delete_reader_annotation(s, annotation_id))
                .child(text(tr("Delete")).font(type_::LABEL).color(text_color)),
        );
        panel = panel.child(card);
    }
    panel.scroll(ScrollSpec {
        stick_bottom: false,
    })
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
