// Module extracted from main.rs during modularization.
use super::*;
use crate::library::*;

fn workspace_action(
    design: &Design,
    key: String,
    label: impl Into<String>,
    visible: impl Into<String>,
) -> El {
    let p = design.palette;
    let label = label.into();
    let visible = visible.into();
    row()
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .press_on_return()
        .focus_ring(2.0, 2.0, p.focus)
        .h(24.0)
        .px(7.0)
        .center()
        .radius(3.0)
        .fill(p.quiet)
        .hover(p.inset)
        .child(text(visible).font(design.caption()).color(p.ink))
}

pub(crate) fn workspace_question_editor(
    workspace_id: WorkspaceId,
    question_index: usize,
    fallback: &str,
    edit: Option<&TextEdit>,
    workspace_index: usize,
    design: &Design,
    prominent: bool,
) -> El {
    let p = design.palette;
    let style = if prominent {
        design.question()
    } else {
        design.body()
    };
    if let Some(edit) = edit {
        text_input(edit, style)
            .key(format!("workspace-question-text-{question_index}"))
            .label(tr("Research question"))
            .placeholder(tr("Research question"), p.muted)
            .color(p.ink)
            .w_full()
            .min_h(if prominent { 64.0 } else { 44.0 })
            .px(7.0)
            .py(6.0)
            .radius(3.0)
            .fill(p.ground)
            .border(1.0, p.rule)
            .focus_border(p.action)
            .return_inserts_newline(false)
            .on_edit(move |s: &mut State| {
                s.question_editors
                    .entry((workspace_id, question_index))
                    .or_insert_with(|| TextEdit::new(""))
            })
            .on_input_change(move |s: &mut State, _| {
                persist_workspace_question_text(s, workspace_index, question_index)
            })
    } else {
        text(fallback.to_owned()).font(style).color(p.ink).wrap()
    }
}

pub(crate) fn workspace_hypothesis_editor(
    workspace_id: WorkspaceId,
    hypothesis_index: usize,
    fallback: &str,
    edit: Option<&TextEdit>,
    workspace_index: usize,
    design: &Design,
) -> El {
    let p = design.palette;
    if let Some(edit) = edit {
        text_input(edit, design.body())
            .key(format!("workspace-hypothesis-text-{hypothesis_index}"))
            .label(tr("Hypothesis"))
            .placeholder(tr("Hypothesis"), p.muted)
            .color(p.ink)
            .w_full()
            .min_h(46.0)
            .px(7.0)
            .py(4.0)
            .radius(3.0)
            .fill(p.ground)
            .border(1.0, p.rule)
            .focus_border(p.action)
            .return_inserts_newline(true)
            .on_edit(move |s: &mut State| {
                s.hypothesis_editors
                    .entry((workspace_id, hypothesis_index))
                    .or_insert_with(|| TextEdit::new(""))
            })
            .on_input_change(move |s: &mut State, _| {
                persist_workspace_hypothesis_statement(s, workspace_index, hypothesis_index)
            })
    } else {
        text(fallback.to_owned())
            .font(design.body())
            .color(p.ink)
            .wrap()
    }
}

fn status_badge(design: &Design, label: &str, open: bool) -> El {
    let p = design.palette;
    let color = if open { p.success } else { p.muted };
    row()
        .h(20.0)
        .px(6.0)
        .center()
        .radius(2.0)
        .border(1.0, color.alpha(0.55))
        .child(text(label).font(design.caption()).color(color))
}

fn workspace_add_row(
    design: &Design,
    key: &str,
    input_key: &str,
    input_label: &str,
    placeholder: &str,
    button_key: &str,
    button_label: &str,
    button_visible: &str,
    edit: &TextEdit,
    on_edit: fn(&mut State) -> &mut TextEdit,
    on_submit: fn(&mut State, usize),
    on_press: fn(&mut State, usize),
    workspace_index: usize,
) -> El {
    let p = design.palette;
    row()
        .key(key)
        .w_full()
        .gap(6.0)
        .center_y()
        .child(
            text_input(edit, design.body())
                .key(input_key)
                .label(input_label)
                .placeholder(placeholder, p.muted)
                .color(p.ink)
                .w_full()
                .h(design.control_height())
                .px(8.0)
                .radius(3.0)
                .fill(p.ground)
                .border(1.0, p.rule)
                .focus_border(p.action)
                .single_line()
                .on_edit(on_edit)
                .on_submit(move |s: &mut State, _| on_submit(s, workspace_index)),
        )
        .child(
            action_button(design, button_key, button_label, button_visible, false)
                .on_press(move |s: &mut State| on_press(s, workspace_index)),
        )
}

fn workspace_question_card(
    design: &Design,
    state: &State,
    workspace: &studium_core::Workspace,
    workspace_index: usize,
    question_index: usize,
    prominent: bool,
) -> El {
    let p = design.palette;
    let question = &workspace.questions[question_index];
    let open = matches!(question.status, studium_core::ResearchQuestionStatus::Open);
    let status = if open { "Open" } else { "Closed" };
    let toggle_label = if open { "Close" } else { "Reopen" };
    let mut card = col()
        .key(format!("workspace-question-{question_index}"))
        .w_full()
        .gap(8.0)
        .padding(if prominent { 16.0 } else { 12.0 })
        .radius(4.0)
        .fill(if prominent { p.quiet } else { p.quiet })
        .border(1.0, if prominent { p.strong_rule } else { p.rule });
    if prominent {
        card = card.border_sides([0.0, 0.0, 0.0, 3.0], p.lead);
    }
    card = card
        .child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(status_badge(design, status, open))
                .child(
                    text(format!(
                        "P{} · {} linked",
                        question.priority,
                        question.item_ids.len()
                    ))
                    .font(design.caption())
                    .color(p.muted)
                    .grow(1.0),
                )
                .child(
                    workspace_action(
                        design,
                        format!("question-link-{question_index}"),
                        tr("Link selected item to this question"),
                        "Link",
                    )
                    .on_press(move |s: &mut State| {
                        link_selected_item_to_question(s, workspace_index, question_index)
                    }),
                )
                .child(
                    workspace_action(
                        design,
                        format!("question-toggle-{question_index}"),
                        format!("{toggle_label} question"),
                        toggle_label,
                    )
                    .on_press(move |s: &mut State| {
                        toggle_workspace_question_status(s, workspace_index, question_index)
                    }),
                )
                .child(
                    workspace_action(
                        design,
                        format!("question-priority-up-{question_index}"),
                        "Raise priority",
                        "↑",
                    )
                    .on_press(move |s: &mut State| {
                        adjust_workspace_question_priority(s, workspace_index, question_index, -1)
                    }),
                )
                .child(
                    workspace_action(
                        design,
                        format!("question-priority-down-{question_index}"),
                        "Lower priority",
                        "↓",
                    )
                    .on_press(move |s: &mut State| {
                        adjust_workspace_question_priority(s, workspace_index, question_index, 1)
                    }),
                ),
        )
        .child(workspace_question_editor(
            workspace.id,
            question_index,
            &question.text,
            state.question_editors.get(&(workspace.id, question_index)),
            workspace_index,
            design,
            prominent,
        ));
    card
}

fn workspace_hypothesis_card(
    design: &Design,
    state: &State,
    workspace: &studium_core::Workspace,
    workspace_index: usize,
    hypothesis_index: usize,
) -> El {
    let p = design.palette;
    let hypothesis = &workspace.hypotheses[hypothesis_index];
    let confidence = hypothesis.confidence.min(100);
    let support_count = workspace
        .evidence_board
        .iter()
        .filter(|card| card.hypothesis_index == hypothesis_index)
        .count();
    let mut card = col()
        .key(format!("workspace-hypothesis-{hypothesis_index}"))
        .w_full()
        .gap(8.0)
        .padding(12.0)
        .radius(4.0)
        .fill(p.quiet)
        .border(1.0, p.rule)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    text(format!("Hypothesis {}", hypothesis_index + 1))
                        .font(design.section_label())
                        .color(p.muted)
                        .grow(1.0),
                )
                .child(
                    col().w(72.0).h(4.0).radius(2.0).fill(p.inset).child(
                        col()
                            .w(72.0 * confidence as f32 / 100.0)
                            .h(4.0)
                            .radius(2.0)
                            .fill(p.lead),
                    ),
                )
                .child(
                    text(format!("{confidence}% confidence"))
                        .font(design.numeric())
                        .color(p.ink),
                )
                .child(
                    workspace_action(
                        design,
                        format!("hypothesis-confidence-down-{hypothesis_index}"),
                        "Decrease confidence by 10 percent",
                        "−10%",
                    )
                    .on_press(move |s: &mut State| {
                        adjust_workspace_hypothesis_confidence(
                            s,
                            workspace_index,
                            hypothesis_index,
                            -10,
                        )
                    }),
                )
                .child(
                    workspace_action(
                        design,
                        format!("hypothesis-confidence-up-{hypothesis_index}"),
                        "Increase confidence by 10 percent",
                        "+10%",
                    )
                    .on_press(move |s: &mut State| {
                        adjust_workspace_hypothesis_confidence(
                            s,
                            workspace_index,
                            hypothesis_index,
                            10,
                        )
                    }),
                ),
        )
        .child(workspace_hypothesis_editor(
            workspace.id,
            hypothesis_index,
            &hypothesis.statement,
            state
                .hypothesis_editors
                .get(&(workspace.id, hypothesis_index)),
            workspace_index,
            design,
        ))
        .child(
            text(format!(
                "{} linked evidence {}",
                support_count,
                if support_count == 1 { "card" } else { "cards" }
            ))
            .font(design.caption())
            .color(p.muted),
        );
    if !hypothesis.history.is_empty() {
        let mut history = col()
            .key(format!("workspace-hypothesis-history-{hypothesis_index}"))
            .w_full()
            .gap(3.0)
            .padding(8.0)
            .radius(3.0)
            .fill(p.ground)
            .child(section_heading(design, tr("Confidence history")));
        for event in hypothesis.history.iter().rev().take(4).rev() {
            history = history.child(
                row()
                    .w_full()
                    .gap(6.0)
                    .items_start()
                    .child(text(event.at.clone()).font(design.numeric()).color(p.muted))
                    .child(
                        text(event.detail.clone())
                            .font(design.caption())
                            .color(p.supporting)
                            .wrap()
                            .grow(1.0),
                    ),
            );
        }
        card = card.child(history);
    }
    card
}

fn polarity_stance_label(polarity: studium_core::EvidencePolarity) -> &'static str {
    match polarity {
        studium_core::EvidencePolarity::Supports => "Supports",
        studium_core::EvidencePolarity::Contradicts => "Contradicts",
        studium_core::EvidencePolarity::Neutral => "Neutral",
    }
}

fn polarity_color(design: &Design, polarity: studium_core::EvidencePolarity) -> Color {
    let p = design.palette;
    match polarity {
        studium_core::EvidencePolarity::Supports => p.success,
        studium_core::EvidencePolarity::Contradicts => p.error,
        studium_core::EvidencePolarity::Neutral => p.muted,
    }
}

