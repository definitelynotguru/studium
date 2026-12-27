//! Native controls and original outline icons shared across the three layout presets.

use super::*;
use crate::design::Design;

pub(crate) fn icon_path(name: &str) -> &'static str {
    match name {
        "search" => "M7 2.5a4.5 4.5 0 1 0 0 9 4.5 4.5 0 0 0 0-9z M10.4 10.4l3.1 3.1",
        "plus" => "M8 3v10 M3 8h10",
        "settings" => {
            "M8 5.2a2.8 2.8 0 1 0 0 5.6 2.8 2.8 0 0 0 0-5.6z M8 2.2v1.4 M8 12.4v1.4 M2.2 8h1.4 M12.4 8h1.4 M3.9 3.9l1 1 M11.1 11.1l1 1 M12.1 3.9l-1 1 M4.9 11.1l-1 1"
        }
        "more" => "M3.5 8h.1 M8 8h.1 M12.5 8h.1",
        "chevron-down" => "M4 6l4 4 4-4",
        "chevron-right" => "M6 4l4 4-4 4",
        "check" => "M3.5 8.2l3 3 6-6.4",
        "close" => "M4 4l8 8 M12 4l-8 8",
        "sidebar" => "M2.5 3h11v10h-11z M6 3v10",
        "details" => "M2.5 3h11v10h-11z M10 3v10 M4.5 5.5h3 M4.5 8h3 M4.5 10.5h2",
        "columns" => "M2.5 3h11v10h-11z M5.7 3v10 M10.3 3v10",
        "trash" => "M3.5 4.5h9 M6 4.5V3h4v1.5 M5 4.5l.5 8h5l.5-8 M6.8 7v3.5 M9.2 7v3.5",
        "import" => "M8 2.5v7 M5.2 7l2.8 2.8L10.8 7 M3 11.5v1.8h10v-1.8",
        "export" => "M8 9.5v-7 M5.2 5l2.8-2.8L10.8 5 M3 11.5v1.8h10v-1.8",
        "sort-asc" => "M8 12V4 M5 7l3-3 3 3",
        "sort-desc" => "M8 4v8 M5 9l3 3 3-3",
        "sort" => "M8 3v10 M5.5 5.5L8 3l2.5 2.5 M5.5 10.5L8 13l2.5-2.5",
        "workspace" => {
            "M8 2.3a5.7 5.7 0 1 0 0 11.4A5.7 5.7 0 0 0 8 2.3z M10.8 5.2L9.2 9.2 5.2 10.8l1.6-4z"
        }
        "note" => "M3.5 3h9v8l-3 2.5h-6z M9.5 13.5V11h3",
        "link" => {
            "M6.5 9.5l3-3 M5.2 6.8l-1 1a2.4 2.4 0 0 0 3.4 3.4l1-1 M10.8 9.2l1-1a2.4 2.4 0 0 0-3.4-3.4l-1 1"
        }
        "highlight" => "M4 12.5l1.8-4.2 5.4-5.4 1.9 1.9-5.4 5.4z M10.3 4.8l1 1 M4 12.5h4",
        "underline" => "M5 2.5v5a3 3 0 0 0 6 0v-5 M3.5 13.5h9",
        "continue" => "M3 3.5h10v9H3z M5 6h6 M5 8.5h4",
        "fit" => "M2.5 6V2.5H6 M10 2.5h3.5V6 M13.5 10v3.5H10 M6 13.5H2.5V10",
        "zoom-in" => "M7 2.5a4.5 4.5 0 1 0 0 9 4.5 4.5 0 0 0 0-9z M10.4 10.4l3.1 3.1 M5 7h4 M7 5v4",
        "zoom-out" => "M7 2.5a4.5 4.5 0 1 0 0 9 4.5 4.5 0 0 0 0-9z M10.4 10.4l3.1 3.1 M5 7h4",
        "page-prev" => "M10 3.5L5.5 8l4.5 4.5",
        "page-next" => "M6 3.5L10.5 8 6 12.5",
        "split" => "M2.5 3h11v10h-11z M8 3v10",
        "rotate" => "M12.5 6.5a4.8 4.8 0 1 0 .2 3 M12.5 3v3.5H9",
        "speech" => "M3 3.5h10v7H7l-3 2.5v-2.5H3z M5.5 6h5 M5.5 8h3",
        "panel" => "M2.5 3h11v10h-11z M3 6h10 M9.5 6v7",
        "queue" => "M3 4h1 M6 4h7 M3 8h1 M6 8h7 M3 12h1 M6 12h7",
        "minimize" => "M3 8h10",
        "drag" => "M8 2.5v11 M2.5 8h11",
        "arrow-up" => "M8 12V4 M4.5 7.5L8 4l3.5 3.5",
        "arrow-down" => "M8 4v8 M4.5 8.5L8 12l3.5-3.5",
        "arrow-right" => "M4 8h8 M8.5 4.5L12 8l-3.5 3.5",
        "library" => "M3 3.5h3.5v9H3z M7.5 3.5H11v9H7.5z M12 4l1.6 8 1.4-.4-1.5-8z",
        "article" => "M4 2.5h5l3 3v8H4z M9 2.5v3h3 M6 8h4 M6 10.5h4",
        "book" => {
            "M3 3.5c1.7-.8 3.3-.8 5 0v9c-1.7-.8-3.3-.8-5 0z M8 3.5c1.7-.8 3.3-.8 5 0v9c-1.7-.8-3.3-.8-5 0z"
        }
        "section" => "M4 2.5h8v11H4z M6.5 5.5h3 M6.5 8h3 M6.5 10.5h2",
        "conference" => "M2.5 5.5h11 M4 5.5v6h8v-6 M8 2.5v3 M5.5 14h5",
        "attachment" => {
            "M10.5 4.5l-5 5a2.2 2.2 0 0 0 3.1 3.1l5.2-5.2a3.4 3.4 0 0 0-4.8-4.8L3.8 7.8a4.6 4.6 0 0 0 6.5 6.5l4-4"
        }
        "web" => {
            "M8 2.2a5.8 5.8 0 1 0 0 11.6A5.8 5.8 0 0 0 8 2.2z M2.4 8h11.2 M8 2.4c2 2 2 9.2 0 11.2 M8 2.4c-2 2-2 9.2 0 11.2"
        }
        "document" => "M4 2.5h8v11H4z M6 5h4 M6 8h4 M6 11h2",
        "graph" => {
            "M4 4.5a1.5 1.5 0 1 0 0 3 1.5 1.5 0 0 0 0-3z M11.5 2.5a1.5 1.5 0 1 0 0 3 1.5 1.5 0 0 0 0-3z M11.5 10.5a1.5 1.5 0 1 0 0 3 1.5 1.5 0 0 0 0-3z M5.3 6.6l4.9-2.2 M5.3 7.5l4.9 3.6"
        }
        "external" => "M6 3.5H3v9h9V9.5 M9 2.5h4.5V7 M13.5 2.5L7 9",
        "pages" => "M5.5 2.5h5l3 3v8h-8z M10.5 2.5v3h3 M2.5 5v8.5h7",
        "merge" => "M2.5 3.5h4.5v4H2.5z M9 8.5h4.5v4H9z M7 5.5h2A1.5 1.5 0 0 1 10.5 7v1.5",
        "compress" => "M3 5.5h10 M3 10.5h10 M5.6 2.5L8 4.9l2.4-2.4 M5.6 13.5L8 11.1l2.4 2.4",
        "watermark" => "M4 3.5h8l1.5 7h-11z M5.5 10.5v2h5v-2 M6.2 6.5h3.6",
        "signature" => {
            "M2.5 11.4c2.3-4.5 3.5-6.6 4.5-6.6 1 0 .3 4.7 1.4 4.7 1 0 1.5-2.4 2.2-2.4.7 0 .5 1.8 1.3 1.8.5 0 .9-.6 1.4-1.4 M3 13.4h10"
        }
        "image" => "M2.5 3h11v10h-11z M2.8 11.2L6 8l2.5 2.5L10.6 9l2.8 2.8 M10.4 5.7h.1",
        "lock" => "M4.5 7.5h7v5.5h-7z M5.8 7.5V5.5a2.2 2.2 0 0 1 4.4 0v2 M8 9.6v1.4",
        _ => "M4 2.5h8v11H4z M6 5.5h4 M6 8h4",
    }
}

