//! Settings → Appearance sheet. Pure presentation over main.rs preferences.

use super::*;
use crate::design::{Design, LayoutPreset};

fn preview_bar(width: f32, height: f32, color: Color) -> El {
    el().w(width).h(height).radius(1.0).fill(color)
}

fn layout_preview(preset: LayoutPreset, dark: bool, active: bool) -> El {
    let p = Design::for_test(preset, dark).palette;
    let base = row()
        .key(format!("layout-preview-{}", preset.as_pref()))
        .role("img")
        .label(format!(
            "{} — {}",
            preset.label(),
            tr("Layout schematic preview")
        ))
        .w_full()
        .h(78.0)
        .radius(4.0)
        .fill(p.ground)
        .border(1.0, if active { p.lead } else { p.rule })
        .clip_rounded(4.0)
        .gap(0.0);
    match preset {
        LayoutPreset::Marginalia => base
            .child(
                col()
                    .w(36.0)
                    .h_full()
                    .px(6.0)
                    .py(8.0)
                    .gap(5.0)
                    .fill(p.quiet)
                    .child(preview_bar(22.0, 3.0, p.lead))
                    .child(preview_bar(16.0, 2.0, p.muted))
                    .child(preview_bar(18.0, 2.0, p.muted))
                    .child(preview_bar(14.0, 2.0, p.rule))
                    .child(preview_bar(20.0, 2.0, p.rule)),
            )
            .child(
                col()
                    .grow(1.0)
                    .h_full()
                    .px(7.0)
                    .py(8.0)
                    .gap(6.0)
                    .child(
                        row()
                            .w_full()
                            .h(22.0)
                            .px(4.0)
                            .center_y()
                            .gap(4.0)
                            .fill(p.selected)
                            .border_sides([0.0, 0.0, 1.0, 0.0], p.rule)
                            .child(el().w(2.0).h(14.0).fill(p.lead))
                            .child(preview_bar(48.0, 3.0, p.ink)),
                    )
                    .child(preview_bar(72.0, 2.0, p.rule))
                    .child(preview_bar(62.0, 2.0, p.rule))
                    .child(preview_bar(68.0, 2.0, p.rule)),
            )
            .child(
                col()
                    .w(40.0)
                    .h_full()
                    .px(6.0)
                    .py(8.0)
                    .gap(5.0)
                    .fill(p.quiet)
                    .border_sides([0.0, 0.0, 0.0, 1.0], p.rule)
                    .child(preview_bar(26.0, 3.0, p.ink))
                    .child(preview_bar(22.0, 2.0, p.muted))
                    .child(preview_bar(25.0, 2.0, p.rule))
                    .child(preview_bar(18.0, 2.0, p.rule)),
            ),
        LayoutPreset::Register => base
            .child(
                col()
                    .w(31.0)
                    .h_full()
                    .px(5.0)
                    .py(8.0)
                    .gap(5.0)
                    .fill(p.quiet)
                    .child(preview_bar(19.0, 3.0, p.lead))
                    .child(preview_bar(17.0, 2.0, p.muted))
                    .child(preview_bar(20.0, 2.0, p.muted))
                    .child(preview_bar(15.0, 2.0, p.rule))
                    .child(preview_bar(18.0, 2.0, p.rule)),
            )
            .child(
                col()
                    .grow(1.0)
                    .h_full()
                    .fill(p.ground)
                    .child(
                        row()
                            .w_full()
                            .h(15.0)
                            .px(5.0)
                            .center_y()
                            .gap(5.0)
                            .fill(p.quiet)
                            .border_sides([0.0, 0.0, 1.0, 0.0], p.rule)
                            .child(preview_bar(28.0, 3.0, p.ink))
                            .child(preview_bar(18.0, 2.0, p.muted))
                            .child(preview_bar(12.0, 2.0, p.muted)),
                    )
                    .child(
                        col()
                            .w_full()
                            .grow(1.0)
                            .child(
                                row()
                                    .w_full()
                                    .h(13.0)
                                    .px(5.0)
                                    .center_y()
                                    .gap(5.0)
                                    .fill(p.selected)
                                    .child(preview_bar(2.0, 8.0, p.lead))
                                    .child(preview_bar(34.0, 3.0, p.ink))
                                    .child(preview_bar(15.0, 2.0, p.muted)),
                            )
                            .child(
                                row()
                                    .w_full()
                                    .h(12.0)
                                    .px(5.0)
                                    .center_y()
                                    .gap(5.0)
                                    .child(preview_bar(30.0, 2.0, p.supporting))
                                    .child(preview_bar(15.0, 2.0, p.rule)),
                            )
                            .child(
                                row()
                                    .w_full()
                                    .h(12.0)
                                    .px(5.0)
                                    .center_y()
                                    .gap(5.0)
                                    .child(preview_bar(36.0, 2.0, p.supporting))
                                    .child(preview_bar(15.0, 2.0, p.rule)),
                            ),
                    )
                    .child(
                        row()
                            .w_full()
                            .h(23.0)
                            .px(5.0)
                            .center_y()
                            .gap(4.0)
                            .fill(p.quiet)
                            .border_sides([1.0, 0.0, 0.0, 0.0], p.strong_rule)
                            .child(
                                col()
                                    .grow(1.0)
                                    .gap(3.0)
                                    .child(preview_bar(34.0, 3.0, p.ink))
                                    .child(preview_bar(24.0, 2.0, p.muted)),
                            )
                            .child(
                                col()
                                    .w(22.0)
                                    .gap(3.0)
                                    .child(preview_bar(18.0, 2.0, p.rule))
                                    .child(preview_bar(14.0, 2.0, p.rule)),
                            ),
                    ),
            ),
        LayoutPreset::Fieldwork => base.child(
            col()
                .w_full()
                .h_full()
                .fill(p.ground)
                .child(
                    row()
                        .w_full()
                        .h(22.0)
                        .px(7.0)
                        .center_y()
                        .gap(6.0)
                        .fill(p.quiet)
                        .border_sides([0.0, 0.0, 1.0, 0.0], p.strong_rule)
                        .child(el().w(2.0).h(10.0).fill(p.lead))
                        .child(preview_bar(62.0, 4.0, p.ink))
                        .child(preview_bar(24.0, 3.0, p.muted)),
                )
                .child(
                    row()
                        .w_full()
                        .h(18.0)
                        .px(7.0)
                        .center_y()
                        .gap(6.0)
                        .fill(p.selected)
                        .border_sides([0.0, 0.0, 1.0, 0.0], p.rule)
                        .child(preview_bar(76.0, 3.0, p.ink))
                        .child(preview_bar(28.0, 2.0, p.lead)),
                )
                .child(
                    row()
                        .w_full()
                        .h(17.0)
                        .px(7.0)
                        .center_y()
                        .gap(6.0)
                        .child(preview_bar(66.0, 2.0, p.supporting))
                        .child(preview_bar(24.0, 2.0, p.rule)),
                )
                .child(
                    row()
                        .w_full()
                        .h(17.0)
                        .px(7.0)
                        .center_y()
                        .gap(6.0)
                        .child(preview_bar(72.0, 2.0, p.supporting))
                        .child(preview_bar(24.0, 2.0, p.rule)),
                )
                .child(
                    row()
                        .w_full()
                        .grow(1.0)
                        .px(7.0)
                        .py(4.0)
                        .gap(5.0)
                        .fill(p.inset)
                        .child(preview_bar(2.0, 24.0, p.graph_source))
                        .child(
                            col()
                                .grow(1.0)
                                .gap(4.0)
                                .child(preview_bar(56.0, 2.0, p.supporting))
                                .child(preview_bar(42.0, 2.0, p.muted)),
                        ),
                ),
        ),
    }
}

