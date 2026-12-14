// Module extracted from main.rs during modularization.
use super::*;
use crate::library::*;

pub(crate) fn note_format_toolbar(
    state: &State,
    text_color: Color,
    secondary: Color,
    border: Color,
    accent: Color,
) -> El {
    let active = state.note_editor.body.active_marks();
    let has = |kind: &rune::edit::Mark| active.iter().any(|mark| mark.same_kind(kind));
    col()
        .key("note-format-toolbar-wrap")
        .w_full()
        .gap(4.0)
        .child(
            row()
                .key("note-format-toolbar")
                .w_full()
                .h(30.0)
                .gap(5.0)
                .center_y()
                .child(note_format_button(
                    "note-format-bold",
                    "B",
                    rune::edit::Mark::Bold,
                    has(&rune::edit::Mark::Bold),
                    text_color,
                    secondary,
                    border,
                    accent,
                ))
                .child(note_format_button(
                    "note-format-italic",
                    "I",
                    rune::edit::Mark::Italic,
                    has(&rune::edit::Mark::Italic),
                    text_color,
                    secondary,
                    border,
                    accent,
                ))
                .child(note_format_button(
                    "note-format-underline",
                    "U",
                    rune::edit::Mark::Underline,
                    has(&rune::edit::Mark::Underline),
                    text_color,
                    secondary,
                    border,
                    accent,
                ))
                .child(note_format_button(
                    "note-format-strike",
                    "S",
                    rune::edit::Mark::Strike,
                    has(&rune::edit::Mark::Strike),
                    text_color,
                    secondary,
                    border,
                    accent,
                ))
                .child(
                    row()
                        .key("note-format-link")
                        .role("button")
                        .label(tr("Link selected note text"))
                        .h(26.0)
                        .px(6.0)
                        .center()
                        .radius(radius::SM)
                        .fill(
                            if state.note_editor.link_editing
                                || has(&rune::edit::Mark::Link(String::new()))
                            {
                                accent.alpha(0.18)
                            } else {
                                Color::TRANSPARENT
                            },
                        )
                        .border(1.0, border)
                        .on_press(|s: &mut State| {
                            if s.note_editor.link_editing {
                                s.note_editor.link_editing = false;
                            } else {
                                let existing =
                                    s.note_editor.body.active_link().unwrap_or("").to_owned();
                                s.note_editor.link_draft = TextEdit::new(existing);
                                s.note_editor.link_editing = true;
                            }
                        })
                        .child(text("\u{1f517}").font(type_::LABEL).color(
                            if state.note_editor.link_editing {
                                text_color
                            } else {
                                secondary
                            },
                        )),
                )
                .child(
                    row()
                        .key("note-format-image")
                        .role("button")
                        .label(tr("Insert image into note"))
                        .h(26.0)
                        .px(6.0)
                        .center()
                        .radius(radius::SM)
                        .fill(Color::TRANSPARENT)
                        .border(1.0, border)
                        .on_press(|_s: &mut State, tx: &mut Tx| request_note_image_picker(tx))
                        .child(text("\u{1f5bc}").font(type_::LABEL).color(secondary)),
                )
                .child(note_block_button(
                    "note-format-bullet",
                    "•",
                    "Bullet-list",
                    rune::edit::Block::Bullet(0),
                    state
                        .note_editor
                        .body
                        .active_block()
                        .same_kind(rune::edit::Block::Bullet(0)),
                    text_color,
                    secondary,
                    border,
                    accent,
                ))
                .child(note_block_button(
                    "note-format-numbered",
                    "1.",
                    "Numbered-list",
                    rune::edit::Block::Numbered(0),
                    state
                        .note_editor
                        .body
                        .active_block()
                        .same_kind(rune::edit::Block::Numbered(0)),
                    text_color,
                    secondary,
                    border,
                    accent,
                ))
                .child(note_block_button(
                    "note-format-quote",
                    "❝",
                    "Quote",
                    rune::edit::Block::Quote,
                    state
                        .note_editor
                        .body
                        .active_block()
                        .same_kind(rune::edit::Block::Quote),
                    text_color,
                    secondary,
                    border,
                    accent,
                ))
                .child(note_block_button(
                    "note-format-heading",
                    "H1",
                    "Heading",
                    rune::edit::Block::Heading(1),
                    state
                        .note_editor
                        .body
                        .active_block()
                        .same_kind(rune::edit::Block::Heading(1)),
                    text_color,
                    secondary,
                    border,
                    accent,
                ))
                .child(note_block_button(
                    "note-format-code",
                    "</>",
                    "Code-block",
                    rune::edit::Block::Code,
                    state
                        .note_editor
                        .body
                        .active_block()
                        .same_kind(rune::edit::Block::Code),
                    text_color,
                    secondary,
                    border,
                    accent,
                )),
        )
        .child({
            let active_color = state.note_editor.body.active_color().map(str::to_owned);
            let mut colors = row().key("note-color-row").gap(3.0).center_y();
            for hex in NOTE_TEXT_COLORS {
                colors = colors.child(note_color_button(
                    format!("note-color-{}", hex.trim_start_matches('#')),
                    hex,
                    active_color.as_deref() == Some(hex),
                    border,
                    accent,
                ));
            }
            colors = colors.child(
                row()
                    .key("note-color-clear")
                    .role("button")
                    .label(tr("Clear note text color"))
                    .h(20.0)
                    .px(5.0)
                    .center()
                    .radius(radius::SM)
                    .border(1.0, border)
                    .on_press(|s: &mut State| {
                        s.note_editor.body.set_color(None);
                        persist_note_field(s, "body");
                    })
                    .child(text("×").font(type_::LABEL).color(secondary)),
            );
            colors
        })
}