pub(crate) fn icon(name: &str, color: Color, size: f32) -> El {
    let shape =
        Shape::new()
            .view_box(16.0, 16.0)
            .stroke_svg(icon_path(name), 1.5, LineCap::Round, color);
    canvas(shape).size(size, size)
}

pub(crate) fn kind_icon(kind: &ItemKind, color: Color) -> El {
    let name = match kind {
        ItemKind::JournalArticle | ItemKind::MagazineArticle | ItemKind::NewspaperArticle => {
            "article"
        }
        ItemKind::Book | ItemKind::Manuscript | ItemKind::Thesis => "book",
        ItemKind::BookSection | ItemKind::DictionaryEntry | ItemKind::EncyclopediaArticle => {
            "section"
        }
        ItemKind::ConferencePaper | ItemKind::Preprint | ItemKind::Report => "conference",
        ItemKind::Attachment => "attachment",
        ItemKind::Note | ItemKind::Annotation => "note",
        ItemKind::BlogPost | ItemKind::ForumPost | ItemKind::Webpage => "web",
        _ => "document",
    };
    icon(name, color, 15.0)
}

pub(crate) fn action_button(
    design: &Design,
    key: impl Into<String>,
    label: impl Into<String>,
    visible: impl Into<String>,
    primary: bool,
) -> El {
    let key = key.into();
    let label = label.into();
    let visible = visible.into();
    let p = design.palette;
    let fill = if primary { p.action } else { p.quiet };
    let color = if primary { p.on_action } else { p.ink };
    row()
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .press_on_return()
        .focus_ring(2.0, 2.0, p.focus)
        .h(design.control_height())
        .px(design.gap(10.0))
        .center()
        .gap(4.0)
        .radius(3.0)
        .fill(fill)
        .hover(if primary {
            p.action.alpha(0.88)
        } else {
            p.inset
        })
        .child(text(visible).font(design.label()).color(color))
}

