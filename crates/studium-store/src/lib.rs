#![forbid(unsafe_code)]

use rusqlite::{params, Connection, OptionalExtension};
use studium_core::{
    normalize_text, Attachment, AttachmentId, AttachmentLinkMode, CollectionId, CreatorName,
    CreatorRole, GraphEdge, Item, ItemId, ItemKind, LibraryEvent, LibraryId, MetadataValue,
    Provenance, RelationshipKind,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use thiserror::Error;

pub type Result<T> = std::result::Result<T, StoreError>;

#[derive(Debug, Error)]
pub enum StoreError {
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error(transparent)]
    Domain(#[from] studium_core::Error),
    #[error("invalid persisted enum value `{0}`")]
    InvalidEnum(String),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
}

pub struct Store {
    conn: Connection,
}

impl Store {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let conn = Connection::open(path)?;
        let store = Self { conn };
        store.migrate()?;
        Ok(store)
    }

    pub fn in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        let store = Self { conn };
        store.migrate()?;
        Ok(store)
    }

    fn migrate(&self) -> Result<()> {
        self.conn.pragma_update(None, "foreign_keys", "ON")?;
        self.conn.pragma_update(None, "journal_mode", "WAL")?;
        self.conn.pragma_update(None, "synchronous", "NORMAL")?;
        self.conn.execute_batch(SCHEMA)?;
        Ok(())
    }

    pub fn ensure_library(&self, name: &str) -> Result<LibraryId> {
        if let Some(id) = self
            .conn
            .query_row("SELECT id FROM libraries ORDER BY rowid LIMIT 1", [], |row| row.get::<_, String>(0))
            .optional()?
        {
            return Ok(LibraryId::parse(&id)?);
        }
        let id = LibraryId::new();
        self.conn.execute(
            "INSERT INTO libraries (id, name, kind) VALUES (?1, ?2, 'user')",
            params![id.to_string(), name],
        )?;
        Ok(id)
    }

    pub fn upsert_item(&mut self, item: &Item) -> Result<LibraryEvent> {
        item.validate()?;
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO libraries (id, name, kind)
             SELECT ?1, 'My Library', 'user'
             WHERE NOT EXISTS (SELECT 1 FROM libraries WHERE id = ?1)",
            params![item.library_id.to_string()],
        )?;
        tx.execute(
            "INSERT INTO items (id, library_id, kind, created_at, modified_at, deleted)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET
               library_id = excluded.library_id,
               kind = excluded.kind,
               modified_at = excluded.modified_at,
               deleted = excluded.deleted",
            params![
                item.id.to_string(),
                item.library_id.to_string(),
                item.kind.as_str(),
                item.created_at,
                item.modified_at,
                item.deleted as i64,
            ],
        )?;
        tx.execute("DELETE FROM item_fields WHERE item_id = ?1", params![item.id.to_string()])?;
        for (key, value) in &item.fields {
            let text = value.as_text();
            tx.execute(
                "INSERT INTO item_fields (item_id, field_key, value, value_normalized)
                 VALUES (?1, ?2, ?3, ?4)",
                params![item.id.to_string(), key, text, normalize_text(&text)],
            )?;
        }
        tx.execute("DELETE FROM item_creators WHERE item_id = ?1", params![item.id.to_string()])?;
        for creator in &item.creators {
            let (first, last, organization) = match &creator.name {
                CreatorName::Person { first, last } => (Some(first), Some(last), None),
                CreatorName::Organization { name } => (None, None, Some(name)),
            };
            tx.execute(
                "INSERT INTO item_creators (item_id, position, role, first_name, last_name, organization_name)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![item.id.to_string(), creator.order, creator.role.as_str(), first, last, organization],
            )?;
        }
        tx.execute("DELETE FROM item_tags WHERE item_id = ?1", params![item.id.to_string()])?;
        for tag in &item.tags {
            tx.execute(
                "INSERT INTO tags (name, name_normalized) VALUES (?1, ?2)
                 ON CONFLICT(name) DO NOTHING",
                params![tag, normalize_text(tag)],
            )?;
            tx.execute(
                "INSERT INTO item_tags (item_id, tag_name) VALUES (?1, ?2)
                 ON CONFLICT(item_id, tag_name) DO NOTHING",
                params![item.id.to_string(), tag],
            )?;
        }
        Self::reindex_item_tx(&tx, item)?;
        tx.commit()?;
        Ok(LibraryEvent::ItemCreated { item_id: item.id, library_id: item.library_id })
    }

    fn reindex_item_tx(tx: &Connection, item: &Item) -> Result<()> {
        let id = item.id.to_string();
        tx.execute("DELETE FROM item_search WHERE item_id = ?1", params![id])?;
        let creators = item.creators.iter().map(|c| c.name.display()).collect::<Vec<_>>().join("; ");
        let tags = item.tags.iter().cloned().collect::<Vec<_>>().join("; ");
        let body = item.fields.values().map(MetadataValue::as_text).collect::<Vec<_>>().join("\n");
        tx.execute(
            "INSERT INTO item_search (item_id, title, creators, tags, body)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![item.id.to_string(), item.title(), creators, tags, body],
        )?;
        Ok(())
    }

    pub fn item(&self, item_id: ItemId) -> Result<Option<Item>> {
        let id = item_id.to_string();
        let row = self
            .conn
            .query_row(
                "SELECT library_id, kind, created_at, modified_at, deleted FROM items WHERE id = ?1",
                params![id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, i64>(4)?,
                    ))
                },
            )
            .optional()?;
        let Some((library_id, kind, created_at, modified_at, deleted)) = row else {
            return Ok(None);
        };
        let mut fields = BTreeMap::new();
        let mut stmt = self.conn.prepare(
            "SELECT field_key, value FROM item_fields WHERE item_id = ?1 ORDER BY field_key",
        )?;
        let rows = stmt.query_map(params![id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (key, value) = row?;
            fields.insert(key, MetadataValue::Text(value));
        }

        let mut creators = Vec::new();
        let mut stmt = self.conn.prepare(
            "SELECT position, role, first_name, last_name, organization_name
             FROM item_creators WHERE item_id = ?1 ORDER BY position",
        )?;
        let rows = stmt.query_map(params![id], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<String>>(4)?,
            ))
        })?;
        for row in rows {
            let (position, role, first, last, organization) = row?;
            let name = if let Some(organization) = organization {
                CreatorName::Organization { name: organization }
            } else {
                CreatorName::Person { first: first.unwrap_or_default(), last: last.unwrap_or_default() }
            };
            creators.push(studium_core::Creator {
                name,
                role: CreatorRole::parse(&role).map_err(|_| StoreError::InvalidEnum(role.clone()))?,
                order: position as u32,
            });
        }

        let mut tags = BTreeSet::new();
        let mut stmt = self.conn.prepare("SELECT tag_name FROM item_tags WHERE item_id = ?1 ORDER BY tag_name")?;
        let rows = stmt.query_map(params![id], |row| row.get::<_, String>(0))?;
        for row in rows {
            tags.insert(row?);
        }

        Ok(Some(Item {
            id: item_id,
            library_id: LibraryId::parse(&library_id)?,
            kind: ItemKind::parse(&kind).map_err(|_| StoreError::InvalidEnum(kind.clone()))?,
            fields,
            creators,
            tags,
            created_at,
            modified_at,
            deleted: deleted != 0,
        }))
    }

    pub fn search(&self, text: &str, limit: u32) -> Result<Vec<Item>> {
        let query = fts_query(text);
        if query.is_empty() {
            return self.list_items(limit);
        }
        let mut stmt = self.conn.prepare(
            "SELECT item_id FROM item_search WHERE item_search MATCH ?1 ORDER BY rank LIMIT ?2",
        )?;
        let ids = stmt.query_map(params![query, limit], |row| row.get::<_, String>(0))?;
        let mut items = Vec::new();
        for id in ids {
            let id = id?;
            if let Ok(parsed) = ItemId::parse(&id) {
                if let Some(item) = self.item(parsed)? {
                    items.push(item);
                }
            }
        }
        Ok(items)
    }

    pub fn list_items(&self, limit: u32) -> Result<Vec<Item>> {
        let mut stmt = self.conn.prepare(
            "SELECT id FROM items WHERE deleted = 0 ORDER BY modified_at DESC LIMIT ?1",
        )?;
        let ids = stmt.query_map(params![limit], |row| row.get::<_, String>(0))?;
        let mut items = Vec::new();
        for id in ids {
            let id = id?;
            if let Some(item) = self.item(ItemId::parse(&id)?)? {
                items.push(item);
            }
        }
        Ok(items)
    }

    pub fn create_collection(&self, library_id: LibraryId, name: &str, parent: Option<CollectionId>) -> Result<CollectionId> {
        let id = CollectionId::new();
        self.conn.execute(
            "INSERT INTO collections (id, library_id, parent_id, name) VALUES (?1, ?2, ?3, ?4)",
            params![id.to_string(), library_id.to_string(), parent.map(|p| p.to_string()), name],
        )?;
        Ok(id)
    }

    pub fn add_item_to_collection(&self, collection_id: CollectionId, item_id: ItemId) -> Result<()> {
        self.conn.execute(
            "INSERT INTO collection_items (collection_id, item_id) VALUES (?1, ?2)
             ON CONFLICT(collection_id, item_id) DO NOTHING",
            params![collection_id.to_string(), item_id.to_string()],
        )?;
        Ok(())
    }

    pub fn add_attachment(&self, attachment: &Attachment) -> Result<()> {
        self.conn.execute(
            "INSERT INTO attachments (id, item_id, parent_item_id, link_mode, content_type, path, content_hash, title)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET
               parent_item_id = excluded.parent_item_id,
               link_mode = excluded.link_mode,
               content_type = excluded.content_type,
               path = excluded.path,
               content_hash = excluded.content_hash,
               title = excluded.title",
            params![
                attachment.id.to_string(),
                attachment.item_id.to_string(),
                attachment.parent_item_id.map(|id| id.to_string()),
                attachment_link_mode_name(attachment.link_mode),
                attachment.content_type,
                attachment.path,
                attachment.content_hash,
                attachment.title,
            ],
        )?;
        Ok(())
    }

    pub fn attachment_by_hash(&self, content_hash: &str) -> Result<Option<Attachment>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, item_id, parent_item_id, link_mode, content_type, path, content_hash, title
             FROM attachments WHERE content_hash = ?1 LIMIT 1",
        )?;
        let mut rows = stmt.query_map(params![content_hash], attachment_from_row)?;
        match rows.next() {
            Some(row) => Ok(Some(row?)),
            None => Ok(None),
        }
    }

    pub fn attachments_for_item(&self, item_id: ItemId) -> Result<Vec<Attachment>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, item_id, parent_item_id, link_mode, content_type, path, content_hash, title
             FROM attachments WHERE item_id = ?1 OR parent_item_id = ?1 ORDER BY title",
        )?;
        let rows = stmt.query_map(params![item_id.to_string()], attachment_from_row)?;
        let mut attachments = Vec::new();
        for row in rows {
            attachments.push(row?);
        }
        Ok(attachments)
    }

    pub fn add_graph_edge(&self, edge: &GraphEdge) -> Result<()> {
        edge.validate()?;
        self.conn.execute(
            "INSERT INTO graph_edges (source_item_id, target_item_id, kind, provenance, confidence, evidence)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(source_item_id, target_item_id, kind, provenance) DO UPDATE SET
               confidence = excluded.confidence,
               evidence = excluded.evidence",
            params![
                edge.source.to_string(),
                edge.target.to_string(),
                relationship_kind_name(edge.kind),
                provenance_name(edge.provenance),
                edge.confidence,
                edge.evidence,
            ],
        )?;
        Ok(())
    }

    pub fn graph_edges(&self, item_id: ItemId) -> Result<Vec<GraphEdge>> {
        let mut stmt = self.conn.prepare(
            "SELECT source_item_id, target_item_id, kind, provenance, confidence, evidence
             FROM graph_edges WHERE source_item_id = ?1 OR target_item_id = ?1",
        )?;
        let rows = stmt.query_map(params![item_id.to_string()], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, f32>(4)?,
                row.get::<_, Option<String>>(5)?,
            ))
        })?;
        let mut edges = Vec::new();
        for row in rows {
            let (source, target, kind, provenance, confidence, evidence) = row?;
            edges.push(GraphEdge {
                source: ItemId::parse(&source)?,
                target: ItemId::parse(&target)?,
                kind: parse_relationship_kind(&kind).ok_or_else(|| StoreError::InvalidEnum(kind.clone()))?,
                provenance: parse_provenance(&provenance).ok_or_else(|| StoreError::InvalidEnum(provenance.clone()))?,
                confidence,
                evidence,
            });
        }
        Ok(edges)
    }
}

