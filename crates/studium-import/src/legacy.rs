//! Direct migration from the legacy reference application's SQLite database.
//!
//! Reads the source database read-only and copies items, creators, fields,
//! tags, notes, collections, and file attachments into a studium library.
//! Annotations are counted but not imported in this version.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use studium_core::{
    Attachment, AttachmentId, AttachmentLinkMode, Creator, Item, ItemId, ItemKind, LibraryId, Note,
    NoteId,
};
use studium_store::Store;

#[derive(Debug, Default, Clone)]
pub struct MigrationReport {
    pub items: usize,
    pub notes: usize,
    pub attachments: usize,
    pub attachments_missing_files: usize,
    pub collections: usize,
    pub tags: usize,
    pub annotations_skipped: usize,
    pub annotations_imported: usize,
    pub unknown_types: Vec<String>,
    pub errors: Vec<String>,
}

#[derive(Debug)]
struct LegacyItemRow {
    item_id: i64,
    type_name: String,
    fields: BTreeMap<String, String>,
    creators: Vec<(String, String, i64, i64)>, // first, last, order, type
    tags: Vec<String>,
}

/// Migrate the user library of a legacy database into `store`.
///
/// `legacy_db` is the path to the source SQLite file. `storage_dir` is the
/// legacy storage directory used to resolve `storage:` attachment paths.
/// Attachments are linked in place, not copied, so the original files must
/// stay where they are.
pub fn migrate_legacy_db(
    legacy_db: &Path,
    storage_dir: &Path,
    store: &mut Store,
    library: LibraryId,
) -> Result<MigrationReport, String> {
    let conn = Connection::open_with_flags(legacy_db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| format!("open legacy db: {e}"))?;
    let mut report = MigrationReport::default();

    // Field id -> name, type id -> name lookups.
    let field_names: BTreeMap<i64, String> = conn
        .prepare("SELECT fieldID, fieldName FROM fields")
        .map_err(|e| e.to_string())?
        .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
        .map_err(|e| e.to_string())?
        .filter_map(|r| r.ok())
        .collect();
    let type_names: BTreeMap<i64, String> = conn
        .prepare("SELECT itemTypeID, typeName FROM itemTypes")
        .map_err(|e| e.to_string())?
        .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
        .map_err(|e| e.to_string())?
        .filter_map(|r| r.ok())
        .collect();
    let creator_type_names: BTreeMap<i64, String> = conn
        .prepare("SELECT creatorTypeID, creatorType FROM creatorTypes")
        .map_err(|e| e.to_string())?
        .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
        .map_err(|e| e.to_string())?
        .filter_map(|r| r.ok())
        .collect();

    // Regular items: exclude attachments, notes and annotations (they are
    // handled as children of their parents below).
    let mut rows: Vec<LegacyItemRow> = Vec::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT i.itemID, i.itemTypeID FROM items i
                 WHERE i.itemID NOT IN (SELECT itemID FROM itemAttachments)
                   AND i.itemID NOT IN (SELECT itemID FROM itemNotes)
                   AND i.itemID NOT IN (SELECT itemID FROM itemAnnotations)
                   AND i.itemID NOT IN (SELECT itemID FROM deletedItems)",
            )
            .map_err(|e| e.to_string())?;
        let ids: Vec<(i64, i64)> = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))
            .map_err(|e| e.to_string())?
            .filter_map(|r| r.ok())
            .collect();
        for (item_id, type_id) in ids {
            let type_name = type_names.get(&type_id).cloned().unwrap_or_default();
            let mut fields = BTreeMap::new();
            let mut fstmt = conn
                .prepare(
                    "SELECT d.fieldID, v.value FROM itemData d
                     JOIN itemDataValues v ON v.valueID = d.valueID
                     WHERE d.itemID = ?1",
                )
                .map_err(|e| e.to_string())?;
            let pairs: Vec<(i64, String)> = fstmt
                .query_map([item_id], |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
                })
                .map_err(|e| e.to_string())?
                .filter_map(|r| r.ok())
                .collect();
            for (field_id, value) in pairs {
                if let Some(name) = field_names.get(&field_id) {
                    fields.insert(name.clone(), value);
                }
            }
            let mut creators = Vec::new();
            let mut cstmt = conn
                .prepare(
                    "SELECT c.firstName, c.lastName, ic.orderIndex, ic.creatorTypeID, c.fieldMode
                     FROM itemCreators ic JOIN creators c ON c.creatorID = ic.creatorID
                     WHERE ic.itemID = ?1 ORDER BY ic.orderIndex",
                )
                .map_err(|e| e.to_string())?;
            let crows: Vec<(String, String, i64, i64, i64)> = cstmt
                .query_map([item_id], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, i64>(3)?,
                        r.get::<_, i64>(4)?,
                    ))
                })
                .map_err(|e| e.to_string())?
                .filter_map(|r| r.ok())
                .collect();
            for (first, last, order, type_id, field_mode) in crows {
                let first = if field_mode == 1 {
                    String::new()
                } else {
                    first
                };
                creators.push((first, last, order, type_id));
            }
            let mut tags = Vec::new();
            let mut tstmt = conn
                .prepare(
                    "SELECT t.name FROM itemTags it JOIN tags t ON t.tagID = it.tagID
                     WHERE it.itemID = ?1",
                )
                .map_err(|e| e.to_string())?;
            let mut tag_rows: Vec<String> = tstmt
                .query_map([item_id], |r| r.get::<_, String>(0))
                .map_err(|e| e.to_string())?
                .filter_map(|r| r.ok())
                .collect();
            tags.append(&mut tag_rows);
            rows.push(LegacyItemRow {
                item_id,
                type_name,
                fields,
                creators,
                tags,
            });
        }
    }

    // Import regular items, remembering the id mapping for children.
    let mut id_map: BTreeMap<i64, ItemId> = BTreeMap::new();
    for row in &rows {
        let kind = match ItemKind::parse(&row.type_name) {
            Ok(kind) => kind,
            Err(_) => {
                report.unknown_types.push(row.type_name.clone());
                ItemKind::Document
            }
        };
        let mut item = Item::new(library, kind);
        for (key, value) in &row.fields {
            if key == "title" {
                continue;
            }
            let _ = item.set_field(key.clone(), value.clone());
        }
        if let Some(title) = row.fields.get("title") {
            let _ = item.set_field("title", title.clone());
        }
        for (first, last, order, _type_id) in &row.creators {
            item.creators
                .push(Creator::person(first, last, *order as u32));
        }
        item.tags = row.tags.iter().cloned().collect();
        report.tags += row.tags.len();
        if let Err(e) = store.upsert_item(&item) {
            report.errors.push(format!("item {}: {e}", row.item_id));
            continue;
        }
        id_map.insert(row.item_id, item.id);
        report.items += 1;
    }
    let _ = creator_type_names;

    // Notes as child items.
    {
        let mut stmt = conn
            .prepare("SELECT itemID, parentItemID, note, title FROM itemNotes")
            .map_err(|e| e.to_string())?;
        let notes: Vec<(i64, Option<i64>, String, Option<String>)> = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, Option<i64>>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                ))
            })
            .map_err(|e| e.to_string())?
            .filter_map(|r| r.ok())
            .collect();
        for (_legacy_id, parent, html, title) in notes {
            let parent_item = parent.and_then(|p| id_map.get(&p).copied());
            let mut note_item = Item::new(library, ItemKind::Note);
            let plain = strip_tags(&html);
            let note_title = title.unwrap_or_else(|| plain.chars().take(60).collect());
            let _ = note_item.set_field("title", note_title.clone());
            if let Err(e) = store.upsert_item(&note_item) {
                report.errors.push(format!("note item: {e}"));
                continue;
            }
            let note = Note {
                id: NoteId::new(),
                item_id: note_item.id,
                parent_item_id: parent_item,
                title: note_title,
                html: html.clone(),
                plain_text: plain,
            };
            if let Err(e) = store.upsert_note(&note) {
                report.errors.push(format!("note: {e}"));
                continue;
            }
            report.notes += 1;
        }
    }

    // Attachments: link the original files in place.
    {
        let mut stmt = conn
            .prepare(
                "SELECT a.itemID, a.parentItemID, a.contentType, a.path, i.key
                 FROM itemAttachments a JOIN items i ON i.itemID = a.itemID",
            )
            .map_err(|e| e.to_string())?;
        let attachments: Vec<(i64, Option<i64>, Option<String>, Option<String>, String)> = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, Option<i64>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, String>(4)?,
                ))
            })
            .map_err(|e| e.to_string())?
            .filter_map(|r| r.ok())
            .collect();
        for (_legacy_id, parent, content_type, path, key) in attachments {
            let Some(raw_path) = path else { continue };
            let resolved = resolve_attachment_path(storage_dir, &key, &raw_path);
            let Some(resolved) = resolved else { continue };
            if !resolved.exists() {
                report.attachments_missing_files += 1;
                continue;
            }
            let parent_item = parent.and_then(|p| id_map.get(&p).copied());
            let mut attachment_item = Item::new(library, ItemKind::Attachment);
            let title = resolved
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Attachment".to_owned());
            let _ = attachment_item.set_field("title", title.clone());
            if let Err(e) = store.upsert_item(&attachment_item) {
                report.errors.push(format!("attachment item: {e}"));
                continue;
            }
            id_map.insert(_legacy_id, attachment_item.id);
            let attachment = Attachment {
                id: AttachmentId::new(),
                item_id: attachment_item.id,
                parent_item_id: parent_item,
                link_mode: AttachmentLinkMode::LinkedFile,
                content_type: content_type.unwrap_or_else(|| "application/pdf".to_owned()),
                path: resolved.to_string_lossy().into_owned(),
                content_hash: None,
                title,
            };
            if let Err(e) = store.add_attachment(&attachment) {
                report.errors.push(format!("attachment: {e}"));
                continue;
            }
            report.attachments += 1;
        }
    }

    // Collections with hierarchy and membership.
    {
        #[allow(clippy::type_complexity)]
        let mut stmt = conn
            .prepare("SELECT collectionID, collectionName, parentCollectionID FROM collections")
            .map_err(|e| e.to_string())?;
        let cols: Vec<(i64, String, Option<i64>)> = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<i64>>(2)?,
                ))
            })
            .map_err(|e| e.to_string())?
            .filter_map(|r| r.ok())
            .collect();
        // Create parents before children by walking until fixed point.
        let mut col_map: BTreeMap<i64, studium_core::CollectionId> = BTreeMap::new();
        let mut pending: Vec<_> = cols.clone();
        let mut progress = true;
        while progress && !pending.is_empty() {
            progress = false;
            let mut next = Vec::new();
            for (legacy_id, name, parent) in pending {
                let parent_new = parent.and_then(|p| col_map.get(&p).copied());
                if parent.is_some() && parent_new.is_none() {
                    next.push((legacy_id, name, parent));
                    continue;
                }
                match store.create_collection(library, &name, parent_new) {
                    Ok(id) => {
                        col_map.insert(legacy_id, id);
                        report.collections += 1;
                        progress = true;
                    }
                    Err(e) => report.errors.push(format!("collection {name}: {e}")),
                }
            }
            pending = next;
        }
        // Membership.
        let mut mstmt = conn
            .prepare("SELECT collectionID, itemID FROM collectionItems")
            .map_err(|e| e.to_string())?;
        let members: Vec<(i64, i64)> = mstmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))
            .map_err(|e| e.to_string())?
            .filter_map(|r| r.ok())
            .collect();
        for (collection, item) in members {
            if let (Some(col), Some(it)) = (col_map.get(&collection), id_map.get(&item)) {
                let _ = store.add_item_to_collection(*col, *it);
            }
        }
    }

    // Annotations: the position json format is compatible with studium's
    // reader, so highlights, underlines, ink and notes transfer directly.
    {
        let mut stmt = conn
            .prepare(
                "SELECT itemID, parentItemID, type, text, comment, color, pageLabel, sortIndex, position
                 FROM itemAnnotations",
            )
            .map_err(|e| e.to_string())?;
        let rows: Vec<(
            i64,
            i64,
            i64,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            String,
            String,
        )> = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, Option<String>>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, String>(8)?,
                ))
            })
            .map_err(|e| e.to_string())?
            .filter_map(|r| r.ok())
            .collect();
        for (_id, parent, kind, text, comment, color, page_label, sort_index, position) in rows {
            let Some(attachment_item) = id_map.get(&parent).copied() else {
                report.annotations_skipped += 1;
                continue;
            };
            let kind = match kind {
                1 => studium_core::AnnotationKind::Highlight,
                2 => studium_core::AnnotationKind::Note,
                3 => studium_core::AnnotationKind::Image,
                4 => studium_core::AnnotationKind::Ink,
                5 => studium_core::AnnotationKind::Underline,
                _ => {
                    report.annotations_skipped += 1;
                    continue;
                }
            };
            let position: serde_json::Value = match serde_json::from_str(&position) {
                Ok(value) => value,
                Err(_) => {
                    report.annotations_skipped += 1;
                    continue;
                }
            };
            let mut annotation_item = Item::new(library, ItemKind::Annotation);
            let _ = annotation_item.set_field(
                "title",
                text.clone().unwrap_or_else(|| "Annotation".to_owned()),
            );
            if store.upsert_item(&annotation_item).is_err() {
                report.annotations_skipped += 1;
                continue;
            }
            let annotation = studium_core::Annotation {
                id: annotation_item.id,
                attachment_item_id: attachment_item,
                kind,
                page_label: page_label.unwrap_or_default(),
                sort_index,
                position,
                text,
                comment,
                color: color.unwrap_or_else(|| "#ffd400".to_owned()),
            };
            if store.upsert_annotation(&annotation).is_ok() {
                report.annotations_imported += 1;
            } else {
                report.annotations_skipped += 1;
            }
        }
    }

    Ok(report)
}

fn resolve_attachment_path(storage_dir: &Path, key: &str, raw: &str) -> Option<PathBuf> {
    if let Some(rest) = raw.strip_prefix("storage:") {
        return Some(storage_dir.join(key).join(rest));
    }
    if raw.starts_with("attachments:") {
        return Some(storage_dir.join(raw.trim_start_matches("attachments:")));
    }
    let path = PathBuf::from(raw);
    if path.is_absolute() {
        return Some(path);
    }
    None
}

fn strip_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut inside = false;
    for ch in html.chars() {
        match ch {
            '<' => inside = true,
            '>' => inside = false,
            _ if !inside => out.push(ch),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}
