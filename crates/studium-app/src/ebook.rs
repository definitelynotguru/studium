// Module extracted from main.rs during modularization.
use super::*;

pub(crate) fn ebook_annotation_sidebar(s: &State, design: &Design) -> El {
    let p = design.palette;
    let Some(ebook) = s.ebook.as_ref() else {
        return el();
    };
    let mut panel = col()
        .key("ebook-annotation-sidebar")
        .w(210.0)
        .h_full()
        .padding(8.0)
        .gap(6.0)
        .fill(p.quiet)
        .border(1.0, p.rule)
        .child(
            text(format!("{} annotations", ebook.annotations.len()))
                .font(design.caption())
                .color(p.supporting),
        );
    let mut sorted = ebook.annotations.iter().collect::<Vec<_>>();
    sorted.sort_by(|left, right| left.sort_index.cmp(&right.sort_index));
    for (index, annotation) in sorted.into_iter().enumerate() {
        let annotation_id = annotation.id;
        let section = annotation
            .position
            .get("section")
            .and_then(|value| value.as_u64())
            .unwrap_or(0) as usize;
        let paragraph = annotation
            .position
            .get("paragraph")
            .and_then(|value| value.as_u64())
            .unwrap_or(0) as usize;
        let excerpt = annotation
            .text
            .clone()
            .unwrap_or_default()
            .chars()
            .take(70)
            .collect::<String>();
        let color = u32::from_str_radix(annotation.color.trim_start_matches('#'), 16)
            .map(|rgb| Color::srgb(rgb & 0x00ff_ffff))
            .unwrap_or(p.supporting);
        panel = panel.child(
            row()
                .key(format!("ebook-annotation-row-{index}"))
                .w_full()
                .gap(4.0)
                .center_y()
                .child(
                    row()
                        .key(format!("ebook-annotation-jump-{index}"))
                        .role("button")
                        .label(format!("Go to annotation {}", excerpt))
                        .grow(1.0)
                        .min_h(28.0)
                        .px(4.0)
                        .center_y()
                        .gap(6.0)
                        .radius(radius::SM)
                        .fill(Color::TRANSPARENT)
                        .child(
                            el().key(format!("ebook-annotation-dot-{index}"))
                                .w(8.0)
                                .h(8.0)
                                .radius(4.0)
                                .fill(color),
                        )
                        .child(
                            text(excerpt)
                                .font(design.caption())
                                .color(p.ink)
                                .grow(1.0)
                                .truncate(),
                        )
                        .on_press(move |s: &mut State| {
                            if let Some(ebook) = s.ebook.as_mut() {
                                ebook.pending_restore_anchor = Some((section, paragraph));
                            }
                        }),
                )
                .child(
                    row()
                        .key(format!("ebook-annotation-delete-{index}"))
                        .role("button")
                        .label(tr("Delete annotation"))
                        .w(20.0)
                        .h(20.0)
                        .center()
                        .radius(radius::SM)
                        .fill(p.inset)
                        .child(text("×").font(design.caption()).color(p.ink))
                        .on_press(move |s: &mut State| delete_ebook_annotation(s, annotation_id)),
                ),
        );
    }
    panel.scroll(ScrollSpec {
        stick_bottom: false,
    })
}

