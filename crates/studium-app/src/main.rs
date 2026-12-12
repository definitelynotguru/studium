#![forbid(unsafe_code)]

use rune::tok::{self, radius, type_};
use rune::{AppSpec, Color, Cx, El, ScrollSpec, TextEdit, col, el, row, text, text_input};
use std::path::PathBuf;
use studium_core::Item;
use studium_store::Store;

struct State {
    items: Vec<Item>,
    filter: TextEdit,
    selected: usize,
    status: String,
}

impl Default for State {
    fn default() -> Self {
        let db = default_db_path();
        if let Some(parent) = db.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let (items, status) = match Store::open(&db) {
            Ok(store) => match store.list_items(10_000) {
                Ok(items) => {
                    let count = items.len();
                    (items, format!("{count} items"))
                }
                Err(error) => (Vec::new(), format!("Could not read library: {error}")),
            },
            Err(error) => (Vec::new(), format!("Could not open library: {error}")),
        };
        Self {
            items,
            filter: TextEdit::default(),
            selected: 0,
            status,
        }
    }
}

fn default_db_path() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    home.join(".local/share/studium/studium.db")
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    let dark = cx.system_dark();
    let t = tok::theme(dark);
    let accent = tok::accent(0, dark);
    let query = s.filter.text.trim().to_lowercase();
    let filtered = s
        .items
        .iter()
        .enumerate()
        .filter(|(_, item)| {
            query.is_empty()
                || item.title().to_lowercase().contains(&query)
                || item.creators.iter().any(|creator| creator.name.display().to_lowercase().contains(&query))
                || item.tags.iter().any(|tag| tag.to_lowercase().contains(&query))
        })
        .collect::<Vec<_>>();

    let search = text_input(&s.filter, type_::BODY)
        .key("search")
        .label("Search library")
        .placeholder("Search title, creators, or tags", t.text_secondary)
        .single_line()
        .color(t.text)
        .w(320.0)
        .h(32.0)
        .px(10.0)
        .radius(radius::SM)
        .fill(t.card)
        .border(1.0, t.card_border)
        .focus_border(accent)
        .on_edit(|s: &mut State| {
            s.selected = 0;
            &mut s.filter
        });

    let toolbar = row()
        .key("toolbar")
        .w_full()
        .h(52.0)
        .px(14.0)
        .gap(14.0)
        .center_y()
        .fill(t.card)
        .child(text("Studium").role("heading").level(1).font(type_::TITLE).color(t.text).grow(1.0))
        .child(search);

    let mut collections = col().key("collections").w(220.0).h_full().py(10.0).px(8.0).gap(2.0).fill(t.bg).border(1.0, t.separator);
    collections = collections
        .child(text("Library").font(type_::LABEL).color(t.text_secondary).px(8.0).py(6.0))
        .child(
            row()
                .key("collection-all")
                .w_full()
                .h(30.0)
                .px(8.0)
                .radius(radius::SM)
                .center_y()
                .fill(accent.alpha(0.18))
                .child(text("My Library").font(type_::BODY).color(t.text).grow(1.0))
                .child(text(filtered.len().to_string()).font(type_::LABEL).color(t.text_secondary)),
        )
        .child(
            row()
                .key("collection-workspaces")
                .w_full()
                .h(30.0)
                .px(8.0)
                .radius(radius::SM)
                .center_y()
                .child(text("Research workspaces").font(type_::BODY).color(t.text_secondary).grow(1.0)),
        );

    let header = row()
        .key("item-header")
        .w_full()
        .h(28.0)
        .px(12.0)
        .gap(10.0)
        .center_y()
        .fill(t.card)
        .child(text("Title").font(type_::LABEL).color(t.text_secondary).grow(1.0))
        .child(text("Creator").font(type_::LABEL).color(t.text_secondary).w(180.0))
        .child(text("Date").font(type_::LABEL).color(t.text_secondary).w(72.0));

    let mut rows = col().key("items").w_full().gap(1.0);
    for (row_index, (item_index, item)) in filtered.iter().enumerate() {
        let item_index = *item_index;
        let selected = item_index == s.selected;
        let creators = item.creators.iter().map(|creator| creator.name.display()).collect::<Vec<_>>().join("; ");
        let date = item.fields.get("date").map(|value| value.as_text().chars().take(10).collect::<String>()).unwrap_or_default();
        let fill = if selected { accent.alpha(0.22) } else if row_index % 2 == 0 { t.card } else { t.bg };
        rows = rows.child(
            row()
                .key(format!("item-{item_index}"))
                .role("row")
                .label(item.title())
                .w_full()
                .h(30.0)
                .px(12.0)
                .gap(10.0)
                .center_y()
                .fill(fill)
                .on_press(move |s: &mut State| s.selected = item_index)
                .child(text(item.title()).font(type_::BODY).color(t.text).grow(1.0).truncate())
                .child(text(creators).font(type_::BODY).color(t.text_secondary).w(180.0).truncate())
                .child(text(date).font(type_::BODY).color(t.text_secondary).w(72.0)),
        );
    }
    if filtered.is_empty() {
        rows = rows.child(
            el()
                .key("empty-items")
                .w_full()
                .h(160.0)
                .center()
                .child(text("No items match this view").font(type_::BODY).color(t.text_secondary)),
        );
    }
    let center = col()
        .key("item-table")
        .grow(1.0)
        .shrink()
        .h_full()
        .fill(t.bg)
        .child(header)
        .child(rows.scroll(ScrollSpec { stick_bottom: false }).grow(1.0).min_h(0.0));

    let detail = detail_pane(s.items.get(s.selected), t.text, t.text_secondary, t.card, t.card_border);
    let content = row()
        .key("library-content")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(collections)
        .child(center)
        .child(detail);

    let status = row()
        .key("status")
        .w_full()
        .h(26.0)
        .px(12.0)
        .center_y()
        .fill(t.card)
        .child(text(s.status.clone()).font(type_::LABEL).color(t.text_secondary));

    col().w_full().h_full().fill(t.bg).child(toolbar).child(content).child(status)
}