fn workspace_evidence_card(
    design: &Design,
    state: &State,
    items: &[Item],
    workspace_index: usize,
    card: &studium_core::EvidenceCard,
    fieldwork: bool,
) -> El {
    let p = design.palette;
    let evidence_id = card.id;
    let source_item_id = card.source_item_id;
    let source_title = items
        .iter()
        .find(|item| item.id == card.source_item_id)
        .map(Item::title)
        .unwrap_or_else(|| tr("Missing item").to_owned());
    let source_icon = items
        .iter()
        .find(|item| item.id == card.source_item_id)
        .map(|item| match item.kind {
            ItemKind::Note | ItemKind::Annotation => "note",
            _ => "article",
        })
        .unwrap_or("document");
    let polarity = polarity_stance_label(card.polarity);
    let polarity_label = polarity.to_lowercase();
    let source_kind = match card.source_kind {
        studium_core::EvidenceSourceKind::Item => "item",
        studium_core::EvidenceSourceKind::Note => "note",
        studium_core::EvidenceSourceKind::Annotation => "annotation",
    };
    let quote = if card.quote.trim().is_empty() {
        source_title.clone()
    } else {
        card.quote.clone()
    };
    let stance_color = polarity_color(design, card.polarity);
    let quote_field = evidence_quote_field(
        evidence_id,
        quote,
        state.evidence_quotes.get(&card.id),
        design,
    );
    let comment_field =
        evidence_comment_field(evidence_id, state.evidence_comments.get(&card.id), design);
    let comment_text = if state.evidence_comments.contains_key(&card.id) {
        None
    } else if card.comment.trim().is_empty() {
        None
    } else {
        Some(card.comment.clone())
    };
    let mut evidence_col = col().grow(1.0).min_w(0.0).gap(6.0).child(quote_field);
    if let Some(comment) = comment_text {
        evidence_col = evidence_col.child(
            text(comment)
                .font(design.caption())
                .color(p.supporting)
                .wrap(),
        );
    }
    evidence_col = evidence_col.child(comment_field).child(
        row()
            .w_full()
            .gap(6.0)
            .center_y()
            .child(
                text(format!(
                    "{source_kind} · hypothesis {} · {}",
                    card.hypothesis_index + 1,
                    card.created_at
                ))
                .font(design.caption())
                .color(p.muted)
                .grow(1.0)
                .truncate(),
            )
            .child(
                row()
                    .key(format!("evidence-polarity-{}", card.id))
                    .role("button")
                    .label(tr("Cycle evidence polarity"))
                    .focusable(true)
                    .press_on_return()
                    .focus_ring(2.0, 2.0, p.focus)
                    .h(24.0)
                    .px(7.0)
                    .center()
                    .gap(4.0)
                    .radius(3.0)
                    .fill(stance_color.alpha(0.12))
                    .hover(p.inset)
                    .on_press(move |s: &mut State| cycle_evidence_polarity(s, evidence_id))
                    .child(el().w(6.0).h(6.0).radius(3.0).fill(stance_color))
                    .child(
                        text(format!("{polarity} · cycle"))
                            .font(design.caption())
                            .color(stance_color),
                    ),
            )
            .child(
                workspace_action(
                    design,
                    format!("evidence-open-{}", card.id),
                    tr("Open evidence source"),
                    "Open",
                )
                .on_press(move |s: &mut State| open_workspace_evidence_item(s, source_item_id)),
            )
            .child(
                workspace_action(
                    design,
                    format!("evidence-remove-{}", card.id),
                    tr("Remove evidence card"),
                    "Remove",
                )
                .on_press(move |s: &mut State| {
                    remove_workspace_evidence(s, workspace_index, evidence_id)
                }),
            ),
    );
    if fieldwork {
        evidence_col = evidence_col.child(
            row()
                .key(format!("evidence-source-{}", card.id))
                .w_full()
                .gap(6.0)
                .center_y()
                .child(icon(source_icon, p.muted, 14.0))
                .child(
                    text(format!("{source_title} · {polarity_label}"))
                        .font(design.caption())
                        .color(p.supporting)
                        .truncate()
                        .grow(1.0),
                ),
        );
    }
    if fieldwork {
        row()
            .key(format!("evidence-card-{}", card.id))
            .w_full()
            .items_start()
            .fill(p.quiet)
            .radius(4.0)
            .border(1.0, p.rule)
            .child(el().w(3.0).min_h(96.0).fill(stance_color))
            .child(evidence_col.padding(10.0))
            .child(
                col()
                    .w(214.0)
                    .min_h(96.0)
                    .padding(10.0)
                    .gap(4.0)
                    .fill(p.ground)
                    .border_sides([0.0, 0.0, 0.0, 1.0], p.rule)
                    .child(section_heading(design, tr("Source")))
                    .child(
                        row()
                            .w_full()
                            .gap(6.0)
                            .items_start()
                            .child(icon(source_icon, p.lead, 15.0))
                            .child(
                                text(source_title.clone())
                                    .font(design.row_title())
                                    .color(p.ink)
                                    .wrap()
                                    .grow(1.0),
                            ),
                    )
                    .child(
                        text(format!(
                            "{source_kind} · {} · hypothesis {}",
                            polarity_label,
                            card.hypothesis_index + 1
                        ))
                        .font(design.caption())
                        .color(p.muted)
                        .wrap(),
                    ),
            )
    } else {
        let mut card_el = row()
            .key(format!("evidence-card-{}", card.id))
            .w_full()
            .items_start()
            .fill(p.quiet)
            .radius(4.0)
            .border(1.0, p.rule)
            .child(el().w(3.0).min_h(96.0).fill(stance_color))
            .child(evidence_col.padding(10.0));
        if design.preset == LayoutPreset::Marginalia {
            card_el = card_el.child(
                col()
                    .w(168.0)
                    .padding(10.0)
                    .gap(4.0)
                    .border_sides([0.0, 0.0, 0.0, 1.0], p.rule)
                    .child(section_heading(design, tr("Source")))
                    .child(
                        text(source_title.clone())
                            .font(design.row_title())
                            .color(p.ink)
                            .wrap(),
                    )
                    .child(
                        text(format!("{source_kind} · {}", polarity_label))
                            .font(design.caption())
                            .color(p.muted)
                            .wrap(),
                    ),
            );
        }
        card_el
    }
}

fn workspace_queue_entry(
    design: &Design,
    workspace_index: usize,
    entry_index: usize,
    entry: &studium_core::ReadingQueueEntry,
    items: &[Item],
    compact: bool,
) -> El {
    let p = design.palette;
    let item_id = entry.item_id;
    let item = items.iter().find(|item| item.id == entry.item_id);
    let title = item
        .map(Item::title)
        .unwrap_or_else(|| tr("Missing item").to_owned());
    let status_label = match entry.status {
        studium_core::ReadingStatus::Queued => "Queued",
        studium_core::ReadingStatus::Reading => "Reading",
        studium_core::ReadingStatus::Skimmed => "Skimmed",
        studium_core::ReadingStatus::Read => "Read",
        studium_core::ReadingStatus::Archived => "Archived",
    };
    let icon_name = item
        .map(|item| match item.kind {
            ItemKind::Attachment => "attachment",
            ItemKind::Note | ItemKind::Annotation => "note",
            _ => "article",
        })
        .unwrap_or("document");
    let controls = row()
        .gap(3.0)
        .center_y()
        .child(
            workspace_action(
                design,
                format!("queue-up-{entry_index}"),
                "Move queue entry up",
                "↑",
            )
            .on_press(move |s: &mut State| move_queue_entry(s, workspace_index, entry_index, -1)),
        )
        .child(
            workspace_action(
                design,
                format!("queue-down-{entry_index}"),
                "Move queue entry down",
                "↓",
            )
            .on_press(move |s: &mut State| move_queue_entry(s, workspace_index, entry_index, 1)),
        )
        .child(
            workspace_action(
                design,
                format!("queue-status-{entry_index}"),
                "Cycle reading status",
                "Status",
            )
            .on_press(move |s: &mut State| {
                cycle_queue_entry_status(s, workspace_index, entry_index)
            }),
        )
        .child(
            workspace_action(
                design,
                format!("queue-priority-{entry_index}"),
                "Cycle queue priority",
                "Priority",
            )
            .on_press(move |s: &mut State| {
                cycle_queue_entry_priority(s, workspace_index, entry_index)
            }),
        )
        .child(
            workspace_action(
                design,
                format!("mark-read-{entry_index}"),
                "Mark queue entry read",
                "Mark read",
            )
            .on_press(move |s: &mut State| mark_queue_entry_read(s, workspace_index, item_id)),
        );
    if compact {
        col()
            .key(format!("queue-entry-{entry_index}"))
            .w_full()
            .gap(4.0)
            .padding(8.0)
            .radius(3.0)
            .fill(p.quiet)
            .border(1.0, p.rule)
            .child(
                row()
                    .w_full()
                    .gap(6.0)
                    .center_y()
                    .child(icon(icon_name, p.muted, 14.0))
                    .child(
                        text(title)
                            .font(design.body())
                            .color(p.ink)
                            .grow(1.0)
                            .truncate(),
                    ),
            )
            .child(
                text(format!("{status_label} · P{}", entry.priority))
                    .font(design.caption())
                    .color(p.muted),
            )
            .child(controls)
    } else {
        row()
            .key(format!("queue-entry-{entry_index}"))
            .w_full()
            .gap(8.0)
            .center_y()
            .padding(8.0)
            .radius(3.0)
            .fill(p.quiet)
            .border(1.0, p.rule)
            .child(
                text(format!("{}", entry_index + 1))
                    .font(design.numeric())
                    .color(p.muted)
                    .w(18.0),
            )
            .child(icon(icon_name, p.muted, 14.0))
            .child(
                text(title)
                    .font(design.body())
                    .color(p.ink)
                    .grow(1.0)
                    .truncate(),
            )
            .child(
                text(format!("{status_label} · P{}", entry.priority))
                    .font(design.caption())
                    .color(p.muted)
                    .w(86.0),
            )
            .child(controls)
    }
}

fn workspace_evidence_section(
    design: &Design,
    state: &State,
    workspace: &studium_core::Workspace,
    workspace_index: usize,
    fieldwork: bool,
) -> El {
    let p = design.palette;
    let mut section = col().key("workspace-evidence").w_full().gap(8.0);
    section = section.child(
        row()
            .w_full()
            .center_y()
            .gap(8.0)
            .child(
                text(tr("Evidence board"))
                    .font(design.heading())
                    .color(p.ink)
                    .grow(1.0),
            )
            .child(
                text(format!("{}", workspace.evidence_board.len()))
                    .font(design.numeric())
                    .color(p.muted),
            ),
    );
    if workspace.evidence_board.is_empty() {
        return section.child(
            col()
                .key("workspace-evidence-empty")
                .w_full()
                .padding(14.0)
                .radius(4.0)
                .fill(p.quiet)
                .border(1.0, p.rule)
                .child(
                    text(tr(
                        "No evidence recorded yet. Select an item and add it as evidence.",
                    ))
                    .font(design.body())
                    .color(p.supporting)
                    .wrap(),
                ),
        );
    }
    for (stance, heading) in [
        (studium_core::EvidencePolarity::Supports, "Supports"),
        (studium_core::EvidencePolarity::Contradicts, "Contradicts"),
        (studium_core::EvidencePolarity::Neutral, "Neutral"),
    ] {
        let cards: Vec<&studium_core::EvidenceCard> = workspace
            .evidence_board
            .iter()
            .filter(|card| card.polarity == stance)
            .collect();
        if cards.is_empty() {
            continue;
        }
        let color = polarity_color(design, stance);
        let mut group = col()
            .key(format!("evidence-group-{}", heading.to_lowercase()))
            .w_full()
            .gap(6.0)
            .child(
                row()
                    .w_full()
                    .gap(6.0)
                    .center_y()
                    .child(el().w(3.0).h(14.0).radius(1.0).fill(color))
                    .child(
                        text(format!("{heading} · {}", cards.len()))
                            .font(design.section_label())
                            .color(color),
                    )
                    .child(el().grow(1.0).h(1.0).fill(color.alpha(0.25))),
            );
        for card in cards {
            group = group.child(workspace_evidence_card(
                design,
                state,
                &state.items,
                workspace_index,
                card,
                fieldwork,
            ));
        }
        section = section.child(group);
    }
    section
}