pub(crate) fn quiet_button(
    design: &Design,
    key: impl Into<String>,
    label: impl Into<String>,
    visible: impl Into<String>,
) -> El {
    action_button(design, key, label, visible, false)
}

pub(crate) fn icon_button(
    design: &Design,
    key: impl Into<String>,
    label: impl Into<String>,
    icon_name: &str,
    primary: bool,
) -> El {
    let key = key.into();
    let label = label.into();
    let p = design.palette;
    let fill = if primary { p.action } else { p.quiet };
    let color = if primary { p.on_action } else { p.supporting };
    row()
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .press_on_return()
        .focus_ring(2.0, 2.0, p.focus)
        .h(design.control_height())
        .w(design.control_height())
        .center()
        .radius(3.0)
        .fill(fill)
        .hover(if primary {
            p.action.alpha(0.88)
        } else {
            p.inset
        })
        .child(icon(icon_name, color, 16.0))
}

pub(crate) fn section_heading(design: &Design, label: impl Into<String>) -> El {
    let label = label.into();
    text(label)
        .font(design.section_label())
        .color(design.palette.muted)
}

pub(crate) fn selection_mark(design: &Design, selected: bool) -> El {
    el().w(2.0).h_full().fill(if selected {
        design.palette.lead
    } else {
        Color::TRANSPARENT
    })
}

pub(crate) fn icon_text_button(
    design: &Design,
    key: impl Into<String>,
    label: impl Into<String>,
    icon_name: &str,
    visible: impl Into<String>,
    primary: bool,
) -> El {
    let key = key.into();
    let label = label.into();
    let visible = visible.into();
    let p = design.palette;
    let fill = if primary { p.action } else { p.quiet };
    let color = if primary { p.on_action } else { p.ink };
    let icon_color = if primary { p.on_action } else { p.supporting };
    row()
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .press_on_return()
        .focus_ring(2.0, 2.0, p.focus)
        .h(design.control_height())
        .px(design.gap(8.0))
        .center()
        .gap(4.0)
        .radius(3.0)
        .fill(fill)
        .hover(if primary {
            p.action.alpha(0.88)
        } else {
            p.inset
        })
        .child(icon(icon_name, icon_color, 15.0))
        .child(text(visible).font(design.label()).color(color))
}

pub(crate) fn tool_toggle_button(
    design: &Design,
    key: impl Into<String>,
    label: impl Into<String>,
    icon_name: &str,
    active: bool,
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
        .h(design.control_height())
        .w(design.control_height())
        .center()
        .radius(3.0)
        .fill(if active { p.selected } else { p.quiet })
        .border_sides([0.0, 0.0, 0.0, if active { 2.0 } else { 0.0 }], p.lead)
        .hover(p.inset)
        .child(icon(
            icon_name,
            if active { p.lead } else { p.supporting },
            16.0,
        ))
}