fn attachment_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Attachment> {
    let id = row.get::<_, String>(0)?;
    let item_id = row.get::<_, String>(1)?;
    let parent_item_id = row.get::<_, Option<String>>(2)?;
    let link_mode = row.get::<_, String>(3)?;
    Ok(Attachment {
        id: AttachmentId::parse(&id).map_err(|_| rusqlite::Error::InvalidQuery)?,
        item_id: ItemId::parse(&item_id).map_err(|_| rusqlite::Error::InvalidQuery)?,
        parent_item_id: parent_item_id
            .and_then(|id| ItemId::parse(&id).ok()),
        link_mode: parse_attachment_link_mode(&link_mode).ok_or(rusqlite::Error::InvalidQuery)?,
        content_type: row.get(4)?,
        path: row.get(5)?,
        content_hash: row.get(6)?,
        title: row.get(7)?,
    })
}

fn attachment_link_mode_name(value: AttachmentLinkMode) -> &'static str {
    match value {
        AttachmentLinkMode::ImportedFile => "importedFile",
        AttachmentLinkMode::LinkedFile => "linkedFile",
        AttachmentLinkMode::EmbeddedImage => "embeddedImage",
        AttachmentLinkMode::UrlSnapshot => "urlSnapshot",
    }
}

fn parse_attachment_link_mode(value: &str) -> Option<AttachmentLinkMode> {
    Some(match value {
        "importedFile" => AttachmentLinkMode::ImportedFile,
        "linkedFile" => AttachmentLinkMode::LinkedFile,
        "embeddedImage" => AttachmentLinkMode::EmbeddedImage,
        "urlSnapshot" => AttachmentLinkMode::UrlSnapshot,
        _ => return None,
    })
}