pub(crate) fn workspace_pane(workspace_index: usize, state: &State, design: &Design) -> El {
    let p = design.palette;
    let mut root = col()
        .key("workspace-details")
        .grow(1.0)
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .fill(p.ground);
    let Some(workspace) = state.workspaces.get(workspace_index) else {
        return root.child(
            col().w_full().grow(1.0).center().child(
                text(tr("Select a workspace to inspect its research state."))
                    .font(design.body())
                    .color(p.supporting),
            ),
        );
    };
    let fieldwork = design.preset == LayoutPreset::Fieldwork;
    let register = design.preset == LayoutPreset::Register;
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

    let mut header = row()
        .key("workspace-header")
        .w_full()
        .px(20.0)
        .py(12.0)
        .gap(12.0)
        .center_y()
        .fill(p.quiet)
        .border_sides([0.0, 0.0, 1.0, 0.0], p.rule)
        .child(
            row()
                .gap(8.0)
                .center_y()
                .child(icon("workspace", p.lead, 18.0))
                .child(
                    text(tr("Research workspace"))
                        .font(design.section_label())
                        .color(p.muted),
                ),
        )
        .child(
            text(workspace.name.clone())
                .font(design.heading())
                .color(p.ink)
                .grow(1.0)
                .truncate(),
        )
        .child(
            text(format!(
                "{}q · {}h · {}e",
                workspace.questions.len(),
                workspace.hypotheses.len(),
                workspace.evidence_board.len()
            ))
            .font(design.numeric())
            .color(p.muted),
        );
    if !workspace.hypotheses.is_empty() {
        header = header.child(
            action_button(
                design,
                "workspace-add-evidence",
                tr("Add selected item as evidence"),
                tr("Add evidence"),
                false,
            )
            .on_press(move |s: &mut State| add_selected_item_evidence(s, workspace_index)),
        );
    }
    header = header.child(
        action_button(
            design,
            "workspace-enqueue-selected",
            tr("Add selected item to reading queue"),
            tr("Enqueue"),
            false,
        )
        .on_press(move |s: &mut State| enqueue_selected_item_in_workspace(s, workspace_index)),
    );
    root = root.child(header);

    let add_question = workspace_add_row(
        design,
        "workspace-question-add-row",
        "workspace-new-question",
        tr("New research question"),
        tr("Research question"),
        "workspace-add-question",
        tr("Add research question"),
        tr("Add"),
        &state.workspace_question,
        |s: &mut State| &mut s.workspace_question,
        |s: &mut State, workspace_index| add_workspace_question(s, workspace_index),
        |s: &mut State, workspace_index| add_workspace_question(s, workspace_index),
        workspace_index,
    );
    let add_hypothesis = workspace_add_row(
        design,
        "workspace-hypothesis-add-row",
        "workspace-new-hypothesis",
        tr("New hypothesis"),
        tr("Hypothesis"),
        "workspace-add-hypothesis",
        tr("Add hypothesis"),
        tr("Add"),
        &state.workspace_hypothesis,
        |s: &mut State| &mut s.workspace_hypothesis,
        |s: &mut State, workspace_index| add_workspace_hypothesis(s, workspace_index),
        |s: &mut State, workspace_index| add_workspace_hypothesis(s, workspace_index),
        workspace_index,
    );

    let mut questions_col = col()
        .key("workspace-questions")
        .w_full()
        .gap(8.0)
        .child(
            row().w_full().gap(8.0).center_y().child(
                text(tr("Research questions"))
                    .font(design.heading())
                    .color(p.ink),
            ),
        )
        .child(add_question);
    for question_index in 0..workspace.questions.len() {
        let prominent = fieldwork && question_index == 0;
        questions_col = questions_col.child(workspace_question_card(
            design,
            state,
            workspace,
            workspace_index,
            question_index,
            prominent,
        ));
    }

    let mut hypotheses_col = col()
        .key("workspace-hypotheses")
        .w_full()
        .gap(8.0)
        .child(text(tr("Hypotheses")).font(design.heading()).color(p.ink))
        .child(add_hypothesis);
    for hypothesis_index in 0..workspace.hypotheses.len() {
        hypotheses_col = hypotheses_col.child(workspace_hypothesis_card(
            design,
            state,
            workspace,
            workspace_index,
            hypothesis_index,
        ));
    }

    let evidence = workspace_evidence_section(design, state, workspace, workspace_index, fieldwork);

    let mut queue_section = col().key("workspace-queue").w_full().gap(6.0).child(
        row()
            .w_full()
            .gap(8.0)
            .center_y()
            .child(
                text(tr("Reading queue"))
                    .font(design.heading())
                    .color(p.ink)
                    .grow(1.0),
            )
            .child(
                text(format!(
                    "{read} of {} skimmed or read",
                    workspace.reading_queue.len()
                ))
                .key("workspace-reading-progress")
                .font(design.numeric())
                .color(p.muted),
            ),
    );
    if workspace.reading_queue.is_empty() {
        queue_section = queue_section.child(
            text(tr("No reading queue entries yet."))
                .font(design.caption())
                .color(p.muted),
        );
    }
    for (entry_index, entry) in workspace.reading_queue.iter().enumerate() {
        queue_section = queue_section.child(workspace_queue_entry(
            design,
            workspace_index,
            entry_index,
            entry,
            &state.items,
            design.preset != LayoutPreset::Register,
        ));
    }

    let body = if fieldwork {
        let top_row = row()
            .key("workspace-top")
            .w_full()
            .gap(16.0)
            .items_start()
            .child(
                col()
                    .key("workspace-top-primary")
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(14.0)
                    .child(questions_col)
                    .child(hypotheses_col),
            )
            .child(
                col()
                    .key("workspace-top-queue")
                    .w(308.0)
                    .gap(12.0)
                    .padding(10.0)
                    .radius(4.0)
                    .fill(p.quiet)
                    .border(1.0, p.rule)
                    .child(queue_section),
            );
        col()
            .key("workspace-body")
            .w_full()
            .gap(16.0)
            .padding(20.0)
            .child(top_row)
            .child(evidence)
    } else if register {
        col()
            .key("workspace-body")
            .w_full()
            .gap(14.0)
            .padding(18.0)
            .child(
                row()
                    .key("workspace-top")
                    .w_full()
                    .gap(16.0)
                    .items_start()
                    .child(questions_col.grow(1.1).min_w(0.0))
                    .child(hypotheses_col.grow(1.0).min_w(0.0)),
            )
            .child(evidence)
            .child(queue_section)
    } else {
        row()
            .key("workspace-body")
            .w_full()
            .gap(18.0)
            .items_start()
            .padding(20.0)
            .child(
                col()
                    .key("workspace-main")
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(16.0)
                    .child(questions_col)
                    .child(hypotheses_col)
                    .child(evidence),
            )
            .child(
                col()
                    .key("workspace-margin-queue")
                    .w(276.0)
                    .gap(12.0)
                    .padding(12.0)
                    .radius(4.0)
                    .fill(p.quiet)
                    .border(1.0, p.rule)
                    .child(queue_section),
            )
    };
    root = root.child(
        col()
            .key("workspace-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(body),
    );
    root
}

pub(crate) fn collect_external_work(s: &mut State, external_work_id: String) {
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library".to_owned();
        return;
    };
    let Ok(Some(work)) = store.external_work(&external_work_id) else {
        s.status = "External work is no longer cached".to_owned();
        return;
    };
    if let Some(index) = s
        .items
        .iter()
        .position(|item| item_matches_external_work(item, &work))
    {
        s.selected = index;
        s.selected_workspace = None;
        s.refresh_graph_context();
        s.status = "Discovered work is already in the library".to_owned();
        return;
    }
    let Some(library_id) = s
        .items
        .get(s.selected)
        .map(|item| item.library_id)
        .or_else(|| s.items.first().map(|item| item.library_id))
    else {
        s.status = "No library is available for discovered works".to_owned();
        return;
    };
    let Ok(item) = item_from_external_work(library_id, &work) else {
        s.status = "Could not convert discovered work".to_owned();
        return;
    };
    if store
        .apply(studium_core::LibraryCommand::CreateItem { item: item.clone() })
        .is_err()
        || store.link_external_work(item.id, &work.id).is_err()
    {
        s.status = "Could not collect discovered work".to_owned();
        return;
    }
    s.items.push(item);
    s.selected = s.items.len() - 1;
    s.selected_workspace = None;
    s.refresh_graph_context();
    s.status = format!("Collected discovered work '{}'", work.title);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CitationDirection {
    Outgoing,
    Incoming,
}

pub(crate) fn citation_relation(
    center_item_id: ItemId,
    edge: &GraphEdge,
) -> Option<(CitationDirection, ItemId)> {
    let outgoing_first = matches!(
        edge.kind,
        RelationshipKind::Cites | RelationshipKind::References
    );
    let incoming_first = matches!(
        edge.kind,
        RelationshipKind::CitedBy | RelationshipKind::ReferencedBy
    );
    if !outgoing_first && !incoming_first {
        return None;
    }
    let other = if edge.source == center_item_id {
        edge.target
    } else if edge.target == center_item_id {
        edge.source
    } else {
        return None;
    };
    let direction = if outgoing_first {
        if edge.source == center_item_id {
            CitationDirection::Outgoing
        } else {
            CitationDirection::Incoming
        }
    } else if edge.source == center_item_id {
        CitationDirection::Incoming
    } else {
        CitationDirection::Outgoing
    };
    Some((direction, other))
}

pub(crate) fn graph_relationship_row(
    design: &Design,
    key: String,
    prefix: &'static str,
    other_item_id: ItemId,
    title: String,
    edge: &GraphEdge,
) -> El {
    let p = design.palette;
    let direction_word = match prefix {
        "→" => "Outgoing citation",
        "←" => "Incoming citation",
        _ => "Related item",
    };
    let accessible = format!(
        "{direction_word} {title} · {:?} · {:?} · {:.0}%",
        edge.kind,
        edge.provenance,
        edge.confidence * 100.0
    );
    row()
        .key(key)
        .role("button")
        .label(accessible)
        .focusable(true)
        .press_on_return()
        .focus_ring(2.0, 2.0, p.focus)
        .w_full()
        .min_h(28.0)
        .px(6.0)
        .py(3.0)
        .gap(6.0)
        .center_y()
        .radius(3.0)
        .fill(p.ground)
        .border(1.0, p.rule)
        .hover(p.inset)
        .on_press(move |s: &mut State| {
            if let Some(index) = s.items.iter().position(|item| item.id == other_item_id) {
                s.selected = index;
                s.selected_workspace = None;
                s.refresh_graph_context();
            }
        })
        .child(text(prefix).font(design.label()).color(p.lead))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(text(title).font(design.caption()).color(p.ink).truncate())
                .child(
                    text(format!(
                        "{direction_word} · {:?} · {:?} · {:.0}%",
                        edge.kind,
                        edge.provenance,
                        edge.confidence * 100.0
                    ))
                    .font(design.caption())
                    .color(p.muted)
                    .truncate(),
                ),
        )
}

pub(crate) fn graph_relationship_panel(
    design: &Design,
    state: &State,
    center_item_id: ItemId,
) -> El {
    let p = design.palette;
    let title_for = |item_id: ItemId| {
        state
            .items
            .iter()
            .find(|item| item.id == item_id)
            .map(Item::title)
            .unwrap_or_else(|| tr("Missing item").to_owned())
    };
    let mut outgoing = Vec::new();
    let mut incoming = Vec::new();
    let mut other = Vec::new();
    for edge in &state.selected_graph_edges {
        if let Some((direction, other_item_id)) = citation_relation(center_item_id, edge) {
            match direction {
                CitationDirection::Outgoing => outgoing.push((edge, other_item_id)),
                CitationDirection::Incoming => incoming.push((edge, other_item_id)),
            }
        } else {
            let other_item_id = if edge.source == center_item_id {
                edge.target
            } else {
                edge.source
            };
            if state.items.iter().any(|item| item.id == other_item_id) {
                other.push((edge, other_item_id));
            }
        }
    }
    outgoing.sort_by_key(|(edge, id)| (title_for(*id).to_lowercase(), format!("{:?}", edge.kind)));
    incoming.sort_by_key(|(edge, id)| (title_for(*id).to_lowercase(), format!("{:?}", edge.kind)));
    other.sort_by_key(|(edge, id)| (title_for(*id).to_lowercase(), format!("{:?}", edge.kind)));
    let hidden_nodes = state.graph_nodes.len().saturating_sub(7);
    let mut panel = col()
        .key("graph-relationships")
        .w_full()
        .gap(5.0)
        .padding(8.0)
        .radius(4.0)
        .fill(p.ground)
        .border(1.0, p.rule)
        .child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(
                    text(tr("Local graph relationships"))
                        .font(design.section_label())
                        .color(p.muted)
                        .grow(1.0),
                )
                .child(
                    text(format!("{}", state.selected_graph_edges.len()))
                        .font(design.numeric())
                        .color(p.muted),
                ),
        );
    if outgoing.is_empty() && incoming.is_empty() && other.is_empty() {
        panel = panel.child(
            text(tr("No local relationships are known yet."))
                .font(design.caption())
                .color(p.supporting),
        );
    }
    if !outgoing.is_empty() {
        panel = panel.child(
            text(tr("Outgoing references"))
                .font(design.caption())
                .color(p.supporting),
        );
        for (index, (edge, other_item_id)) in outgoing.into_iter().enumerate() {
            panel = panel.child(graph_relationship_row(
                design,
                format!("graph-outgoing-{index}"),
                "→",
                other_item_id,
                title_for(other_item_id),
                edge,
            ));
        }
    }
    if !incoming.is_empty() {
        panel = panel.child(
            text(tr("Incoming citations"))
                .font(design.caption())
                .color(p.supporting),
        );
        for (index, (edge, other_item_id)) in incoming.into_iter().enumerate() {
            panel = panel.child(graph_relationship_row(
                design,
                format!("graph-incoming-{index}"),
                "←",
                other_item_id,
                title_for(other_item_id),
                edge,
            ));
        }
    }
    if !other.is_empty() {
        panel = panel.child(
            text(tr("Other local links"))
                .font(design.caption())
                .color(p.supporting),
        );
        for (index, (edge, other_item_id)) in other.into_iter().enumerate() {
            panel = panel.child(graph_relationship_row(
                design,
                format!("graph-other-{index}"),
                "•",
                other_item_id,
                title_for(other_item_id),
                edge,
            ));
        }
    }
    if hidden_nodes > 0 {
        panel = panel.child(
            text(format!(
                "+{hidden_nodes} more connected {} not shown in the compact map",
                if hidden_nodes == 1 { "node" } else { "nodes" }
            ))
            .key("graph-hidden-count")
            .font(design.caption())
            .color(p.muted)
            .wrap(),
        );
    }
    panel
}