pub(crate) fn html_escape_text(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub(crate) fn html_escape_attr(value: &str) -> String {
    html_escape_text(value).replace('"', "&quot;")
}

pub(crate) fn html_unescape(value: &str) -> String {
    value
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

pub(crate) fn html_attr(tag: &str, name: &str) -> Option<String> {
    for quote in ['"', '\''] {
        let needle = format!("{name}={quote}");
        let mut from = 0usize;
        while let Some(pos) = tag[from..].find(&needle) {
            let abs = from + pos;
            let boundary = abs == 0
                || tag.as_bytes()[abs - 1].is_ascii_whitespace()
                || tag.as_bytes()[abs - 1] == b'/';
            if boundary {
                let value = &tag[abs + needle.len()..];
                let end = value.find(quote)?;
                return Some(html_unescape(&value[..end]));
            }
            from = abs + needle.len();
        }
    }
    None
}

pub(crate) fn note_html_to_editor(
    html: &str,
    images: &mut std::collections::BTreeMap<String, NoteImageMeta>,
) -> String {
    images.clear();
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    let mut counter = 0u32;
    while let Some(start) = rest.find("<img") {
        let after = &rest[start + 4..];
        let looks_like_tag = after.starts_with(char::is_whitespace) || after.starts_with('/');
        let Some(end) = after.find('>') else {
            break;
        };
        if !looks_like_tag {
            out.push_str(&rest[..start + 4]);
            rest = after;
            continue;
        }
        out.push_str(&rest[..start]);
        let tag = &after[..end];
        let src_attr = html_attr(tag, "src").unwrap_or_default();
        let alt = html_attr(tag, "alt").unwrap_or_default();
        let width =
            html_attr(tag, "width").and_then(|v| v.trim_end_matches("px").parse::<f32>().ok());
        let height =
            html_attr(tag, "height").and_then(|v| v.trim_end_matches("px").parse::<f32>().ok());
        counter += 1;
        let id = format!("noteimg-{counter}");
        images.insert(
            id.clone(),
            NoteImageMeta {
                src: src_attr,
                alt: alt.clone(),
                width,
                height,
            },
        );
        let label = if alt.is_empty() {
            "image"
        } else {
            alt.as_str()
        };
        out.push_str(&format!(
            "<span data-pill=\"{id}\">{}</span>",
            html_escape_text(label)
        ));
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

pub(crate) fn editor_html_to_note(
    html: &str,
    images: &std::collections::BTreeMap<String, NoteImageMeta>,
) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(start) = rest.find("<span data-pill=\"") {
        out.push_str(&rest[..start]);
        let after = &rest[start + "<span data-pill=\"".len()..];
        let Some(id_end) = after.find('"') else {
            out.push_str(rest);
            return out;
        };
        let id = &after[..id_end];
        let Some(close) = after.find("</span>") else {
            out.push_str(rest);
            return out;
        };
        if let Some(meta) = images.get(id) {
            let mut tag = format!("<img src=\"{}\"", html_escape_attr(&meta.src));
            if !meta.alt.is_empty() {
                tag.push_str(&format!(" alt=\"{}\"", html_escape_attr(&meta.alt)));
            }
            if let Some(w) = meta.width {
                tag.push_str(&format!(" width=\"{}\"", w as u32));
            }
            if let Some(h) = meta.height {
                tag.push_str(&format!(" height=\"{}\"", h as u32));
            }
            tag.push('>');
            out.push_str(&tag);
        } else {
            out.push_str(
                &rest[start..start + "<span data-pill=\"".len() + close + "</span>".len()],
            );
        }
        rest = &after[close + "</span>".len()..];
    }
    out.push_str(rest);
    out
}

thread_local! {
    static NOTE_IMAGE_SOURCES: std::cell::RefCell<std::collections::HashMap<String, (String, Option<f32>, Option<f32>)>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
    static NOTE_IMAGE_DECODE: std::cell::RefCell<std::collections::HashMap<String, Option<(rune::Pixels, u32, u32)>>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

pub(crate) fn register_note_images(images: &std::collections::BTreeMap<String, NoteImageMeta>) {
    NOTE_IMAGE_SOURCES.with(|sources| {
        let mut sources = sources.borrow_mut();
        sources.clear();
        for (id, meta) in images {
            sources.insert(id.clone(), (meta.src.clone(), meta.width, meta.height));
        }
    });
}

pub(crate) fn decode_note_image_bytes(src: &str) -> Option<Vec<u8>> {
    if let Some(base64) = src
        .strip_prefix("data:")
        .and_then(|v| v.split(";base64,").nth(1))
    {
        return base64_decode(base64);
    }
    std::fs::read(src).ok()
}

pub(crate) fn base64_decode(input: &str) -> Option<Vec<u8>> {
    fn value(byte: u8) -> Option<u32> {
        match byte {
            b'A'..=b'Z' => Some((byte - b'A') as u32),
            b'a'..=b'z' => Some((byte - b'a' + 26) as u32),
            b'0'..=b'9' => Some((byte - b'0' + 52) as u32),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut acc = 0u32;
    let mut bits = 0u32;
    for byte in input.bytes().filter(|b| !b.is_ascii_whitespace()) {
        if byte == b'=' {
            break;
        }
        acc = (acc << 6) | value(byte)?;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

pub(crate) fn note_inline_image(id: &str) -> Option<rune::InlineImage> {
    let (src, width_attr, height_attr) =
        NOTE_IMAGE_SOURCES.with(|sources| sources.borrow().get(id).cloned())?;
    let decoded = NOTE_IMAGE_DECODE.with(|cache| {
        if let Some(hit) = cache.borrow().get(&src) {
            return hit.clone();
        }
        let loaded = (|| {
            let bytes = decode_note_image_bytes(&src)?;
            let rgba = image::load_from_memory(&bytes).ok()?.into_rgba8();
            let (width, height) = rgba.dimensions();
            let pixels = rune::Pixels::from_rgba(width, height, rgba.into_vec());
            Some((pixels, width, height))
        })();
        cache.borrow_mut().insert(src.clone(), loaded.clone());
        loaded
    })?;
    let (pixels, natural_w, natural_h) = decoded;
    let mut width = width_attr.unwrap_or(natural_w as f32);
    let mut height = height_attr.unwrap_or(natural_h as f32);
    if width_attr.is_some() && height_attr.is_none() {
        height = width * natural_h as f32 / natural_w.max(1) as f32;
    } else if height_attr.is_some() && width_attr.is_none() {
        width = height * natural_w as f32 / natural_h.max(1) as f32;
    }
    const MAX_WIDTH: f32 = 420.0;
    if width > MAX_WIDTH {
        height *= MAX_WIDTH / width;
        width = MAX_WIDTH;
    }
    let descent = 2.0f32;
    let ascent = (height - descent).max(1.0);
    Some(rune::InlineImage::new(pixels, width, ascent, descent))
}

pub(crate) fn request_note_image_picker(tx: &mut Tx) {
    let options = rune::FileDialogOptions {
        title: "Insert image".into(),
        ..Default::default()
    }
    .filter("Images", &["png", "jpg", "jpeg", "gif", "webp"]);
    tx.open_files(options, |s: &mut State, result, _| {
        if let Ok(Some(paths)) = result {
            if let Some(path) = paths.into_iter().next() {
                insert_note_image(s, &path);
            }
        }
    });
}

pub(crate) fn insert_note_image(s: &mut State, path: &std::path::Path) {
    if s.note_editor.note_item_id.is_none() {
        s.status = "Select a note before inserting an image".to_owned();
        return;
    }
    let Some(ext) = path
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase)
    else {
        s.status = "Image file needs an extension".to_owned();
        return;
    };
    let files_dir = s
        .db_path
        .parent()
        .map(|parent| parent.join("files"))
        .unwrap_or_else(|| std::path::PathBuf::from("files"));
    let target = files_dir.join(format!("note-image-{}.{}", uuid::Uuid::now_v7(), ext));
    if std::fs::create_dir_all(&files_dir)
        .and_then(|_| std::fs::copy(path, &target))
        .is_err()
    {
        s.status = "Could not copy the image into the library".to_owned();
        return;
    }
    let mut counter = s.note_editor.images.len() as u32 + 1;
    let id = loop {
        let candidate = format!("noteimg-{counter}");
        if !s.note_editor.images.contains_key(&candidate) {
            break candidate;
        }
        counter += 1;
    };
    let alt = path
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("image")
        .to_owned();
    s.note_editor.images.insert(
        id.clone(),
        NoteImageMeta {
            src: target.to_string_lossy().into_owned(),
            alt: alt.clone(),
            width: None,
            height: None,
        },
    );
    register_note_images(&s.note_editor.images);
    s.note_editor.body.insert_pill(id, &alt);
    persist_note_field(s, "body");
    s.status = format!("Inserted image {alt}");
}

pub(crate) fn note_input(
    key: &'static str,
    label: &'static str,
    edit: &TextEdit,
    multiline: bool,
    text_color: Color,
    secondary: Color,
    border: Color,
) -> El {
    let input = text_input(edit, type_::BODY)
        .key(format!("note-edit-{key}"))
        .label(label)
        .color(text_color)
        .w_full()
        .px(8.0)
        .py(5.0)
        .radius(radius::SM)
        .fill(Color::TRANSPARENT)
        .border(1.0, border)
        .on_edit(move |s: &mut State| note_edit_for_key(s, key))
        .on_input_change(move |s: &mut State, _| persist_note_field(s, key));
    let input = if multiline {
        input.min_h(150.0).return_inserts_newline(true)
    } else {
        input.single_line().h(30.0)
    };
    let input = if key == "body" {
        input.pill_inline_image(note_inline_image)
    } else {
        input
    };
    col()
        .key(format!("detail-{label}"))
        .w_full()
        .gap(2.0)
        .child(text(label).font(type_::LABEL).color(secondary))
        .child(input)
}

pub(crate) fn note_edit_for_key<'a>(s: &'a mut State, key: &str) -> &'a mut TextEdit {
    match key {
        "title" => &mut s.note_editor.title,
        "body" => &mut s.note_editor.body,
        _ => unreachable!("unknown note editor key"),
    }
}

pub(crate) fn persist_note_field(s: &mut State, key: &'static str) {
    let Some(note_item_id) = s.note_editor.note_item_id else {
        return;
    };
    let value = note_edit_for_key(s, key).text.clone();
    let body_html = if key == "body" {
        Some(editor_html_to_note(
            &note_edit_for_key(s, key).to_html(),
            &s.note_editor.images,
        ))
    } else {
        None
    };
    let Some(note_index) = s
        .selected_notes
        .iter()
        .position(|note| note.item_id == note_item_id)
    else {
        return;
    };
    let mut note = s.selected_notes[note_index].clone();
    match key {
        "title" => note.title = value.clone(),
        "body" => {
            note.plain_text = value.clone();
            note.html = body_html.unwrap_or_else(|| plaintext_to_html(&value));
        }
        _ => unreachable!(),
    }
    s.selected_notes[note_index] = note.clone();
    s.note_texts.insert(note_item_id, note.plain_text.clone());
    if key == "title" {
        if let Some(item) = s.items.iter_mut().find(|item| item.id == note_item_id) {
            let _ = item.set_field("title", value.clone());
        }
    }
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        let _ = store.apply(studium_core::LibraryCommand::UpsertNote { note: note.clone() });
        if key == "title" {
            let fields = [("title".to_owned(), MetadataValue::Text(value))]
                .into_iter()
                .collect();
            let _ = store.apply(studium_core::LibraryCommand::UpdateItemFields {
                item_id: note_item_id,
                fields,
            });
        }
    }
}

pub(crate) fn plaintext_to_html(text: &str) -> String {
    let escaped = text
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    escaped
        .split("\n\n")
        .map(|paragraph| format!("<p>{}</p>", paragraph.replace('\n', "<br>")))
        .collect::<Vec<_>>()
        .join("")
}

pub(crate) fn metadata_input(
    key: &'static str,
    label: &'static str,
    edit: &TextEdit,
    multiline: bool,
    text_color: Color,
    secondary: Color,
    border: Color,
) -> El {
    let input = text_input(edit, type_::BODY)
        .key(format!("metadata-{key}"))
        .label(label)
        .color(text_color)
        .w_full()
        .px(8.0)
        .py(5.0)
        .radius(radius::SM)
        .fill(Color::TRANSPARENT)
        .border(1.0, border)
        .on_edit(move |s: &mut State| metadata_edit_for_key(s, key))
        .on_input_change(move |s: &mut State, _| persist_metadata_field(s, key));
    let input = if multiline {
        input.min_h(76.0).return_inserts_newline(true)
    } else {
        input.single_line().h(30.0)
    };
    col()
        .key(format!("detail-{label}"))
        .w_full()
        .gap(2.0)
        .child(text(label).font(type_::LABEL).color(secondary))
        .child(input)
}

pub(crate) fn metadata_edit_for_key<'a>(s: &'a mut State, key: &str) -> &'a mut TextEdit {
    match key {
        "title" => &mut s.metadata.title,
        "date" => &mut s.metadata.date,
        "publicationTitle" => &mut s.metadata.publication,
        "DOI" => &mut s.metadata.doi,
        "abstractNote" => &mut s.metadata.abstract_note,
        _ => unreachable!("unknown metadata editor key"),
    }
}

pub(crate) fn persist_metadata_field(s: &mut State, key: &'static str) {
    let Some(item_id) = s.metadata.item_id else {
        return;
    };
    let value = metadata_edit_for_key(s, key).text.clone();
    if let Some(item) = s.items.iter_mut().find(|item| item.id == item_id) {
        let _ = item.set_field(key, value.clone());
        item.modified_at = studium_core::time::now_iso8601();
    }
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        let fields = [(key.to_owned(), MetadataValue::Text(value))]
            .into_iter()
            .collect();
        apply_undoable(
            s,
            &mut store,
            studium_core::LibraryCommand::UpdateItemFields { item_id, fields },
            "metadata editing",
        );
    }
}

pub(crate) fn detail_section(
    label: &str,
    value: String,
    text_color: Color,
    secondary: Color,
) -> El {
    col()
        .key(format!("detail-{label}"))
        .w_full()
        .gap(2.0)
        .child(text(label).font(type_::LABEL).color(secondary))
        .child(text(value).font(type_::BODY).color(text_color))
}