pub(crate) fn ebook_view(s: &State, cx: &mut Cx<State>) -> El {
    let design = design_for(s, cx);
    let p = design.palette;
    let accent = p.action;
    let Some(ebook) = s.ebook.as_ref() else {
        return col().key("ebook-empty").w_full().h_full();
    };
    let font_size = 16.0 * ebook.font_scale;

    let toolbar = row()
        .key("ebook-toolbar")
        .w_full()
        .h(44.0)
        .px(10.0)
        .gap(8.0)
        .center_y()
        .fill(p.quiet)
        .scroll_xy()
        .child(
            row()
                .key("ebook-close")
                .role("button")
                .label(tr("Close ebook"))
                .h(28.0)
                .px(8.0)
                .center()
                .radius(radius::SM)
                .fill(p.inset)
                .child(text(tr("Close")).font(design.caption()).color(p.ink))
                .on_press(|s: &mut State| {
                    if let Some(id) = s.ebook.as_ref().map(|ebook| ebook.attachment_item_id) {
                        close_reader_tab(s, id);
                        s.status = "Closed document".to_owned();
                    }
                }),
        )
        .child(
            row()
                .key("ebook-toggle-sidebar")
                .role("button")
                .label(tr("Toggle annotation sidebar"))
                .h(28.0)
                .px(8.0)
                .center()
                .radius(radius::SM)
                .fill(p.inset)
                .child(text(tr("Notes")).font(design.caption()).color(p.ink))
                .on_press(|s: &mut State| {
                    if let Some(ebook) = s.ebook.as_mut() {
                        ebook.sidebar_open = !ebook.sidebar_open;
                    }
                }),
        )
        .child({
            let ebook_reading = s
                .read_aloud
                .as_ref()
                .map(|state| !state.pdf)
                .unwrap_or(false);
            let ebook_paused = s
                .read_aloud
                .as_ref()
                .map(|state| state.paused)
                .unwrap_or(false);
            let label = if ebook_reading {
                if ebook_paused {
                    "Resume reading"
                } else {
                    "Pause reading"
                }
            } else {
                "Read aloud"
            };
            row()
                .key("ebook-read-aloud")
                .role("button")
                .label(tr("Read aloud"))
                .h(28.0)
                .px(8.0)
                .center()
                .radius(radius::SM)
                .fill(p.inset)
                .child(text(label).font(design.caption()).color(p.ink))
                .on_press(|s: &mut State| {
                    if s.read_aloud
                        .as_ref()
                        .map(|state| !state.pdf)
                        .unwrap_or(false)
                    {
                        toggle_read_aloud_pause(s);
                    } else {
                        start_ebook_read_aloud(s);
                    }
                })
        })
        .child(
            row()
                .key("ebook-stop-reading")
                .role("button")
                .label(tr("Stop reading"))
                .h(28.0)
                .px(8.0)
                .center()
                .radius(radius::SM)
                .fill(p.inset)
                .child(text(tr("Stop")).font(design.caption()).color(p.ink))
                .on_press(|s: &mut State| stop_read_aloud(s)),
        )
        .child({
            let overlapping = ebook_annotation_at_selection(ebook);
            let label = if overlapping.is_some() {
                "Unhighlight"
            } else {
                "Highlight"
            };
            row()
                .key("ebook-highlight")
                .role("button")
                .label(format!("{label} selection"))
                .h(28.0)
                .px(8.0)
                .center()
                .radius(radius::SM)
                .fill(p.inset)
                .child(text(label).font(design.caption()).color(p.ink))
                .on_press(move |s: &mut State| {
                    if let Some(annotation_id) = overlapping {
                        delete_ebook_annotation(s, annotation_id);
                    } else {
                        create_ebook_highlight(s);
                    }
                })
        })
        .child({
            let overlapping = ebook_annotation_at_selection(ebook);
            let mut comment_row = row().key("ebook-comment-slot").h(0.0);
            if let Some(annotation_id) = overlapping {
                if let Some(edit) = s.annotation_comments.get(&annotation_id) {
                    let mut swatches = row().key("ebook-comment-colors").gap(4.0).center_y();
                    let current = s
                        .ebook
                        .as_ref()
                        .and_then(|ebook| ebook.annotations.iter().find(|a| a.id == annotation_id))
                        .map(|a| a.color.clone())
                        .unwrap_or_default();
                    for (color_name, color_value) in [
                        ("yellow", "#ffd400"),
                        ("blue", "#2ea8ff"),
                        ("green", "#5fb236"),
                        ("red", "#e5484d"),
                        ("purple", "#a28ae5"),
                    ] {
                        let selected = current.eq_ignore_ascii_case(color_value);
                        swatches = swatches.child(
                            el().key(format!("ebook-highlight-color-{color_name}"))
                                .role("button")
                                .label(format!("Set highlight color {color_name}"))
                                .size(16.0, 16.0)
                                .radius(8.0)
                                .fill(Color::srgb(
                                    u32::from_str_radix(color_value.trim_start_matches('#'), 16)
                                        .unwrap(),
                                ))
                                .border(if selected { 2.0 } else { 1.0 }, p.rule)
                                .on_press(move |s: &mut State| {
                                    set_ebook_annotation_color(s, annotation_id, color_value)
                                }),
                        );
                    }
                    comment_row = row()
                        .key("ebook-comment-row")
                        .h(28.0)
                        .center_y()
                        .child(swatches)
                        .child(
                            text_input(edit, design.body())
                                .key("ebook-annotation-comment")
                                .label(tr("Highlight comment"))
                                .placeholder(tr("Comment on this highlight"), p.supporting)
                                .single_line()
                                .color(p.ink)
                                .w(170.0)
                                .h(28.0)
                                .px(8.0)
                                .radius(radius::SM)
                                .fill(p.quiet)
                                .border(1.0, p.rule)
                                .on_edit(move |s: &mut State| {
                                    s.annotation_comments
                                        .entry(annotation_id)
                                        .or_insert_with(|| TextEdit::new(""))
                                })
                                .on_input_change(move |s: &mut State, _| {
                                    persist_ebook_annotation_comment(s, annotation_id)
                                }),
                        )
                        .child(
                            text_input(
                                &s.annotation_custom_colors
                                    .get(&annotation_id)
                                    .cloned()
                                    .unwrap_or_default(),
                                design.caption(),
                            )
                            .key("ebook-custom-color")
                            .label(tr("Custom highlight color"))
                            .placeholder("#rrggbb", p.supporting)
                            .single_line()
                            .color(p.ink)
                            .w(70.0)
                            .h(28.0)
                            .px(6.0)
                            .radius(radius::SM)
                            .fill(p.quiet)
                            .border(1.0, p.rule)
                            .on_edit(move |s: &mut State| {
                                s.annotation_custom_colors
                                    .entry(annotation_id)
                                    .or_insert_with(|| TextEdit::new(""))
                            })
                            .on_submit(move |s: &mut State, _| {
                                apply_custom_ebook_color(s, annotation_id)
                            }),
                        );
                }
            }
            comment_row
        })
        .child(
            text_input(&ebook.search, design.body())
                .key("ebook-search")
                .label(tr("Search ebook"))
                .placeholder("Search", p.supporting)
                .single_line()
                .color(p.ink)
                .w(150.0)
                .h(28.0)
                .px(8.0)
                .radius(radius::SM)
                .fill(p.quiet)
                .border(1.0, p.rule)
                .on_edit(|s: &mut State| {
                    update_ebook_search(s);
                    &mut s.ebook.as_mut().unwrap().search
                }),
        )
        .child(
            row()
                .key("ebook-search-next")
                .role("button")
                .label(tr("Next match"))
                .h(28.0)
                .w(26.0)
                .center()
                .radius(radius::SM)
                .fill(p.inset)
                .child(text("v").font(design.caption()).color(p.ink))
                .on_press(|s: &mut State, tx: &mut Tx| navigate_ebook_search(s, tx, 1)),
        )
        .child(
            text(ebook.title.clone())
                .font(design.heading())
                .color(p.ink)
                .grow(1.0)
                .truncate(),
        )
        .child(
            row()
                .key("ebook-prev-section")
                .role("button")
                .label(tr("Previous section"))
                .h(28.0)
                .w(30.0)
                .center()
                .radius(radius::SM)
                .fill(p.inset)
                .child(text("<").font(design.caption()).color(p.ink))
                .on_press(|s: &mut State, tx: &mut Tx| navigate_ebook_section(s, tx, -1)),
        )
        .child(
            row()
                .key("ebook-next-section")
                .role("button")
                .label(tr("Next section"))
                .h(28.0)
                .w(30.0)
                .center()
                .radius(radius::SM)
                .fill(p.inset)
                .child(text(">").font(design.caption()).color(p.ink))
                .on_press(|s: &mut State, tx: &mut Tx| navigate_ebook_section(s, tx, 1)),
        )
        .child(
            row()
                .key("ebook-zoom-out")
                .role("button")
                .label(tr("Decrease text size"))
                .h(28.0)
                .w(30.0)
                .center()
                .radius(radius::SM)
                .fill(p.inset)
                .child(text("A-").font(design.caption()).color(p.ink))
                .on_press(|s: &mut State| {
                    if let Some(ebook) = s.ebook.as_mut() {
                        ebook.font_scale = (ebook.font_scale - 0.1).max(0.6);
                    }
                    persist_ebook_settings(s);
                }),
        )
        .child(
            row()
                .key("ebook-zoom-in")
                .role("button")
                .label(tr("Increase text size"))
                .h(28.0)
                .w(30.0)
                .center()
                .radius(radius::SM)
                .fill(p.inset)
                .child(text("A+").font(design.caption()).color(p.ink))
                .on_press(|s: &mut State| {
                    if let Some(ebook) = s.ebook.as_mut() {
                        ebook.font_scale = (ebook.font_scale + 0.1).min(2.4);
                    }
                    persist_ebook_settings(s);
                }),
        )
        .child(
            row()
                .key("ebook-margin-out")
                .role("button")
                .label(tr("Narrower margins"))
                .h(28.0)
                .w(30.0)
                .center()
                .radius(radius::SM)
                .fill(p.inset)
                .child(text("M-").font(design.caption()).color(p.ink))
                .on_press(|s: &mut State| {
                    if let Some(ebook) = s.ebook.as_mut() {
                        ebook.margin_scale = (ebook.margin_scale - 0.25).max(0.0);
                    }
                    persist_ebook_settings(s);
                }),
        )
        .child(
            row()
                .key("ebook-margin-in")
                .role("button")
                .label(tr("Wider margins"))
                .h(28.0)
                .w(30.0)
                .center()
                .radius(radius::SM)
                .fill(p.inset)
                .child(text("M+").font(design.caption()).color(p.ink))
                .on_press(|s: &mut State| {
                    if let Some(ebook) = s.ebook.as_mut() {
                        ebook.margin_scale = (ebook.margin_scale + 0.25).min(3.0);
                    }
                    persist_ebook_settings(s);
                }),
        )
        .child(
            row()
                .key("ebook-spacing-out")
                .role("button")
                .label(tr("Tighter paragraph spacing"))
                .h(28.0)
                .w(30.0)
                .center()
                .radius(radius::SM)
                .fill(p.inset)
                .child(text("S-").font(design.caption()).color(p.ink))
                .on_press(|s: &mut State| {
                    if let Some(ebook) = s.ebook.as_mut() {
                        ebook.spacing_scale = (ebook.spacing_scale - 0.25).max(0.0);
                    }
                    persist_ebook_settings(s);
                }),
        )
        .child(
            row()
                .key("ebook-spacing-in")
                .role("button")
                .label(tr("Looser paragraph spacing"))
                .h(28.0)
                .w(30.0)
                .center()
                .radius(radius::SM)
                .fill(p.inset)
                .child(text("S+").font(design.caption()).color(p.ink))
                .on_press(|s: &mut State| {
                    if let Some(ebook) = s.ebook.as_mut() {
                        ebook.spacing_scale = (ebook.spacing_scale + 0.25).min(3.0);
                    }
                    persist_ebook_settings(s);
                }),
        );

    let body_content: El = if ebook.loading {
        el().key("ebook-loading").w_full().h(200.0).center().child(
            text(tr("Loading ebook…"))
                .font(design.body())
                .color(p.supporting),
        )
    } else if let Some(error) = &ebook.error {
        el().key("ebook-error").w_full().h(200.0).center().child(
            text(format!("Could not read this ebook: {error}"))
                .font(design.body())
                .color(p.supporting),
        )
    } else {
        let margin = 48.0 * ebook.margin_scale;
        let spacing = 14.0 * ebook.spacing_scale;
        let mut text_col = col()
            .key("ebook-text")
            .w_full()
            .px(margin)
            .py(24.0)
            .gap(spacing)
            .on_layout(|s: &mut State, rect: [f32; 4]| {
                if let Some(ebook) = s.ebook.as_mut() {
                    ebook.text_col_y = rect[1];
                }
            });
        for (section_index, section) in ebook.sections.iter().enumerate() {
            for (paragraph_index, paragraph) in section.text.split("\n\n").enumerate() {
                let is_match = ebook
                    .search_matches
                    .contains(&(section.order, paragraph_index));
                let is_current = ebook.search_cursor.is_some_and(|cursor| {
                    ebook.search_matches.get(cursor) == Some(&(section.order, paragraph_index))
                });
                let trimmed = paragraph.trim().to_owned();
                let mut spans: Vec<rune::Span> = Vec::new();
                for annotation in &ebook.annotations {
                    let position = &annotation.position;
                    let a_section = position
                        .get("section")
                        .and_then(|value| value.as_u64())
                        .map(|value| value as usize);
                    let a_paragraph = position
                        .get("paragraph")
                        .and_then(|value| value.as_u64())
                        .map(|value| value as usize);
                    if a_section != Some(section_index) || a_paragraph != Some(paragraph_index) {
                        continue;
                    }
                    if let Some(range) = position.get("range").and_then(|value| value.as_array()) {
                        let start =
                            range.first().and_then(|value| value.as_u64()).unwrap_or(0) as usize;
                        let end =
                            range.get(1).and_then(|value| value.as_u64()).unwrap_or(0) as usize;
                        if end > start && end <= trimmed.len() {
                            spans.push(
                                rune::Span::new(start, end)
                                    .bg(annotation_color(annotation, 0x55), 1.5),
                            );
                        }
                    }
                }
                text_col = text_col.child(
                    text(trimmed)
                        .key(format!("ebook-p-{section_index}-{paragraph_index}"))
                        .font(
                            TextStyle::new(font_size, if is_current { 600.0 } else { 400.0 })
                                .family(rune::Family::Named(design.preset.title_family()))
                                .lh(font_size * 1.55),
                        )
                        .color(if is_match { accent } else { p.ink })
                        .spans(spans)
                        .w_full()
                        .on_layout(move |s: &mut State, rect: [f32; 4]| {
                            if let Some(ebook) = s.ebook.as_mut() {
                                ebook
                                    .paragraph_tops
                                    .insert((section_index, paragraph_index), rect[1]);
                            }
                        }),
                );
            }
        }
        text_col
    };

    let ebook_scroll_offset = ebook.scroll_offset.clone();
    let ebook_scroll_max = ebook.scroll_max.clone();
    col()
        .key("ebook-reader")
        .w_full()
        .h_full()
        .fill(p.ground)
        .selection_group(true)
        .caret_browsing(true)
        .on_selection_change(|s: &mut State, change, _| {
            let captured = change.selection().and_then(|selection| {
                selection.texts().iter().find_map(|text| {
                    let key = text.key()?;
                    let rest = key.strip_prefix("ebook-p-")?;
                    let mut parts = rest.splitn(2, '-');
                    let section_index = parts.next()?.parse::<usize>().ok()?;
                    let paragraph_index = parts.next()?.parse::<usize>().ok()?;
                    let range = text.range();
                    if range.is_empty() {
                        return None;
                    }
                    let content = text.text();
                    let slice = content.get(range.clone()).unwrap_or("").to_owned();
                    if slice.trim().is_empty() {
                        return None;
                    }
                    Some(EbookSelection {
                        section_index,
                        paragraph_index,
                        start: range.start,
                        end: range.end,
                        text: slice,
                    })
                })
            });
            if let Some(ebook) = s.ebook.as_mut() {
                ebook.selection = captured;
                if let Some(annotation_id) = ebook_annotation_at_selection(ebook) {
                    let existing = ebook
                        .annotations
                        .iter()
                        .find(|annotation| annotation.id == annotation_id)
                        .and_then(|annotation| annotation.comment.clone())
                        .unwrap_or_default();
                    s.annotation_comments
                        .entry(annotation_id)
                        .or_insert_with(|| TextEdit::new(&existing));
                }
            }
        })
        .child(toolbar)
        .child(
            row()
                .key("ebook-main")
                .grow(1.0)
                .min_h(0.0)
                .child(
                    col()
                        .key("ebook-scroll")
                        .scroll(ScrollSpec {
                            stick_bottom: false,
                        })
                        .grow(1.0)
                        .min_h(0.0)
                        .on_scroll_offset(move |pos: rune::ScrollPos| {
                            ebook_scroll_offset.set(pos.offset[1]);
                            ebook_scroll_max.set(pos.max[1]);
                        })
                        .child(body_content),
                )
                .child(if ebook.sidebar_open {
                    ebook_annotation_sidebar(s, &design)
                } else {
                    el().key("ebook-sidebar-hidden").w(0.0).h(0.0)
                }),
        )
        .child(
            row()
                .key("ebook-status")
                .w_full()
                .h(24.0)
                .px(10.0)
                .center_y()
                .fill(p.quiet)
                .child(
                    text(format!(
                        "{} sections · text size {:.0}%{}",
                        ebook.sections.len(),
                        ebook.font_scale * 100.0,
                        if ebook.search_matches.is_empty() {
                            String::new()
                        } else {
                            format!(" · {} matches", ebook.search_matches.len())
                        }
                    ))
                    .font(design.caption())
                    .color(p.supporting),
                ),
        )
}