pub(crate) fn discovery_candidates_panel(design: &Design, state: &State) -> El {
    let p = design.palette;
    let panel = col()
        .key("discovery-candidates")
        .w_full()
        .gap(5.0)
        .padding(8.0)
        .radius(4.0)
        .fill(p.ground)
        .border(1.0, p.rule)
        .child(
            text(tr("Ranked research gaps"))
                .font(design.section_label())
                .color(p.muted),
        );
    if state.discovery_candidates.is_empty() {
        return panel.child(
            text(tr(
                "Discover related research to rank unread and missing work.",
            ))
            .font(design.caption())
            .color(p.supporting)
            .wrap(),
        );
    }
    let mut list = col()
        .key("discovery-candidates-list")
        .w_full()
        .gap(4.0)
        .max_h(190.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    for (index, candidate) in state.discovery_candidates.iter().take(5).enumerate() {
        let external_work_id = candidate.work.id.clone();
        let relation = match candidate.relation {
            DiscoveryRelation::Reference => "reference",
            DiscoveryRelation::Citing => "citing work",
        };
        let availability = if candidate.collected_item_id.is_some() {
            "unread in library"
        } else {
            "not in library"
        };
        list = list.child(
            col()
                .key(format!("discovery-candidate-{index}"))
                .role("button")
                .label(format!("Collect {}", candidate.work.title))
                .focusable(true)
                .press_on_return()
                .focus_ring(2.0, 2.0, p.focus)
                .w_full()
                .gap(2.0)
                .padding(5.0)
                .radius(3.0)
                .fill(p.quiet)
                .border(1.0, p.rule)
                .hover(p.inset)
                .on_press(move |s: &mut State| collect_external_work(s, external_work_id.clone()))
                .child(
                    text(candidate.work.title.clone())
                        .font(design.caption())
                        .color(p.ink)
                        .wrap(),
                )
                .child(
                    text(format!(
                        "score {} · {} · {} · cited {}",
                        candidate.score, relation, availability, candidate.work.cited_by_count
                    ))
                    .font(design.caption())
                    .color(p.muted)
                    .wrap(),
                ),
        );
    }
    panel.child(list)
}

pub(crate) fn graph_map(
    design: &Design,
    center_item_id: ItemId,
    center_title: &str,
    nodes: &[GraphNodeView],
    edges: &[GraphEdge],
) -> El {
    let p = design.palette;
    const WIDTH: f32 = 272.0;
    const HEIGHT: f32 = 176.0;
    let center_x = WIDTH / 2.0;
    let center_y = HEIGHT / 2.0;
    let count = nodes.len().min(7);
    let mut map = el()
        .key("knowledge-graph")
        .size(WIDTH, HEIGHT)
        .radius(4.0)
        .fill(p.ground)
        .border(1.0, p.rule)
        .clip_soft(0.0);
    let position = |index: usize| {
        let angle = -std::f32::consts::FRAC_PI_2
            + index as f32 * std::f32::consts::TAU / count.max(1) as f32;
        (
            center_x + angle.cos() * 94.0,
            center_y + angle.sin() * 56.0,
            angle,
        )
    };
    for index in 0..count {
        let (x, y, angle) = position(index);
        let dx = x - center_x;
        let dy = y - center_y;
        let length = (dx * dx + dy * dy).sqrt().max(1.0);
        let edge = nodes[index].item_id.and_then(|item_id| {
            edges.iter().find(|edge| {
                (edge.source == center_item_id && edge.target == item_id)
                    || (edge.source == item_id && edge.target == center_item_id)
            })
        });
        let line_color = if edge.is_some() {
            p.supporting.alpha(0.55)
        } else {
            p.muted.alpha(0.28)
        };
        map = map.child(
            el().key(format!("graph-edge-{index}"))
                .absolute(center_x + dx / 2.0 - length / 2.0, center_y + dy / 2.0)
                .size(length, if edge.is_some() { 1.2 } else { 0.8 })
                .origin(0.5, 0.5)
                .rotate(angle)
                .fill(line_color),
        );
        if let Some(edge) = edge {
            let outgoing = edge.source == center_item_id;
            let t = if outgoing { 0.68 } else { 0.30 };
            let ax = center_x + dx * t;
            let ay = center_y + dy * t;
            let rotation = if outgoing {
                angle
            } else {
                angle + std::f32::consts::PI
            };
            let arrow = Shape::new()
                .view_box(8.0, 8.0)
                .fill_svg("M1 1 L7 4 L1 7 Z", p.supporting);
            map = map.child(
                canvas(arrow)
                    .key(format!("graph-arrow-{index}"))
                    .absolute(ax - 4.0, ay - 4.0)
                    .size(8.0, 8.0)
                    .origin(0.5, 0.5)
                    .rotate(rotation),
            );
        }
    }
    map = map.child(graph_node(
        design,
        "graph-center".to_owned(),
        center_x,
        center_y,
        center_title.to_owned(),
        GraphNodeKind::LocalItem,
        true,
    ));
    for (index, node) in nodes.iter().take(7).enumerate() {
        let (x, y, _) = position(index);
        let item_id = node.item_id;
        let external_work_id = node.external_work_id.clone();
        let mut element = graph_node(
            design,
            format!("graph-node-{index}"),
            x,
            y,
            node.title.clone(),
            node.kind,
            false,
        );
        if let Some(item_id) = item_id {
            element = element
                .role("button")
                .label(format!("Open related item {}", node.title))
                .focusable(true)
                .press_on_return()
                .focus_ring(2.0, 2.0, p.focus)
                .on_press(move |s: &mut State| {
                    if let Some(index) = s.items.iter().position(|item| item.id == item_id) {
                        s.selected = index;
                        s.selected_workspace = None;
                        s.refresh_graph_context();
                    }
                });
        } else if let Some(external_work_id) = external_work_id {
            element = element
                .role("button")
                .label(format!("Collect discovered work {}", node.title))
                .focusable(true)
                .press_on_return()
                .focus_ring(2.0, 2.0, p.focus)
                .on_press(move |s: &mut State| collect_external_work(s, external_work_id.clone()));
        }
        map = map.child(element);
    }
    let hidden = nodes.len().saturating_sub(7);
    let mut wrap = col().key("graph-map-wrap").w_full().gap(4.0).child(map);
    if hidden > 0 {
        wrap = wrap.child(
            text(format!("+{hidden} more nodes in the relationship list"))
                .key("graph-map-hidden-count")
                .font(design.caption())
                .color(p.muted)
                .wrap(),
        );
    }
    wrap
}

pub(crate) fn graph_node(
    design: &Design,
    key: String,
    x: f32,
    y: f32,
    title: String,
    kind: GraphNodeKind,
    center: bool,
) -> El {
    let p = design.palette;
    let color = match kind {
        GraphNodeKind::LocalItem | GraphNodeKind::Note => p.graph_source,
        GraphNodeKind::Annotation => p.graph_topic,
        GraphNodeKind::ExternalWork => p.graph_external,
        GraphNodeKind::Author => p.graph_author,
        GraphNodeKind::Topic => p.graph_topic,
    };
    let glyph = match kind {
        GraphNodeKind::ExternalWork => "◇",
        GraphNodeKind::Author => "●",
        GraphNodeKind::Topic => "◆",
        GraphNodeKind::LocalItem => "▤",
        GraphNodeKind::Note => "✎",
        GraphNodeKind::Annotation => "◆",
    };
    let radius_value = match kind {
        GraphNodeKind::Author => 15.0,
        _ => 3.0,
    };
    let mut node = el()
        .key(key)
        .absolute((x - 39.0).max(2.0), (y - 15.0).max(2.0))
        .size(78.0, 30.0)
        .center()
        .radius(radius_value)
        .fill(if center { p.quiet } else { color.alpha(0.13) })
        .border(
            1.0,
            if center {
                p.strong_rule
            } else {
                color.alpha(0.7)
            },
        );
    if kind == GraphNodeKind::ExternalWork {
        node = node.border_dash(4.0, 3.0);
    }
    node.child(
        row()
            .gap(3.0)
            .center_y()
            .child(text(glyph).font(design.caption()).color(color))
            .child(
                text(title)
                    .font(design.caption())
                    .color(p.ink)
                    .truncate()
                    .grow(1.0),
            ),
    )
}

pub(crate) fn creator_edit_for_key<'a>(
    s: &'a mut State,
    index: usize,
    key: &str,
) -> &'a mut TextEdit {
    let row = &mut s.creator_editor.rows[index];
    match key {
        "first" => &mut row.first,
        "last" => &mut row.last,
        "organization" => &mut row.organization,
        "role" => &mut row.role,
        _ => unreachable!("unknown creator editor key"),
    }
}

pub(crate) fn creator_input(
    design: &Design,
    index: usize,
    key: &'static str,
    placeholder: &'static str,
    edit: &TextEdit,
    width: f32,
) -> El {
    let p = design.palette;
    text_input(edit, design.caption())
        .key(format!("creator-{index}-{key}"))
        .label(placeholder)
        .placeholder(placeholder, p.muted)
        .color(p.ink)
        .w(width)
        .h(design.control_height())
        .px(6.0)
        .py(3.0)
        .radius(3.0)
        .fill(p.ground)
        .border(1.0, p.rule)
        .focus_border(p.action)
        .single_line()
        .on_edit(move |s: &mut State| creator_edit_for_key(s, index, key))
        .on_input_change(move |s: &mut State, _| persist_creator_rows(s))
}

pub(crate) fn editor_creators(s: &State) -> Result<Vec<studium_core::Creator>, String> {
    let mut creators = Vec::new();
    for row in &s.creator_editor.rows {
        let organization = row.organization.text.trim();
        let first = row.first.text.trim();
        let last = row.last.text.trim();
        let empty = match row.mode {
            CreatorNameMode::Organization => organization.is_empty(),
            CreatorNameMode::Person => first.is_empty() && last.is_empty(),
        };
        if empty {
            continue;
        }
        let name = match row.mode {
            CreatorNameMode::Organization => studium_core::CreatorName::Organization {
                name: organization.to_owned(),
            },
            CreatorNameMode::Person => studium_core::CreatorName::Person {
                first: first.to_owned(),
                last: last.to_owned(),
            },
        };
        name.validate().map_err(|error| error.to_string())?;
        let role_text = row.role.text.trim();
        let role = if role_text.is_empty() {
            studium_core::CreatorRole::Author
        } else {
            studium_core::CreatorRole::parse(role_text).map_err(|error| error.to_string())?
        };
        creators.push(studium_core::Creator {
            name,
            role,
            order: creators.len() as u32,
        });
    }
    Ok(creators)
}

pub(crate) fn persist_creator_rows(s: &mut State) {
    let Some(item_id) = s.creator_editor.item_id else {
        return;
    };
    let creators = match editor_creators(s) {
        Ok(creators) => creators,
        Err(error) => {
            s.status = format!("Creator not saved: {error}");
            return;
        }
    };
    if let Some(item) = s.items.iter_mut().find(|item| item.id == item_id) {
        item.creators = creators.clone();
        item.modified_at = studium_core::time::now_iso8601();
    }
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        apply_undoable(
            s,
            &mut store,
            studium_core::LibraryCommand::UpdateItemCreators { item_id, creators },
            "creator editing",
        );
    }
}

pub(crate) fn add_creator_row(s: &mut State) {
    s.creator_editor.rows.push(CreatorRowEditor::blank());
}

pub(crate) const CREATOR_ROLE_CYCLE: &[&str] = &[
    "author",
    "editor",
    "translator",
    "contributor",
    "bookAuthor",
    "seriesEditor",
    "interviewer",
    "interviewee",
    "director",
    "composer",
];

pub(crate) fn cycle_creator_role(s: &mut State, index: usize) {
    let Some(row) = s.creator_editor.rows.get_mut(index) else {
        return;
    };
    let current = row.role.text.trim().to_owned();
    let next = CREATOR_ROLE_CYCLE
        .iter()
        .position(|role| *role == current)
        .map(|position| CREATOR_ROLE_CYCLE[(position + 1) % CREATOR_ROLE_CYCLE.len()])
        .unwrap_or(CREATOR_ROLE_CYCLE[0]);
    row.role.text = next.to_owned();
    persist_creator_rows(s);
}

pub(crate) fn remove_creator_row(s: &mut State, index: usize) {
    if index < s.creator_editor.rows.len() {
        s.creator_editor.rows.remove(index);
        persist_creator_rows(s);
    }
}

#[derive(Clone, Copy)]
pub(crate) struct CreatorRowDrag(usize);

pub(crate) fn reorder_creator_rows(s: &mut State, from: usize, to: usize) {
    let len = s.creator_editor.rows.len();
    if from >= len || to >= len || from == to {
        return;
    }
    let row = s.creator_editor.rows.remove(from);
    s.creator_editor.rows.insert(to, row);
    persist_creator_rows(s);
}