fn fts_query(text: &str) -> String {
    text.split_whitespace()
        .filter(|word| !word.is_empty())
        .map(|word| format!("\"{}\"", word.replace('"', "\"\"")))
        .collect::<Vec<_>>()
        .join(" AND ")
}

fn relationship_kind_name(kind: RelationshipKind) -> &'static str {
    match kind {
        RelationshipKind::Cites => "cites",
        RelationshipKind::CitedBy => "citedBy",
        RelationshipKind::References => "references",
        RelationshipKind::ReferencedBy => "referencedBy",
        RelationshipKind::AuthoredBy => "authoredBy",
        RelationshipKind::RelatedAuthor => "relatedAuthor",
        RelationshipKind::Topic => "topic",
        RelationshipKind::NoteLink => "noteLink",
        RelationshipKind::EvidenceFor => "evidenceFor",
        RelationshipKind::EvidenceAgainst => "evidenceAgainst",
        RelationshipKind::UserRelated => "userRelated",
        RelationshipKind::ExternalMatch => "externalMatch",
    }
}

fn parse_relationship_kind(value: &str) -> Option<RelationshipKind> {
    Some(match value {
        "cites" => RelationshipKind::Cites,
        "citedBy" => RelationshipKind::CitedBy,
        "references" => RelationshipKind::References,
        "referencedBy" => RelationshipKind::ReferencedBy,
        "authoredBy" => RelationshipKind::AuthoredBy,
        "relatedAuthor" => RelationshipKind::RelatedAuthor,
        "topic" => RelationshipKind::Topic,
        "noteLink" => RelationshipKind::NoteLink,
        "evidenceFor" => RelationshipKind::EvidenceFor,
        "evidenceAgainst" => RelationshipKind::EvidenceAgainst,
        "userRelated" => RelationshipKind::UserRelated,
        "externalMatch" => RelationshipKind::ExternalMatch,
        _ => return None,
    })
}