fn radio_check(design: &Design, selected: bool) -> El {
    row()
        .w(14.0)
        .h(14.0)
        .center()
        .radius(7.0)
        .border(
            1.0,
            if selected {
                design.palette.lead
            } else {
                design.palette.strong_rule
            },
        )
        .child(if selected {
            icon("check", design.palette.lead, 10.0)
        } else {
            el()
        })
}

fn layout_card(s: &State, preset: LayoutPreset, design: &Design) -> El {
    let selected = s.layout == preset;
    let p = design.palette;
    let description = match preset {
        LayoutPreset::Marginalia => {
            tr("Collection index, title-led rows and the selected record in the margin.")
        }
        LayoutPreset::Register => {
            tr("Compact catalog rows with the record ledger beneath the table.")
        }
        LayoutPreset::Fieldwork => {
            tr("Lead with the research question and keep evidence beside its source.")
        }
    };
    let mut card = col()
        .key(format!("layout-option-{}", preset.as_pref()))
        .role("radio")
        .label(preset.label())
        .description(description)
        .checked(selected)
        .focusable(true)
        .focus_selected(selected)
        .focus_ring(2.0, 2.0, p.focus)
        .grow(1.0)
        .min_w(0.0)
        .gap(8.0)
        .padding(10.0)
        .radius(6.0)
        .fill(if selected { p.selected } else { p.quiet })
        .border(1.0, if selected { p.lead } else { p.rule })
        .on_press(move |s: &mut State| apply_layout_preset(s, preset))
        .child(layout_preview(preset, design.dark, selected))
        .child(
            row()
                .w_full()
                .center_y()
                .gap(6.0)
                .child(
                    text(preset.label())
                        .font(design.label())
                        .color(p.ink)
                        .grow(1.0),
                )
                .child(radio_check(design, selected)),
        )
        .child(
            text(description)
                .font(design.caption())
                .color(p.supporting)
                .wrap(),
        );
    if selected {
        card = card.autofocus();
    }
    card
}