pub(crate) fn move_creator_row(s: &mut State, index: usize, delta: i32) {
    let len = s.creator_editor.rows.len();
    let Some(target) = index.checked_add_signed(delta as isize) else {
        return;
    };
    if target >= len {
        return;
    }
    s.creator_editor.rows.swap(index, target);
    persist_creator_rows(s);
}

pub(crate) fn toggle_creator_name_mode(s: &mut State, index: usize) {
    let Some(row) = s.creator_editor.rows.get_mut(index) else {
        return;
    };
    match row.mode {
        CreatorNameMode::Person => {
            if row.organization.text.trim().is_empty() {
                let first = row.first.text.trim();
                let last = row.last.text.trim();
                let combined = if first.is_empty() {
                    last.to_owned()
                } else if last.is_empty() {
                    first.to_owned()
                } else {
                    format!("{first} {last}")
                };
                row.organization.text = combined;
            }
            row.mode = CreatorNameMode::Organization;
        }
        CreatorNameMode::Organization => {
            if row.first.text.trim().is_empty() && row.last.text.trim().is_empty() {
                row.last.text = row.organization.text.trim().to_owned();
            }
            row.mode = CreatorNameMode::Person;
        }
    }
    persist_creator_rows(s);
}

pub(crate) fn creator_editor_section(design: &Design, state: &State) -> El {
    let p = design.palette;
    let mut section = col().key("detail-Creators").w_full().gap(5.0).child(
        text(tr("Creators"))
            .font(design.section_label())
            .color(p.muted),
    );
    for (index, row_state) in state.creator_editor.rows.iter().enumerate() {
        let mut name_row = row()
            .key(format!("creator-name-row-{index}"))
            .w_full()
            .gap(4.0)
            .items_start();
        match row_state.mode {
            CreatorNameMode::Person => {
                name_row = name_row
                    .child(creator_input(
                        design,
                        index,
                        "first",
                        "First",
                        &row_state.first,
                        76.0,
                    ))
                    .child(creator_input(
                        design,
                        index,
                        "last",
                        "Last",
                        &row_state.last,
                        76.0,
                    ));
            }
            CreatorNameMode::Organization => {
                name_row = name_row.child(creator_input(
                    design,
                    index,
                    "organization",
                    "Organization",
                    &row_state.organization,
                    152.0,
                ));
            }
        }
        name_row = name_row.child(creator_input(
            design,
            index,
            "role",
            "Role",
            &row_state.role,
            82.0,
        ));
        section = section.child(
            col()
                .key(format!("creator-row-{index}"))
                .w_full()
                .gap(4.0)
                .padding(6.0)
                .radius(3.0)
                .fill(p.ground)
                .border(1.0, p.rule)
                .drag_payload(CreatorRowDrag(index))
                .accepts_payload(move |_s: &State, payload| payload.is::<CreatorRowDrag>())
                .on_payload_drop(move |s: &mut State, payload, _point, _| {
                    if let Some(dragged) = payload.downcast_ref::<CreatorRowDrag>() {
                        reorder_creator_rows(s, dragged.0, index);
                    }
                })
                .child(name_row)
                .child(
                    row()
                        .key(format!("creator-controls-{index}"))
                        .w_full()
                        .gap(3.0)
                        .center_y()
                        .child(
                            workspace_action(
                                design,
                                format!("creator-mode-{index}"),
                                tr("Switch creator between person and organization"),
                                match row_state.mode {
                                    CreatorNameMode::Person => "Person",
                                    CreatorNameMode::Organization => "Organization",
                                },
                            )
                            .on_press(move |s: &mut State| toggle_creator_name_mode(s, index)),
                        )
                        .child(
                            workspace_action(
                                design,
                                format!("creator-role-cycle-{index}"),
                                tr("Cycle creator role"),
                                "role ⟳",
                            )
                            .on_press(move |s: &mut State| cycle_creator_role(s, index)),
                        )
                        .child(
                            workspace_action(
                                design,
                                format!("creator-up-{index}"),
                                tr("Move creator earlier"),
                                "↑",
                            )
                            .on_press(move |s: &mut State| move_creator_row(s, index, -1)),
                        )
                        .child(
                            workspace_action(
                                design,
                                format!("creator-down-{index}"),
                                tr("Move creator later"),
                                "↓",
                            )
                            .on_press(move |s: &mut State| move_creator_row(s, index, 1)),
                        )
                        .child(
                            workspace_action(
                                design,
                                format!("creator-remove-{index}"),
                                tr("Remove creator"),
                                tr("Remove"),
                            )
                            .on_press(move |s: &mut State| remove_creator_row(s, index)),
                        ),
                ),
        );
    }
    section.child(
        workspace_action(
            design,
            "creator-add".to_owned(),
            tr("Add creator"),
            tr("Add creator"),
        )
        .on_press(|s: &mut State| add_creator_row(s)),
    )
}

pub(crate) fn add_tag_to_selected(s: &mut State) {
    add_tag_to_selected_with(s, None);
}

pub(crate) fn add_tag_to_selected_with(s: &mut State, tag_override: Option<String>) {
    let Some(item_id) = s.tag_editor.item_id else {
        return;
    };
    let tag = tag_override.unwrap_or_else(|| s.tag_editor.new_tag.text.trim().to_owned());
    if tag.is_empty() {
        return;
    }
    if s.items
        .iter()
        .find(|item| item.id == item_id)
        .is_some_and(|item| item.tags.contains(&tag))
    {
        s.status = format!("Tag '{tag}' already exists");
        return;
    }
    if let Some(item) = s.items.iter_mut().find(|item| item.id == item_id) {
        let _ = item.add_tag(tag.clone());
        item.modified_at = studium_core::time::now_iso8601();
    }
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        apply_undoable(
            s,
            &mut store,
            studium_core::LibraryCommand::AddTag {
                item_id,
                tag: tag.clone(),
            },
            "tag addition",
        );
    }
    s.tag_editor.new_tag = TextEdit::default();
}

pub(crate) fn remove_tag_from_item(s: &mut State, item_id: ItemId, tag: String) {
    if let Some(item) = s.items.iter_mut().find(|item| item.id == item_id) {
        item.tags.remove(&tag);
        item.modified_at = studium_core::time::now_iso8601();
    }
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        apply_undoable(
            s,
            &mut store,
            studium_core::LibraryCommand::RemoveTag { item_id, tag },
            "tag removal",
        );
    }
}

pub(crate) fn rename_tag_globally(s: &mut State, old_tag: &str, new_tag: String) {
    let new_tag = new_tag.trim().to_owned();
    s.tag_renaming = None;
    if new_tag.is_empty() || new_tag == old_tag {
        return;
    }
    let mut renamed = 0usize;
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        for item in s.items.iter_mut() {
            if !item.tags.remove(old_tag) {
                continue;
            }
            item.tags.insert(new_tag.clone());
            item.modified_at = studium_core::time::now_iso8601();
            let _ = store.upsert_item(item);
            renamed += 1;
        }
    }
    if let Some(color) = s.tag_colors.remove(old_tag) {
        s.tag_colors.insert(new_tag.clone(), color);
    }
    if s.selected_tags.remove(old_tag) {
        s.selected_tags.insert(new_tag.clone());
    }
    s.status = format!("Renamed tag '{old_tag}' to '{new_tag}' on {renamed} item(s)");
}

pub(crate) fn commit_tag_rename(s: &mut State) {
    let Some((old_tag, editor)) = s.tag_renaming.take() else {
        return;
    };
    let new_tag = editor.text.trim().to_owned();
    rename_tag_globally(s, &old_tag, new_tag);
}

pub(crate) fn delete_tag_globally(s: &mut State, tag: &str) {
    let mut removed = 0usize;
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        for item in s.items.iter_mut() {
            if !item.tags.remove(tag) {
                continue;
            }
            item.modified_at = studium_core::time::now_iso8601();
            let _ = store.upsert_item(item);
            removed += 1;
        }
    }
    s.tag_colors.remove(tag);
    s.selected_tags.remove(tag);
    s.status = format!("Deleted tag '{tag}' from {removed} item(s)");
}

pub(crate) fn feed_enrichment_enabled(s: &State) -> bool {
    Store::open(s.db_path.clone())
        .ok()
        .and_then(|store| store.ui_state("feeds.enrich").ok().flatten())
        .map(|value| value != "false")
        .unwrap_or(true)
}

pub(crate) fn toggle_feed_enrichment(s: &mut State) {
    let next = !feed_enrichment_enabled(s);
    if let Ok(store) = Store::open(s.db_path.clone()) {
        let _ = store.set_ui_state("feeds.enrich", if next { "true" } else { "false" });
    }
    s.status = if next {
        tr("Feed enrichment enabled").to_string()
    } else {
        tr("Feed enrichment disabled").to_string()
    };
}

pub(crate) fn reader_error_status(error: &str, path: &std::path::Path) -> String {
    if !path.exists() {
        format!(
            "This file is missing — it may have been moved or deleted: {}",
            path.display()
        )
    } else {
        error.to_owned()
    }
}

pub(crate) fn extract_note_links(text: &str) -> Vec<String> {
    let mut links = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("[[") {
        rest = &rest[start + 2..];
        let Some(end) = rest.find("]]") else {
            break;
        };
        let target = rest[..end].trim();
        if !target.is_empty() {
            links.push(target.to_string());
        }
        rest = &rest[end + 2..];
    }
    links
}

pub(crate) fn note_backlinks(
    note_texts: &BTreeMap<ItemId, String>,
    target_title: &str,
) -> Vec<ItemId> {
    note_texts
        .iter()
        .filter(|(_, text)| {
            extract_note_links(text)
                .iter()
                .any(|link| link.eq_ignore_ascii_case(target_title))
        })
        .map(|(note_item, _)| *note_item)
        .collect()
}

pub(crate) fn backlinks_section(design: &Design, state: &State, item: &Item) -> Option<El> {
    let p = design.palette;
    let title = item.title();
    if title.is_empty() {
        return None;
    }
    let backlinks = note_backlinks(&state.note_texts, &title)
        .into_iter()
        .filter(|note_item| *note_item != item.id)
        .collect::<Vec<_>>();
    if backlinks.is_empty() {
        return None;
    }
    let mut section = col().key("detail-backlinks").w_full().gap(5.0).child(
        text(tr("Linked From"))
            .font(design.section_label())
            .color(p.muted),
    );
    for note_item in backlinks {
        let label = state
            .items
            .iter()
            .find(|candidate| candidate.id == note_item)
            .map(|note| {
                let text = state
                    .note_texts
                    .get(&note_item)
                    .cloned()
                    .unwrap_or_default();
                let first_line = text.lines().next().unwrap_or("").trim().to_string();
                if first_line.is_empty() {
                    note.title()
                } else {
                    first_line.chars().take(72).collect()
                }
            })
            .unwrap_or_else(|| "Note".to_owned());
        section = section.child(
            row()
                .key(format!("backlink-{note_item}"))
                .role("button")
                .label(format!("Open note {label}"))
                .focusable(true)
                .press_on_return()
                .focus_ring(2.0, 2.0, p.focus)
                .w_full()
                .min_h(26.0)
                .px(7.0)
                .center_y()
                .radius(3.0)
                .fill(p.ground)
                .border(1.0, p.rule)
                .hover(p.inset)
                .child(
                    text(label)
                        .font(design.caption())
                        .color(p.ink)
                        .grow(1.0)
                        .truncate(),
                )
                .on_press(move |s: &mut State| {
                    if let Some(index) = s
                        .items
                        .iter()
                        .position(|candidate| candidate.id == note_item)
                    {
                        s.selected = index;
                        s.selection.clear();
                    }
                }),
        );
    }
    Some(section)
}