fn provenance_name(value: Provenance) -> &'static str {
    match value {
        Provenance::User => "user",
        Provenance::ImportedMetadata => "importedMetadata",
        Provenance::PdfExtraction => "pdfExtraction",
        Provenance::OpenAlex => "openAlex",
        Provenance::Inferred => "inferred",
        Provenance::ExternalRecord => "externalRecord",
    }
}

fn parse_provenance(value: &str) -> Option<Provenance> {
    Some(match value {
        "user" => Provenance::User,
        "importedMetadata" => Provenance::ImportedMetadata,
        "pdfExtraction" => Provenance::PdfExtraction,
        "openAlex" => Provenance::OpenAlex,
        "inferred" => Provenance::Inferred,
        "externalRecord" => Provenance::ExternalRecord,
        _ => return None,
    })
}

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS schema_migrations (
    version INTEGER PRIMARY KEY,
    applied_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS libraries (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('user', 'group', 'feed'))
);

CREATE TABLE IF NOT EXISTS items (
    id TEXT PRIMARY KEY,
    library_id TEXT NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    created_at TEXT NOT NULL,
    modified_at TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0, 1))
);
CREATE INDEX IF NOT EXISTS items_library_modified ON items(library_id, modified_at DESC);
CREATE INDEX IF NOT EXISTS items_kind ON items(kind);