fn theme_option(s: &State, design: &Design, value: Option<bool>, label: &'static str) -> El {
    let p = design.palette;
    let selected = s.theme_override == value;
    let preview_dark_mix = match value {
        Some(d) => d,
        None => !design.dark,
    };
    let preview = Design::for_test(s.layout, preview_dark_mix).palette;
    let preview_key = match value {
        Some(true) => "dark",
        Some(false) => "light",
        None => "system",
    };
    let mut option = row()
        .key(format!("theme-option-{preview_key}"))
        .role("radio")
        .label(label)
        .checked(selected)
        .focusable(true)
        .focus_selected(selected)
        .focus_ring(2.0, 2.0, p.focus)
        .grow(1.0)
        .min_w(0.0)
        .h(design.control_height() + 12.0)
        .px(10.0)
        .gap(8.0)
        .center_y()
        .radius(6.0)
        .fill(if selected { p.selected } else { p.quiet })
        .border(1.0, if selected { p.lead } else { p.rule })
        .on_press(move |s: &mut State| set_theme_override(s, value))
        .child(
            row()
                .w(42.0)
                .h(24.0)
                .radius(3.0)
                .border(1.0, p.strong_rule)
                .clip_rounded(4.0)
                .child(if value.is_none() {
                    row()
                        .w_full()
                        .h_full()
                        .child(
                            el().w_full()
                                .h_full()
                                .fill(Design::for_test(s.layout, false).palette.ground),
                        )
                        .child(
                            el().w_full()
                                .h_full()
                                .fill(Design::for_test(s.layout, true).palette.ground),
                        )
                } else {
                    row().w_full().h_full().fill(preview.ground)
                })
                .child(el().w(3.0).h(12.0).ml(4.0).radius(1.0).fill(preview.lead)),
        )
        .child(text(label).font(design.body()).color(p.ink).grow(1.0))
        .child(radio_check(design, selected));
    if selected {
        option = option.focus_selected(true);
    }
    option
}

pub(crate) fn settings_overlay(s: &State, cx: &Cx<State>) -> El {
    if !s.settings_open {
        return el();
    }
    let dark = effective_dark(s, cx);
    let design = Design::resolve(s.layout, dark, cx.system_text_scale());
    let p = design.palette;
    let mut layout_group = row()
        .key("appearance-layout-group")
        .role("radiogroup")
        .label(tr("Layout"))
        .focus_group()
        .focus_follows()
        .w_full()
        .gap(10.0)
        .items_start();
    for preset in LayoutPreset::ALL {
        layout_group = layout_group.child(layout_card(s, preset, &design));
    }
    let mut theme_group = row()
        .key("appearance-theme-group")
        .role("radiogroup")
        .label(tr("Appearance"))
        .focus_group()
        .focus_follows()
        .w_full()
        .gap(10.0);
    theme_group = theme_group
        .child(theme_option(s, &design, None, tr("System")))
        .child(theme_option(s, &design, Some(false), tr("Light")))
        .child(theme_option(s, &design, Some(true), tr("Dark")));

    let mut body = col()
        .key("appearance-body")
        .w_full()
        .gap(16.0)
        .child(
            col()
                .w_full()
                .gap(8.0)
                .child(section_heading(&design, tr("Layout")))
                .child(
                    text(tr("Choose where the record, page and evidence sit. The same library, open documents and notes stay in place."))
                        .font(design.caption())
                        .color(p.supporting)
                        .wrap(),
                )
                .child(layout_group),
        )
        .child(
            col()
                .w_full()
                .gap(8.0)
                .child(section_heading(&design, tr("Appearance")))
                .child(theme_group),
        );
    if let Some(message) = s.preference_save_error() {
        body = body.child(
            text(message.clone())
                .key("appearance-save-error")
                .role("alert")
                .font(design.caption())
                .color(p.error)
                .wrap(),
        );
    }

    let done = action_button(&design, "appearance-done", tr("Done"), tr("Done"), true)
        .on_press(|s: &mut State| s.settings_open = false);

    let dialog = col()
        .key("appearance-dialog")
        .role("dialog")
        .label(tr("Appearance settings"))
        .w(660.0)
        .gap(12.0)
        .padding(20.0)
        .radius(6.0)
        .fill(p.quiet)
        .border(1.0, p.strong_rule)
        .shadow(12.0, 24.0, p.shadow)
        .modal(true, |s: &mut State| s.settings_open = false)
        .on_escape(|s: &mut State, _| s.settings_open = false)
        .focus_return(s.settings_return_focus)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(
                    text(tr("Appearance"))
                        .key("appearance-title")
                        .role("heading")
                        .level(2)
                        .font(design.selected_title())
                        .color(p.ink)
                        .grow(1.0),
                )
                .child(done),
        )
        .child(
            col()
                .w_full()
                .max_h(430.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(body),
        );

    el().key("appearance-backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center()
        .fill(p.overlay)
        .child(dialog)
}