pub(crate) fn tag_editor_section(design: &Design, state: &State, item: &Item) -> El {
    let p = design.palette;
    let mut section = col()
        .key("detail-Tags")
        .w_full()
        .gap(5.0)
        .child(text(tr("Tags")).font(design.section_label()).color(p.muted));
    for tag in &item.tags {
        let tag_value = tag.clone();
        let item_id = item.id;
        section = section.child(
            row()
                .key(format!("tag-chip-{tag}"))
                .w_full()
                .min_h(26.0)
                .gap(5.0)
                .center_y()
                .padding(4.0)
                .radius(3.0)
                .fill(p.ground)
                .border(1.0, p.rule)
                .child(
                    text(tag.clone())
                        .font(design.caption())
                        .color(p.ink)
                        .grow(1.0)
                        .truncate(),
                )
                .child(
                    workspace_action(
                        design,
                        format!("tag-remove-{tag}"),
                        format!("Remove tag {tag}"),
                        tr("Remove"),
                    )
                    .on_press(move |s: &mut State| {
                        remove_tag_from_item(s, item_id, tag_value.clone())
                    }),
                ),
        );
    }
    let mut section = section.child(
        row()
            .key("tag-add-row")
            .w_full()
            .gap(5.0)
            .center_y()
            .child(
                text_input(&state.tag_editor.new_tag, design.body())
                    .key("tag-new")
                    .label(tr("Add tag"))
                    .placeholder(tr("Add tag"), p.muted)
                    .color(p.ink)
                    .w_full()
                    .h(design.control_height())
                    .px(7.0)
                    .py(3.0)
                    .radius(3.0)
                    .fill(p.ground)
                    .border(1.0, p.rule)
                    .focus_border(p.action)
                    .single_line()
                    .on_edit(|s: &mut State| &mut s.tag_editor.new_tag)
                    .on_submit(|s: &mut State, _| add_tag_to_selected(s)),
            )
            .child(
                quiet_button(design, "tag-add", tr("Add tag"), tr("Add"))
                    .on_press(|s: &mut State| add_tag_to_selected(s)),
            ),
    );
    let query = state.tag_editor.new_tag.text.trim().to_lowercase();
    if !query.is_empty() {
        if let Some(editing) = state.tag_editor.item_id {
            let existing: BTreeSet<String> = state
                .items
                .iter()
                .filter(|item| !item.deleted)
                .flat_map(|item| item.tags.iter().cloned())
                .collect();
            let current: Vec<String> = state
                .items
                .iter()
                .find(|item| item.id == editing)
                .map(|item| item.tags.iter().cloned().collect())
                .unwrap_or_default();
            let mut matches: Vec<String> = existing
                .iter()
                .filter(|tag| {
                    tag.to_lowercase().contains(&query)
                        && **tag != state.tag_editor.new_tag.text.trim()
                        && !current.contains(tag)
                })
                .cloned()
                .collect();
            matches.sort();
            matches.truncate(5);
            for (index, tag) in matches.into_iter().enumerate() {
                let applied = tag.clone();
                section = section.child(
                    workspace_action(
                        design,
                        format!("tag-suggestion-{index}"),
                        format!("Apply tag suggestion {tag}"),
                        tag,
                    )
                    .on_press(move |s: &mut State| {
                        add_tag_to_selected_with(s, Some(applied.clone()))
                    }),
                );
            }
        }
    }
    section
}

pub(crate) fn add_related_edge(s: &mut State, source: ItemId, target: ItemId) {
    let edge = GraphEdge {
        source,
        target,
        kind: RelationshipKind::UserRelated,
        provenance: Provenance::User,
        confidence: 1.0,
        evidence: None,
    };
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        return;
    };
    if store
        .graph_edges(source)
        .unwrap_or_default()
        .iter()
        .any(|existing| {
            existing.kind == RelationshipKind::UserRelated
                && existing.provenance == Provenance::User
                && ((existing.source == source && existing.target == target)
                    || (existing.source == target && existing.target == source))
        })
    {
        s.related_item_input = TextEdit::default();
        s.refresh_graph_context();
        s.status = "Items are already related".to_owned();
        return;
    }
    if store
        .apply(studium_core::LibraryCommand::AddGraphEdge { edge })
        .is_err()
    {
        s.status = "Could not add related item".to_owned();
        return;
    }
    s.related_item_input = TextEdit::default();
    s.refresh_graph_context();
    s.status = "Added related item".to_owned();
}

pub(crate) fn add_related_item_from_editor(s: &mut State) {
    let query = s.related_item_input.text.trim().to_lowercase();
    if query.is_empty() {
        s.status = "Enter a related item title".to_owned();
        return;
    }
    let Some(source) = s.items.get(s.selected).map(|item| item.id) else {
        return;
    };
    let Some(target) = s
        .items
        .iter()
        .filter(|item| {
            item.id != source
                && !item.deleted
                && !matches!(
                    item.kind,
                    ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
                )
        })
        .find(|item| item.title().to_lowercase().contains(&query))
        .map(|item| item.id)
    else {
        s.status = format!("No library item matches '{query}'");
        return;
    };
    add_related_edge(s, source, target);
}

pub(crate) fn move_detail_note(s: &mut State, note_item_id: ItemId, delta: i32) {
    let Some(parent) = s
        .selected_notes
        .iter()
        .find(|note| note.item_id == note_item_id)
        .and_then(|note| note.parent_item_id)
    else {
        return;
    };
    let Ok(store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library".to_owned();
        return;
    };
    match store.move_child_note(parent, note_item_id, delta) {
        Ok(true) => {
            s.selected_notes = store.notes_for_item(parent).unwrap_or_default();
            s.status = "Reordered note".to_owned();
        }
        Ok(false) => {
            s.status = "Note cannot move further".to_owned();
        }
        Err(_) => {
            s.status = "Could not reorder note".to_owned();
        }
    }
}

pub(crate) fn select_item_by_id(s: &mut State, item_id: ItemId) {
    if let Some(index) = s.items.iter().position(|item| item.id == item_id) {
        s.selected = index;
        s.selected_workspace = None;
        park_active_reader(s);
        s.refresh_graph_context();
    }
}

pub(crate) fn remove_related_item(s: &mut State, other: ItemId) {
    let Some(source) = s.items.get(s.selected).map(|item| item.id) else {
        return;
    };
    let edge = GraphEdge {
        source,
        target: other,
        kind: RelationshipKind::UserRelated,
        provenance: Provenance::User,
        confidence: 1.0,
        evidence: None,
    };
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        return;
    };
    if store
        .apply(studium_core::LibraryCommand::RemoveGraphEdge { edge })
        .is_err()
    {
        s.status = "Could not remove related item".to_owned();
        return;
    }
    s.refresh_graph_context();
    s.status = "Removed related item".to_owned();
}

pub(crate) fn citation_sort_key(item: &Item) -> (String, String, String) {
    let family = item
        .creators
        .first()
        .map(|creator| match &creator.name {
            studium_core::CreatorName::Person { last, .. } => last.clone(),
            studium_core::CreatorName::Organization { name } => name.clone(),
        })
        .unwrap_or_default()
        .to_lowercase();
    (
        family,
        item.fields
            .get("date")
            .map(|value| value.as_text())
            .unwrap_or_default(),
        item.title().to_lowercase(),
    )
}

pub(crate) fn copy_selected_citation(s: &mut State, tx: &mut Tx, bibliography: bool) {
    // Batch across the multi-selection when present, ordered deterministically by
    // first-creator family name, then date, then title — reference bibliography order.
    let mut chosen: Vec<&Item> = if s.selection.is_empty() {
        s.items.get(s.selected).into_iter().collect()
    } else {
        s.items
            .iter()
            .filter(|item| s.selection.contains(&item.id))
            .collect()
    };
    chosen.sort_by_key(|item| citation_sort_key(item));
    if chosen.is_empty() {
        s.status = "Select an item before copying citation text".to_owned();
        return;
    }
    let single = chosen.len() == 1;
    let formatted = if bibliography {
        format_bibliography(&chosen, &citation_style(s)).map(|entries| entries.join("\n"))
    } else {
        let citations = chosen
            .iter()
            .map(|item| {
                let locator = s
                    .reader
                    .as_ref()
                    .filter(|reader| reader.item_id == item.id)
                    .map(|reader| (reader.primary.page + 1).to_string());
                studium_cite::format_citations_with_locator(
                    &[item],
                    &citation_style(s),
                    locator.as_deref(),
                )
                .map(|items| items.join("; "))
            })
            .collect::<Result<Vec<String>, _>>();
        citations.map(|items| items.join("; "))
    };
    let (text, fallback) = match formatted {
        Ok(text) if !text.trim().is_empty() => (text, false),
        _ => (fallback_reference(chosen[0]), true),
    };
    let label = if bibliography {
        if single {
            "bibliography entry"
        } else {
            "bibliography entries"
        }
    } else {
        if single { "citation" } else { "citations" }
    };
    tx.copy_then(text, move |s: &mut State, result, _| {
        s.status = if result.is_ok() {
            if fallback {
                format!("Copied fallback {label}")
            } else {
                format!("Copied APA {label}")
            }
        } else {
            format!("Could not copy {label}")
        };
    });
}

pub(crate) const BIBLIOGRAPHIC_ITEM_KINDS: [ItemKind; 37] = [
    ItemKind::Artwork,
    ItemKind::AudioRecording,
    ItemKind::Bill,
    ItemKind::BlogPost,
    ItemKind::Book,
    ItemKind::BookSection,
    ItemKind::Case,
    ItemKind::ComputerProgram,
    ItemKind::ConferencePaper,
    ItemKind::Dataset,
    ItemKind::DictionaryEntry,
    ItemKind::Document,
    ItemKind::Email,
    ItemKind::EncyclopediaArticle,
    ItemKind::Film,
    ItemKind::ForumPost,
    ItemKind::Hearing,
    ItemKind::InstantMessage,
    ItemKind::Interview,
    ItemKind::JournalArticle,
    ItemKind::Letter,
    ItemKind::MagazineArticle,
    ItemKind::Manuscript,
    ItemKind::Map,
    ItemKind::NewspaperArticle,
    ItemKind::Patent,
    ItemKind::Podcast,
    ItemKind::Preprint,
    ItemKind::Presentation,
    ItemKind::RadioBroadcast,
    ItemKind::Report,
    ItemKind::Standard,
    ItemKind::Statute,
    ItemKind::Thesis,
    ItemKind::TvBroadcast,
    ItemKind::VideoRecording,
    ItemKind::Webpage,
];

pub(crate) fn change_selected_item_kind(s: &mut State, kind: ItemKind) {
    let Some(item) = s.items.get(s.selected).cloned() else {
        return;
    };
    if matches!(
        item.kind,
        ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
    ) {
        s.status = "Child item types cannot be changed".to_owned();
        return;
    }
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library".to_owned();
        return;
    };
    if store
        .apply(studium_core::LibraryCommand::ChangeItemKind {
            item_id: item.id,
            kind,
        })
        .is_err()
    {
        s.status = "Could not change item type".to_owned();
        return;
    }
    if let Ok(Some(updated)) = store.item(item.id) {
        if let Some(slot) = s.items.iter_mut().find(|slot| slot.id == item.id) {
            *slot = updated;
        }
    }
    s.status = format!("Changed item type to {}", kind.as_str());
}

pub(crate) fn item_type_section(design: &Design, open: bool, item: &Item) -> El {
    let p = design.palette;
    let mut section = col()
        .key("item-type-editor")
        .w_full()
        .gap(5.0)
        .child(
            text(tr("Item Type"))
                .font(design.section_label())
                .color(p.muted),
        )
        .child(
            row()
                .key("item-type-toggle")
                .role("button")
                .label(format!(
                    "Change item type (currently {})",
                    humanize_kind(&item.kind)
                ))
                .focusable(true)
                .press_on_return()
                .focus_ring(2.0, 2.0, p.focus)
                .w_full()
                .h(design.control_height())
                .px(8.0)
                .center_y()
                .radius(3.0)
                .fill(p.ground)
                .border(1.0, p.rule)
                .hover(p.inset)
                .on_press(|s: &mut State| s.type_picker_open = !s.type_picker_open)
                .child(
                    text(humanize_kind(&item.kind))
                        .font(design.body())
                        .color(p.ink)
                        .grow(1.0),
                )
                .child(
                    text(if open { "▾" } else { "▸" })
                        .font(design.caption())
                        .color(p.supporting),
                ),
        );
    if open {
        let mut options = col().key("item-type-options").w_full().gap(1.0);
        for kind in BIBLIOGRAPHIC_ITEM_KINDS {
            let selected = kind == item.kind;
            options = options.child(
                row()
                    .key(format!("item-type-{}", kind.as_str()))
                    .role("button")
                    .label(format!("Change item type to {}", humanize_kind(&kind)))
                    .focusable(true)
                    .press_on_return()
                    .focus_ring(2.0, 2.0, p.focus)
                    .w_full()
                    .h(26.0)
                    .px(7.0)
                    .center_y()
                    .radius(3.0)
                    .fill(if selected {
                        p.selected
                    } else {
                        Color::TRANSPARENT
                    })
                    .hover(p.inset)
                    .on_press(move |s: &mut State| {
                        change_selected_item_kind(s, kind);
                        s.type_picker_open = false;
                    })
                    .child(
                        text(humanize_kind(&kind))
                            .font(design.caption())
                            .color(if selected { p.ink } else { p.supporting }),
                    ),
            );
        }
        section = section.child(
            options
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .w_full()
                .h(132.0)
                .px(2.0)
                .py(2.0)
                .radius(3.0)
                .border(1.0, p.rule),
        );
    }
    section
}