CREATE TABLE IF NOT EXISTS item_fields (
    item_id TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    field_key TEXT NOT NULL,
    value TEXT NOT NULL,
    value_normalized TEXT NOT NULL,
    PRIMARY KEY (item_id, field_key)
);
CREATE INDEX IF NOT EXISTS item_fields_lookup ON item_fields(field_key, value_normalized);

CREATE TABLE IF NOT EXISTS item_creators (
    item_id TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    role TEXT NOT NULL,
    first_name TEXT,
    last_name TEXT,
    organization_name TEXT,
    PRIMARY KEY (item_id, position),
    CHECK (organization_name IS NOT NULL OR first_name IS NOT NULL OR last_name IS NOT NULL)
);
CREATE INDEX IF NOT EXISTS item_creators_name ON item_creators(last_name, first_name);

CREATE TABLE IF NOT EXISTS tags (
    name TEXT PRIMARY KEY,
    name_normalized TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS tags_normalized ON tags(name_normalized);

CREATE TABLE IF NOT EXISTS item_tags (
    item_id TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    tag_name TEXT NOT NULL REFERENCES tags(name) ON DELETE CASCADE,
    type INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (item_id, tag_name)
);
CREATE INDEX IF NOT EXISTS item_tags_tag ON item_tags(tag_name);

CREATE TABLE IF NOT EXISTS collections (
    id TEXT PRIMARY KEY,
    library_id TEXT NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
    parent_id TEXT REFERENCES collections(id) ON DELETE CASCADE,
    name TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS collections_parent ON collections(parent_id);

CREATE TABLE IF NOT EXISTS collection_items (
    collection_id TEXT NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
    item_id TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    position INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (collection_id, item_id)
);
CREATE INDEX IF NOT EXISTS collection_items_item ON collection_items(item_id);

CREATE TABLE IF NOT EXISTS attachments (
    id TEXT PRIMARY KEY,
    item_id TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    parent_item_id TEXT REFERENCES items(id) ON DELETE CASCADE,
    link_mode TEXT NOT NULL,
    content_type TEXT NOT NULL,
    path TEXT NOT NULL,
    content_hash TEXT,
    title TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS attachments_parent ON attachments(parent_item_id);
CREATE INDEX IF NOT EXISTS attachments_hash ON attachments(content_hash);

CREATE TABLE IF NOT EXISTS notes (
    id TEXT PRIMARY KEY,
    item_id TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    parent_item_id TEXT REFERENCES items(id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    html TEXT NOT NULL,
    plain_text TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS notes_parent ON notes(parent_item_id);

CREATE TABLE IF NOT EXISTS annotations (
    item_id TEXT PRIMARY KEY REFERENCES items(id) ON DELETE CASCADE,
    attachment_item_id TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    page_label TEXT NOT NULL,
    sort_index TEXT NOT NULL,
    position_json TEXT NOT NULL,
    text TEXT,
    comment TEXT,
    color TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS annotations_attachment ON annotations(attachment_item_id);

CREATE TABLE IF NOT EXISTS graph_edges (
    source_item_id TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    target_item_id TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    provenance TEXT NOT NULL,
    confidence REAL NOT NULL CHECK (confidence >= 0.0 AND confidence <= 1.0),
    evidence TEXT,
    PRIMARY KEY (source_item_id, target_item_id, kind, provenance),
    CHECK (source_item_id != target_item_id)
);
CREATE INDEX IF NOT EXISTS graph_edges_target ON graph_edges(target_item_id);
CREATE INDEX IF NOT EXISTS graph_edges_kind ON graph_edges(kind);

CREATE TABLE IF NOT EXISTS workspaces (
    id TEXT PRIMARY KEY,
    library_id TEXT NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    model_json TEXT NOT NULL
);

CREATE VIRTUAL TABLE IF NOT EXISTS item_search USING fts5(
    item_id UNINDEXED,
    title,
    creators,
    tags,
    body,
    tokenize = 'unicode61 remove_diacritics 2'
);

INSERT OR IGNORE INTO schema_migrations (version) VALUES (1);
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use studium_core::Creator;

    #[test]
    fn item_round_trips_through_sqlite() {
        let mut store = Store::in_memory().unwrap();
        let library = store.ensure_library("Test").unwrap();
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Memory safety in practice").unwrap();
        item.set_field("abstractNote", "A test abstract").unwrap();
        item.creators.push(Creator::person("Ada", "Lovelace", 0));
        item.add_tag("systems").unwrap();
        store.upsert_item(&item).unwrap();

        let loaded = store.item(item.id).unwrap().unwrap();
        assert_eq!(loaded.title(), "Memory safety in practice");
        assert_eq!(loaded.creators[0].name.display(), "Lovelace, Ada");
        assert!(loaded.tags.contains("systems"));
    }

    #[test]
    fn search_finds_indexed_text() {
        let mut store = Store::in_memory().unwrap();
        let library = store.ensure_library("Test").unwrap();
        let mut item = Item::new(library, ItemKind::Report);
        item.set_field("title", "Rust correctness").unwrap();
        item.set_field("abstractNote", "Memory safety and concurrent systems").unwrap();
        store.upsert_item(&item).unwrap();

        let results = store.search("memory concurrent", 10).unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].id, item.id);
    }

    #[test]
    fn graph_edge_round_trips() {
        let mut store = Store::in_memory().unwrap();
        let library = store.ensure_library("Test").unwrap();
        let a = Item::new(library, ItemKind::JournalArticle);
        let b = Item::new(library, ItemKind::JournalArticle);
        store.upsert_item(&a).unwrap();
        store.upsert_item(&b).unwrap();
        let edge = GraphEdge {
            source: a.id,
            target: b.id,
            kind: RelationshipKind::Cites,
            provenance: Provenance::User,
            confidence: 1.0,
            evidence: None,
        };
        store.add_graph_edge(&edge).unwrap();
        assert_eq!(store.graph_edges(a.id).unwrap().len(), 1);
        assert_eq!(store.graph_edges(b.id).unwrap().len(), 1);
    }
}