fn detail_pane(item: Option<&Item>, text_color: Color, secondary: Color, card: Color, border: Color) -> El {
    let mut pane = col()
        .key("details")
        .w(300.0)
        .h_full()
        .padding(14.0)
        .gap(10.0)
        .fill(card)
        .border(1.0, border)
        .child(text("Item details").role("heading").level(2).font(type_::TITLE).color(text_color));
    let Some(item) = item else {
        return pane.child(text("Select an item to inspect its metadata.").font(type_::BODY).color(secondary));
    };
    pane = pane
        .child(text(item.title()).font(type_::TITLE).color(text_color))
        .child(text(format!("Type: {}", item.kind.as_str())).font(type_::BODY).color(secondary));
    if !item.creators.is_empty() {
        let creators = item.creators.iter().map(|creator| format!("{} ({})", creator.name.display(), creator.role.as_str())).collect::<Vec<_>>().join("\n");
        pane = pane.child(detail_section("Creators", creators, text_color, secondary));
    }
    for (key, value) in &item.fields {
        if key == "title" || key.starts_with('_') {
            continue;
        }
        pane = pane.child(detail_section(key, value.as_text(), text_color, secondary));
    }
    if !item.tags.is_empty() {
        pane = pane.child(detail_section("Tags", item.tags.iter().cloned().collect::<Vec<_>>().join(", "), text_color, secondary));
    }
    pane
}

fn detail_section(label: &str, value: String, text_color: Color, secondary: Color) -> El {
    col()
        .key(format!("detail-{label}"))
        .w_full()
        .gap(2.0)
        .child(text(label).font(type_::LABEL).color(secondary))
        .child(text(value).font(type_::BODY).color(text_color))
}

fn main() {
    rune::run(AppSpec::<State> {
        scenes: &[("default", |_| {})],
        ..AppSpec::new("Studium", (1180.0, 760.0), State::default, view)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    #[test]
    fn library_shell_renders_three_panes() {
        let mut rt = Runtime::new(State::default(), view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("collections").is_some());
        assert!(rt.find("item-table").is_some());
        assert!(rt.find("details").is_some());
        assert!(rt.find("search").is_some());
    }
}