pub(crate) fn duplicate_review_section(design: &Design, state: &State, item: &Item) -> Option<El> {
    let p = design.palette;
    if state.special_view != Some(LibrarySpecialView::Duplicates) {
        return None;
    }
    let duplicate_item_id = duplicate_partners(&state.items, item.id).first().copied()?;
    let duplicate = state
        .items
        .iter()
        .find(|candidate| candidate.id == duplicate_item_id)?;
    let group_indices = duplicate_group_indices(&state.items, item.id);
    let mut versions = col().key("duplicate-version-options").w_full().gap(3.0);
    for (position, item_index) in group_indices.iter().copied().enumerate() {
        let Some(candidate) = state.items.get(item_index) else {
            continue;
        };
        let selected = candidate.id == item.id;
        versions = versions.child(
            row()
                .key(format!("duplicate-version-{position}"))
                .role("button")
                .label(format!(
                    "Use {} added {} as merge primary",
                    candidate.title(),
                    candidate.created_at
                ))
                .focusable(true)
                .press_on_return()
                .focus_ring(2.0, 2.0, p.focus)
                .w_full()
                .min_h(30.0)
                .px(8.0)
                .py(4.0)
                .center_y()
                .radius(3.0)
                .fill(if selected { p.selected } else { p.ground })
                .border(1.0, if selected { p.lead } else { p.rule })
                .hover(p.inset)
                .on_press(move |s: &mut State| select_duplicate_primary(s, item_index))
                .child(selection_mark(design, selected))
                .child(
                    text(format!(
                        "{} · added {}",
                        candidate.title(),
                        candidate.created_at
                    ))
                    .font(design.caption())
                    .color(if selected { p.ink } else { p.supporting })
                    .wrap()
                    .grow(1.0),
                ),
        );
    }

    let mut fields = col().key("duplicate-field-options").w_full().gap(6.0);
    let differences = duplicate_field_differences(item, duplicate);
    if differences.is_empty() {
        fields = fields.child(
            text(tr("No differing metadata fields"))
                .font(design.caption())
                .color(p.muted),
        );
    }
    for (index, (field, primary_value, duplicate_value)) in differences.into_iter().enumerate() {
        let use_duplicate = duplicate_field_choice(
            &state.duplicate_field_choices,
            item,
            duplicate,
            &field,
            &primary_value,
            &duplicate_value,
        );
        let primary_id = item.id;
        let duplicate_id = duplicate.id;
        let primary_field = field.clone();
        let duplicate_field = field.clone();
        let preview = |value: String| {
            if value.trim().is_empty() {
                "(empty)".to_owned()
            } else {
                value.chars().take(72).collect()
            }
        };
        fields = fields.child(
            col()
                .key(format!("duplicate-field-{index}"))
                .w_full()
                .gap(3.0)
                .child(text(field).font(design.section_label()).color(p.muted))
                .child(
                    row()
                        .key(format!("duplicate-field-values-{index}"))
                        .w_full()
                        .gap(6.0)
                        .items_start()
                        .child(
                            row()
                                .key(format!("duplicate-field-primary-{index}"))
                                .role("button")
                                .label(tr("Use the primary item's value for this field"))
                                .focusable(true)
                                .press_on_return()
                                .focus_ring(2.0, 2.0, p.focus)
                                .grow(1.0)
                                .min_w(0.0)
                                .min_h(32.0)
                                .px(7.0)
                                .py(4.0)
                                .center_y()
                                .radius(3.0)
                                .fill(if !use_duplicate { p.selected } else { p.ground })
                                .border(1.0, if !use_duplicate { p.lead } else { p.rule })
                                .hover(p.inset)
                                .on_press(move |s: &mut State| {
                                    s.duplicate_field_choices.insert(
                                        (primary_id, duplicate_id, primary_field.clone()),
                                        false,
                                    );
                                })
                                .child(
                                    text(preview(primary_value))
                                        .font(design.caption())
                                        .color(p.ink)
                                        .wrap()
                                        .grow(1.0),
                                ),
                        )
                        .child(
                            row()
                                .key(format!("duplicate-field-duplicate-{index}"))
                                .role("button")
                                .label(tr("Use the duplicate item's value for this field"))
                                .focusable(true)
                                .press_on_return()
                                .focus_ring(2.0, 2.0, p.focus)
                                .grow(1.0)
                                .min_w(0.0)
                                .min_h(32.0)
                                .px(7.0)
                                .py(4.0)
                                .center_y()
                                .radius(3.0)
                                .fill(if use_duplicate { p.selected } else { p.ground })
                                .border(1.0, if use_duplicate { p.lead } else { p.rule })
                                .hover(p.inset)
                                .on_press(move |s: &mut State| {
                                    s.duplicate_field_choices.insert(
                                        (primary_id, duplicate_id, duplicate_field.clone()),
                                        true,
                                    );
                                })
                                .child(
                                    text(preview(duplicate_value))
                                        .font(design.caption())
                                        .color(p.ink)
                                        .wrap()
                                        .grow(1.0),
                                ),
                        ),
                ),
        );
    }

    Some(
        col()
            .key("duplicate-review")
            .w_full()
            .gap(8.0)
            .padding(10.0)
            .radius(4.0)
            .fill(p.ground)
            .border(1.0, p.rule)
            .child(
                text(tr("Duplicate review"))
                    .font(design.heading())
                    .color(p.ink),
            )
            .child(
                text(tr("Choose the primary version and each differing field"))
                    .font(design.caption())
                    .color(p.supporting)
                    .wrap(),
            )
            .child(
                text(tr("Primary version"))
                    .font(design.section_label())
                    .color(p.muted),
            )
            .child(versions)
            .child(fields),
    )
}

pub(crate) fn mark_queue_entry_read(s: &mut State, workspace_index: usize, item_id: ItemId) {
    let Some(workspace) = s.workspaces.get_mut(workspace_index) else {
        return;
    };
    let Some(entry) = workspace
        .reading_queue
        .iter_mut()
        .find(|entry| entry.item_id == item_id)
    else {
        return;
    };
    entry.status = studium_core::ReadingStatus::Read;
    let workspace = workspace.clone();
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        if store
            .apply(studium_core::LibraryCommand::UpsertWorkspace {
                workspace: workspace.clone(),
            })
            .is_ok()
        {
            s.status = format!("Marked reading-queue item as read in {}", workspace.name);
        }
    }
}

pub(crate) fn persist_workspace_model(s: &mut State, workspace: &Workspace) -> bool {
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library".to_owned();
        return false;
    };
    if store
        .apply(studium_core::LibraryCommand::UpsertWorkspace {
            workspace: workspace.clone(),
        })
        .is_err()
    {
        s.status = "Could not save workspace".to_owned();
        return false;
    }
    true
}

pub(crate) fn mutate_workspace_model(
    s: &mut State,
    workspace_index: usize,
    mutate: impl FnOnce(&mut Workspace) -> bool,
) -> bool {
    let Some(mut workspace) = s.workspaces.get(workspace_index).cloned() else {
        return false;
    };
    if !mutate(&mut workspace) {
        return false;
    }
    if !persist_workspace_model(s, &workspace) {
        return false;
    }
    if let Some(slot) = s.workspaces.get_mut(workspace_index) {
        *slot = workspace;
    }
    true
}

pub(crate) fn persist_workspace_question_text(
    s: &mut State,
    workspace_index: usize,
    question_index: usize,
) {
    let Some(text) = s.workspaces.get(workspace_index).and_then(|workspace| {
        s.question_editors
            .get(&(workspace.id, question_index))
            .map(|edit| edit.text.clone())
    }) else {
        return;
    };
    if mutate_workspace_model(s, workspace_index, |workspace| {
        let Some(question) = workspace.questions.get_mut(question_index) else {
            return false;
        };
        let text = text.trim().to_owned();
        if text.is_empty() || question.text == text {
            return false;
        }
        question.text = text;
        true
    }) {
        s.status = "Updated research question".to_owned();
    }
}

pub(crate) fn toggle_workspace_question_status(
    s: &mut State,
    workspace_index: usize,
    question_index: usize,
) {
    if mutate_workspace_model(s, workspace_index, |workspace| {
        let Some(question) = workspace.questions.get_mut(question_index) else {
            return false;
        };
        question.status = match question.status {
            studium_core::ResearchQuestionStatus::Open => {
                studium_core::ResearchQuestionStatus::Closed
            }
            studium_core::ResearchQuestionStatus::Closed => {
                studium_core::ResearchQuestionStatus::Open
            }
        };
        true
    }) {
        s.status = "Updated research-question state".to_owned();
    }
}

pub(crate) fn adjust_workspace_question_priority(
    s: &mut State,
    workspace_index: usize,
    question_index: usize,
    delta: i8,
) {
    if mutate_workspace_model(s, workspace_index, |workspace| {
        let Some(question) = workspace.questions.get_mut(question_index) else {
            return false;
        };
        let next = (question.priority as i8 + delta).clamp(1, 9) as u8;
        if next == question.priority {
            return false;
        }
        question.priority = next;
        true
    }) {
        s.status = "Updated research-question priority".to_owned();
    }
}

pub(crate) fn link_selected_item_to_question(
    s: &mut State,
    workspace_index: usize,
    question_index: usize,
) {
    let Some(item_id) = selected_collection_target_item(s) else {
        s.status = "Select an item before linking a question".to_owned();
        return;
    };
    if mutate_workspace_model(s, workspace_index, |workspace| {
        let Some(question) = workspace.questions.get_mut(question_index) else {
            return false;
        };
        question.item_ids.insert(item_id)
    }) {
        s.status = "Linked selected item to research question".to_owned();
    } else {
        s.status = "Selected item is already linked to that question".to_owned();
    }
}

pub(crate) fn persist_workspace_hypothesis_statement(
    s: &mut State,
    workspace_index: usize,
    hypothesis_index: usize,
) {
    let Some(statement) = s.workspaces.get(workspace_index).and_then(|workspace| {
        s.hypothesis_editors
            .get(&(workspace.id, hypothesis_index))
            .map(|edit| edit.text.clone())
    }) else {
        return;
    };
    if mutate_workspace_model(s, workspace_index, |workspace| {
        let Some(hypothesis) = workspace.hypotheses.get_mut(hypothesis_index) else {
            return false;
        };
        let statement = statement.trim().to_owned();
        if statement.is_empty() || hypothesis.statement == statement {
            return false;
        }
        hypothesis.statement = statement;
        hypothesis.history.push(studium_core::HypothesisEvent {
            at: studium_core::time::now_iso8601(),
            detail: "statement revised".to_owned(),
        });
        true
    }) {
        s.status = "Updated hypothesis".to_owned();
    }
}

pub(crate) fn adjust_workspace_hypothesis_confidence(
    s: &mut State,
    workspace_index: usize,
    hypothesis_index: usize,
    delta: i8,
) {
    if mutate_workspace_model(s, workspace_index, |workspace| {
        let Some(hypothesis) = workspace.hypotheses.get_mut(hypothesis_index) else {
            return false;
        };
        let next = (hypothesis.confidence as i8 + delta).clamp(0, 100) as u8;
        if next == hypothesis.confidence {
            return false;
        }
        let previous = hypothesis.confidence;
        hypothesis.confidence = next;
        hypothesis.history.push(studium_core::HypothesisEvent {
            at: studium_core::time::now_iso8601(),
            detail: format!("confidence {previous}% → {next}%"),
        });
        true
    }) {
        s.status = "Updated hypothesis confidence".to_owned();
    }
}

pub(crate) fn move_queue_entry(
    s: &mut State,
    workspace_index: usize,
    entry_index: usize,
    delta: i32,
) {
    if mutate_workspace_model(s, workspace_index, |workspace| {
        let Some(target) = entry_index.checked_add_signed(delta as isize) else {
            return false;
        };
        if target >= workspace.reading_queue.len() {
            return false;
        }
        workspace.reading_queue.swap(entry_index, target);
        for (position, entry) in workspace.reading_queue.iter_mut().enumerate() {
            entry.position = position as u32;
        }
        true
    }) {
        s.status = "Reordered reading queue".to_owned();
    }
}

pub(crate) fn cycle_queue_entry_status(s: &mut State, workspace_index: usize, entry_index: usize) {
    if mutate_workspace_model(s, workspace_index, |workspace| {
        let Some(entry) = workspace.reading_queue.get_mut(entry_index) else {
            return false;
        };
        entry.status = match entry.status {
            studium_core::ReadingStatus::Queued => studium_core::ReadingStatus::Reading,
            studium_core::ReadingStatus::Reading => studium_core::ReadingStatus::Skimmed,
            studium_core::ReadingStatus::Skimmed => studium_core::ReadingStatus::Read,
            studium_core::ReadingStatus::Read => studium_core::ReadingStatus::Archived,
            studium_core::ReadingStatus::Archived => studium_core::ReadingStatus::Queued,
        };
        true
    }) {
        s.status = "Updated reading status".to_owned();
    }
}

pub(crate) fn cycle_queue_entry_priority(
    s: &mut State,
    workspace_index: usize,
    entry_index: usize,
) {
    if mutate_workspace_model(s, workspace_index, |workspace| {
        let Some(entry) = workspace.reading_queue.get_mut(entry_index) else {
            return false;
        };
        entry.priority = match entry.priority {
            1 => 2,
            2 => 3,
            _ => 1,
        };
        workspace
            .reading_queue
            .sort_by_key(|entry| (entry.priority, entry.position));
        for (position, entry) in workspace.reading_queue.iter_mut().enumerate() {
            entry.position = position as u32;
        }
        true
    }) {
        s.status = "Updated reading priority".to_owned();
    }
}

pub(crate) fn create_workspace_from_editor(s: &mut State) {
    let name = s.workspace_name.text.trim().to_owned();
    if name.is_empty() {
        return;
    }
    let Ok(store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library".to_owned();
        return;
    };
    let library_id = match s
        .items
        .first()
        .map(|item| item.library_id)
        .or_else(|| {
            s.collections
                .first()
                .map(|collection| collection.library_id)
        })
        .or_else(|| store.ensure_library("My Library").ok())
    {
        Some(library_id) => library_id,
        None => {
            s.status = "Could not create library".to_owned();
            return;
        }
    };
    let workspace = Workspace {
        id: studium_core::WorkspaceId::new(),
        library_id,
        name: name.clone(),
        questions: Vec::new(),
        hypotheses: Vec::new(),
        reading_queue: Vec::new(),
        evidence_board: Vec::new(),
        notes: Default::default(),
    };
    if !persist_workspace_model(s, &workspace) {
        return;
    }
    s.workspaces.push(workspace);
    s.workspaces
        .sort_by_key(|workspace| workspace.name.to_lowercase());
    s.selected_workspace = s
        .workspaces
        .iter()
        .position(|workspace| workspace.name == name);
    s.selected_collection = None;
    s.workspace_name = TextEdit::default();
    s.sidebar_panel = None;
    s.sync_workspace_editors();
    s.status = format!("Created workspace {name}");
}

pub(crate) fn add_workspace_question(s: &mut State, workspace_index: usize) {
    let text = s.workspace_question.text.trim().to_owned();
    if text.is_empty() {
        return;
    }
    let Some(workspace) = s.workspaces.get_mut(workspace_index) else {
        return;
    };
    workspace.questions.push(studium_core::ResearchQuestion {
        text: text.clone(),
        item_ids: Default::default(),
        priority: 3,
        status: studium_core::ResearchQuestionStatus::Open,
    });
    let workspace = workspace.clone();
    if persist_workspace_model(s, &workspace) {
        if let Some(slot) = s.workspaces.get_mut(workspace_index) {
            *slot = workspace;
        }
        s.workspace_question = TextEdit::default();
        s.sync_workspace_editors();
        s.status = "Added research question".to_owned();
    }
}

pub(crate) fn add_workspace_hypothesis(s: &mut State, workspace_index: usize) {
    let statement = s.workspace_hypothesis.text.trim().to_owned();
    if statement.is_empty() {
        return;
    }
    let Some(workspace) = s.workspaces.get_mut(workspace_index) else {
        return;
    };
    workspace.hypotheses.push(studium_core::Hypothesis {
        statement,
        confidence: 50,
        evidence_item_ids: Default::default(),
        history: Vec::new(),
    });
    let workspace = workspace.clone();
    if persist_workspace_model(s, &workspace) {
        if let Some(slot) = s.workspaces.get_mut(workspace_index) {
            *slot = workspace;
        }
        s.workspace_hypothesis = TextEdit::default();
        s.sync_workspace_editors();
        s.status = "Added hypothesis".to_owned();
    }
}

pub(crate) fn enqueue_selected_item_in_workspace(s: &mut State, workspace_index: usize) {
    let Some(item_id) = selected_collection_target_item(s) else {
        s.status = "Select an item before enqueueing".to_owned();
        return;
    };
    let Some(workspace) = s.workspaces.get_mut(workspace_index) else {
        return;
    };
    if let Some(entry) = workspace
        .reading_queue
        .iter_mut()
        .find(|entry| entry.item_id == item_id)
    {
        entry.status = studium_core::ReadingStatus::Reading;
    } else {
        workspace
            .reading_queue
            .push(studium_core::ReadingQueueEntry {
                item_id,
                status: studium_core::ReadingStatus::Reading,
                position: workspace.reading_queue.len() as u32,
                priority: 1,
            });
    }
    workspace
        .reading_queue
        .sort_by_key(|entry| (entry.priority, entry.position));
    let workspace = workspace.clone();
    if persist_workspace_model(s, &workspace) {
        if let Some(slot) = s.workspaces.get_mut(workspace_index) {
            *slot = workspace;
        }
        s.status = "Added item to reading queue".to_owned();
    }
}

pub(crate) fn add_selected_item_evidence(s: &mut State, workspace_index: usize) {
    let Some(item) = s.items.get(s.selected) else {
        s.status = "Select an item before adding evidence".to_owned();
        return;
    };
    if item.kind == ItemKind::Attachment {
        s.status = "Select the attachment's research item, note or annotation".to_owned();
        return;
    }
    let source_kind = match item.kind {
        ItemKind::Note => studium_core::EvidenceSourceKind::Note,
        ItemKind::Annotation => studium_core::EvidenceSourceKind::Annotation,
        _ => studium_core::EvidenceSourceKind::Item,
    };
    let item_id = item.id;
    let quote = item.title();
    let Some(workspace) = s.workspaces.get_mut(workspace_index) else {
        return;
    };
    if workspace.hypotheses.is_empty() {
        s.status = format!("{} has no hypothesis for evidence", workspace.name);
        return;
    }
    if workspace.evidence_board.iter().any(|card| {
        card.hypothesis_index == 0
            && card.source_item_id == item_id
            && card.source_kind == source_kind
    }) {
        s.status = "Selected item is already evidence for hypothesis 0".to_owned();
        return;
    }
    let card = studium_core::EvidenceCard {
        id: EvidenceId::new(),
        hypothesis_index: 0,
        source_item_id: item_id,
        source_kind,
        polarity: studium_core::EvidencePolarity::Supports,
        quote,
        comment: String::new(),
        position: workspace.evidence_board.len() as u32,
        created_at: studium_core::time::now_iso8601(),
    };
    workspace.evidence_board.push(card.clone());
    if let Some(hypothesis) = workspace.hypotheses.get_mut(0) {
        hypothesis.evidence_item_ids.insert(item_id);
        hypothesis.history.push(studium_core::HypothesisEvent {
            at: studium_core::time::now_iso8601(),
            detail: format!("supporting evidence added: {}", card.quote),
        });
    }
    let workspace = workspace.clone();
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        if store
            .apply(studium_core::LibraryCommand::UpsertWorkspace {
                workspace: workspace.clone(),
            })
            .is_ok()
        {
            s.status = format!("Added evidence to hypothesis 0 in {}", workspace.name);
        }
    }
    s.sync_evidence_editors();
}

pub(crate) fn cycle_evidence_polarity(s: &mut State, evidence_id: EvidenceId) {
    for workspace_index in 0..s.workspaces.len() {
        let found = s.workspaces[workspace_index]
            .evidence_board
            .iter()
            .any(|card| card.id == evidence_id);
        if !found {
            continue;
        }
        if mutate_workspace_model(s, workspace_index, |workspace| {
            let Some(position) = workspace
                .evidence_board
                .iter()
                .position(|card| card.id == evidence_id)
            else {
                return false;
            };
            let card = &mut workspace.evidence_board[position];
            card.polarity = match card.polarity {
                studium_core::EvidencePolarity::Supports => {
                    studium_core::EvidencePolarity::Contradicts
                }
                studium_core::EvidencePolarity::Contradicts => {
                    studium_core::EvidencePolarity::Neutral
                }
                studium_core::EvidencePolarity::Neutral => studium_core::EvidencePolarity::Supports,
            };
            let polarity = match card.polarity {
                studium_core::EvidencePolarity::Supports => "supports",
                studium_core::EvidencePolarity::Contradicts => "contradicts",
                studium_core::EvidencePolarity::Neutral => "neutral",
            };
            let quote = card.quote.clone();
            let hypothesis_index = card.hypothesis_index;
            if let Some(hypothesis) = workspace.hypotheses.get_mut(hypothesis_index) {
                hypothesis.history.push(studium_core::HypothesisEvent {
                    at: studium_core::time::now_iso8601(),
                    detail: format!("evidence now {polarity}: {quote}"),
                });
            }
            true
        }) {
            s.status = "Updated evidence polarity".to_owned();
        }
        return;
    }
}

pub(crate) fn open_workspace_evidence_item(s: &mut State, item_id: ItemId) {
    if let Some(index) = s.items.iter().position(|item| item.id == item_id) {
        s.selected = index;
        s.selected_workspace = None;
        park_active_reader(s);
        s.refresh_graph_context();
    }
}

pub(crate) fn remove_workspace_evidence(
    s: &mut State,
    workspace_index: usize,
    evidence_id: EvidenceId,
) {
    let Some(workspace) = s.workspaces.get_mut(workspace_index) else {
        return;
    };
    let before = workspace.evidence_board.len();
    workspace
        .evidence_board
        .retain(|card| card.id != evidence_id);
    if workspace.evidence_board.len() == before {
        return;
    }
    for (position, card) in workspace.evidence_board.iter_mut().enumerate() {
        card.position = position as u32;
    }
    let workspace = workspace.clone();
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        if store
            .apply(studium_core::LibraryCommand::UpsertWorkspace {
                workspace: workspace.clone(),
            })
            .is_ok()
        {
            s.status = format!("Removed evidence from {}", workspace.name);
        }
    }
}

pub(crate) fn evidence_quote_field(
    evidence_id: EvidenceId,
    quote: String,
    edit: Option<&TextEdit>,
    design: &Design,
) -> El {
    let p = design.palette;
    if let Some(edit) = edit {
        text_input(edit, design.body())
            .key(format!("evidence-quote-{evidence_id}"))
            .label(tr("Evidence excerpt"))
            .placeholder(tr("Evidence excerpt"), p.muted)
            .color(p.ink)
            .w_full()
            .min_h(38.0)
            .px(7.0)
            .py(5.0)
            .radius(3.0)
            .fill(p.ground)
            .border(1.0, p.rule)
            .focus_border(p.action)
            .return_inserts_newline(false)
            .on_edit(move |s: &mut State| {
                s.evidence_quotes
                    .entry(evidence_id)
                    .or_insert_with(|| TextEdit::new(""))
            })
            .on_input_change(move |s: &mut State, _| {
                persist_evidence_field(s, evidence_id, "quote")
            })
    } else {
        text(quote).font(design.body()).color(p.ink).wrap()
    }
}

pub(crate) fn evidence_comment_field(
    evidence_id: EvidenceId,
    edit: Option<&TextEdit>,
    design: &Design,
) -> El {
    let p = design.palette;
    if let Some(edit) = edit {
        text_input(edit, design.caption())
            .key(format!("evidence-comment-{evidence_id}"))
            .label(tr("Evidence comment"))
            .placeholder(tr("Why does this matter?"), p.muted)
            .color(p.supporting)
            .w_full()
            .min_h(42.0)
            .px(7.0)
            .py(4.0)
            .radius(3.0)
            .fill(p.ground)
            .border(1.0, p.rule)
            .focus_border(p.action)
            .return_inserts_newline(true)
            .on_edit(move |s: &mut State| {
                s.evidence_comments
                    .entry(evidence_id)
                    .or_insert_with(|| TextEdit::new(""))
            })
            .on_input_change(move |s: &mut State, _| {
                persist_evidence_field(s, evidence_id, "comment")
            })
    } else {
        el().key(format!("evidence-comment-missing-{evidence_id}"))
    }
}

pub(crate) fn persist_evidence_field(s: &mut State, evidence_id: EvidenceId, key: &'static str) {
    let value = match key {
        "quote" => s
            .evidence_quotes
            .get(&evidence_id)
            .map(|edit| edit.text.clone()),
        "comment" => s
            .evidence_comments
            .get(&evidence_id)
            .map(|edit| edit.text.clone()),
        _ => None,
    };
    let Some(value) = value else {
        return;
    };
    let mut found = None;
    for (workspace_index, workspace) in s.workspaces.iter().enumerate() {
        if let Some(card_index) = workspace
            .evidence_board
            .iter()
            .position(|card| card.id == evidence_id)
        {
            found = Some((workspace_index, card_index));
            break;
        }
    }
    let Some((workspace_index, card_index)) = found else {
        return;
    };
    let mut workspace = s.workspaces[workspace_index].clone();
    match key {
        "quote" => workspace.evidence_board[card_index].quote = value,
        "comment" => workspace.evidence_board[card_index].comment = value,
        _ => unreachable!(),
    }
    s.workspaces[workspace_index] = workspace.clone();
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        let _ = store.apply(studium_core::LibraryCommand::UpsertWorkspace {
            workspace: workspace.clone(),
        });
    }
}
