#![forbid(unsafe_code)]

use rusqlite::{Connection, OptionalExtension, params};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use studium_core::{
    Annotation, AnnotationKind, Attachment, AttachmentId, AttachmentLinkMode, ChildItemKind,
    ChildItemLink, Collection, CollectionId, CreatorName, CreatorRole, ExternalWork, GraphEdge,
    Item, ItemId, ItemKind, LibraryCommand, LibraryEvent, LibraryId, MetadataValue, Note,
    Provenance, ReaderViewState, RelationshipKind, SavedSearch, SavedSearchId, Workspace,
    normalize_text,
};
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
    #[error("item `{0}` does not exist")]
    MissingItem(String),
    #[error("collection `{0}` does not exist")]
    MissingCollection(String),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
}

pub struct Store {
    conn: Connection,
    db_path: Option<std::path::PathBuf>,
}

/// Default on-disk location of the library database. The desktop app and the
/// CLI both resolve it here so they always open the same library. Windows
/// desktop sessions do not set `HOME`, so the library lives under
/// `%LOCALAPPDATA%\studium` there; everywhere else under
/// `$HOME/.local/share/studium`.
pub fn default_db_path() -> std::path::PathBuf {
    #[cfg(windows)]
    {
        if let Some(root) = std::env::var_os("LOCALAPPDATA")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(std::path::PathBuf::from)
        {
            return root.join("studium").join("studium.db");
        }
    }
    std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join(".local/share/studium/studium.db")
}

fn attachments_merge_compatible(primary: &Attachment, duplicate: &Attachment) -> bool {
    if primary.link_mode != duplicate.link_mode || primary.content_type != duplicate.content_type {
        return false;
    }
    let matching_hash = match (&primary.content_hash, &duplicate.content_hash) {
        (Some(primary_hash), Some(duplicate_hash)) => {
            !primary_hash.is_empty() && primary_hash == duplicate_hash
        }
        _ => false,
    };
    if matching_hash {
        return true;
    }
    let web_path = primary.path.starts_with("http://") || primary.path.starts_with("https://");
    web_path
        && primary.path == duplicate.path
        && primary.title == duplicate.title
        && !primary.path.is_empty()
}

impl Store {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let db_path = path.as_ref().to_path_buf();
        let conn = Connection::open(&db_path)?;
        let store = Self {
            conn,
            db_path: Some(db_path),
        };
        store.migrate()?;
        Ok(store)
    }

    pub fn in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        let store = Self {
            conn,
            db_path: None,
        };
        store.migrate()?;
        Ok(store)
    }

    /// Directory where attachment payloads downloaded through sync are stored.
    pub fn files_dir(&self) -> std::path::PathBuf {
        match &self.db_path {
            Some(path) => path
                .parent()
                .map(|parent| parent.join("synced-files"))
                .unwrap_or_else(|| std::path::PathBuf::from("synced-files")),
            None => std::env::temp_dir().join("studium-synced-files"),
        }
    }

    /// Remove files inside the managed synced-files directory that no attachment row
    /// references anymore. Files outside the managed directory are never touched.
    pub fn gc_orphaned_files(&self) -> Result<usize> {
        let dir = self.files_dir();
        if !dir.is_dir() {
            return Ok(0);
        }
        let mut referenced = std::collections::BTreeSet::new();
        let mut stmt = self.conn.prepare("SELECT path FROM attachments")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        for row in rows {
            let path = std::path::PathBuf::from(row?);
            referenced.insert(path.to_string_lossy().into_owned());
            if let Ok(canonical) = std::fs::canonicalize(&path) {
                referenced.insert(canonical.to_string_lossy().into_owned());
            }
        }
        let mut removed = 0usize;
        let entries = std::fs::read_dir(&dir)
            .map_err(|error| studium_core::Error::invalid("files", error.to_string()))?;
        for entry in entries {
            let entry =
                entry.map_err(|error| studium_core::Error::invalid("files", error.to_string()))?;
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let as_string = path.to_string_lossy().into_owned();
            let canonical = std::fs::canonicalize(&path)
                .map(|value| value.to_string_lossy().into_owned())
                .unwrap_or_default();
            if referenced.contains(&as_string) || referenced.contains(&canonical) {
                continue;
            }
            std::fs::remove_file(&path)
                .map_err(|error| studium_core::Error::invalid("files", error.to_string()))?;
            removed += 1;
        }
        Ok(removed)
    }

    fn migrate(&self) -> Result<()> {
        self.conn.pragma_update(None, "foreign_keys", "ON")?;
        self.conn.pragma_update(None, "journal_mode", "WAL")?;
        self.conn.pragma_update(None, "synchronous", "NORMAL")?;
        self.conn.execute_batch(SCHEMA)?;
        // Backfill the FTS rowid map once for databases created before it existed.
        let needs_backfill: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM item_search) AND NOT EXISTS(SELECT 1 FROM item_search_rows)",
            [],
            |row| row.get::<_, i64>(0).map(|v| v != 0),
        )?;
        if needs_backfill {
            self.conn.execute(
                "INSERT OR REPLACE INTO item_search_rows (item_id, row_id) SELECT item_id, rowid FROM item_search",
                [],
            )?;
        }
        self.ensure_column(
            "external_works",
            "topics_json",
            "ALTER TABLE external_works ADD COLUMN topics_json TEXT NOT NULL DEFAULT '[]'",
        )?;
        self.ensure_column(
            "feed_entries",
            "categories",
            "ALTER TABLE feed_entries ADD COLUMN categories TEXT NOT NULL DEFAULT ''",
        )?;
        self.ensure_column(
            "attachment_view_states",
            "fit_mode",
            "ALTER TABLE attachment_view_states ADD COLUMN fit_mode INTEGER",
        )?;
        self.ensure_column(
            "feed_entries",
            "authors",
            "ALTER TABLE feed_entries ADD COLUMN authors TEXT NOT NULL DEFAULT ''",
        )?;
        self.ensure_column(
            "external_works",
            "work_type",
            "ALTER TABLE external_works ADD COLUMN work_type TEXT",
        )?;
        self.ensure_column(
            "external_works",
            "is_retracted",
            "ALTER TABLE external_works ADD COLUMN is_retracted INTEGER NOT NULL DEFAULT 0",
        )?;
        self.ensure_column(
            "attachment_view_states",
            "scroll_mode",
            "ALTER TABLE attachment_view_states ADD COLUMN scroll_mode TEXT NOT NULL DEFAULT 'continuous'",
        )?;
        self.ensure_column(
            "attachment_view_states",
            "last_ink_annotation_id",
            "ALTER TABLE attachment_view_states ADD COLUMN last_ink_annotation_id TEXT",
        )?;
        self.ensure_column(
            "attachment_view_states",
            "last_ink_epoch_ms",
            "ALTER TABLE attachment_view_states ADD COLUMN last_ink_epoch_ms INTEGER",
        )?;
        self.ensure_column(
            "items",
            "version",
            "ALTER TABLE items ADD COLUMN version INTEGER NOT NULL DEFAULT 0",
        )?;
        self.ensure_column(
            "items",
            "unsynced",
            "ALTER TABLE items ADD COLUMN unsynced INTEGER NOT NULL DEFAULT 1",
        )?;
        self.ensure_column(
            "collections",
            "version",
            "ALTER TABLE collections ADD COLUMN version INTEGER NOT NULL DEFAULT 0",
        )?;
        self.ensure_column(
            "collections",
            "unsynced",
            "ALTER TABLE collections ADD COLUMN unsynced INTEGER NOT NULL DEFAULT 1",
        )?;
        Ok(())
    }

    /// Items with local changes not yet pushed to a sync server.
    pub fn unsynced_items(&self, library_id: LibraryId) -> Result<Vec<Item>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM items WHERE library_id = ?1 AND unsynced = 1")?;
        let rows = stmt.query_map(params![library_id.to_string()], |row| {
            row.get::<_, String>(0)
        })?;
        let mut items = Vec::new();
        for row in rows {
            if let Some(item) = self.item(ItemId::parse(&row?)?)? {
                items.push(item);
            }
        }
        Ok(items)
    }

    /// Collections with local changes not yet pushed to a sync server.
    pub fn unsynced_collections(&self, library_id: LibraryId) -> Result<Vec<Collection>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM collections WHERE library_id = ?1 AND unsynced = 1")?;
        let rows = stmt.query_map(params![library_id.to_string()], |row| {
            row.get::<_, String>(0)
        })?;
        let mut collections = Vec::new();
        for row in rows {
            let id = CollectionId::parse(&row?)?;
            if let Some(collection) = self.collection(id)? {
                collections.push(collection);
            }
        }
        Ok(collections)
    }

    /// Clear the unsynced flag and record the server-assigned version after a successful push.
    pub fn mark_objects_synced(
        &mut self,
        object_type: &str,
        versions: &[(String, u64)],
    ) -> Result<()> {
        let tx = self.conn.transaction()?;
        for (id, version) in versions {
            match object_type {
                "item" => {
                    tx.execute(
                        "UPDATE items SET unsynced = 0, version = ?1 WHERE id = ?2",
                        params![*version as i64, id],
                    )?;
                }
                "collection" => {
                    tx.execute(
                        "UPDATE collections SET unsynced = 0, version = ?1 WHERE id = ?2",
                        params![*version as i64, id],
                    )?;
                }
                _ => {}
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Record the remote side of a sync conflict for later interactive resolution.
    pub fn record_sync_conflict(
        &self,
        object_type: &str,
        object_id: &str,
        remote_json: &str,
        remote_version: u64,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO sync_conflicts (object_type, object_id, remote_json, remote_version, detected_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(object_type, object_id) DO UPDATE SET
               remote_json = excluded.remote_json,
               remote_version = excluded.remote_version,
               detected_at = excluded.detected_at",
            params![
                object_type,
                object_id,
                remote_json,
                remote_version as i64,
                studium_core::time::now_iso8601()
            ],
        )?;
        Ok(())
    }

    pub fn sync_conflicts(&self) -> Result<Vec<(String, String, String, u64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT object_type, object_id, remote_json, remote_version FROM sync_conflicts ORDER BY detected_at",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)? as u64,
            ))
        })?;
        Ok(rows.flatten().collect())
    }

    pub fn clear_sync_conflict(&self, object_type: &str, object_id: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM sync_conflicts WHERE object_type = ?1 AND object_id = ?2",
            params![object_type, object_id],
        )?;
        Ok(())
    }

    /// Record a remote deletion tombstone so local copies can be removed.
    pub fn record_sync_deletion(
        &mut self,
        object_type: &str,
        object_id: &str,
        version: u64,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO sync_deletions (object_type, object_id, deleted_at_version) VALUES (?1, ?2, ?3)
             ON CONFLICT(object_type, object_id) DO UPDATE SET deleted_at_version = excluded.deleted_at_version",
            params![object_type, object_id, version as i64],
        )?;
        Ok(())
    }

    pub fn sync_deletions_since(&self, version: u64) -> Result<Vec<(String, String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT object_type, object_id FROM sync_deletions WHERE deleted_at_version > ?1",
        )?;
        let rows = stmt.query_map(params![version as i64], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut deletions = Vec::new();
        for row in rows {
            deletions.push(row?);
        }
        Ok(deletions)
    }

    /// Upsert an item pulled from a sync server: writes the object without dirtying
    /// it and records the server-assigned version.
    pub fn upsert_item_from_sync(&mut self, item: &Item, version: u64) -> Result<()> {
        self.upsert_item(item)?;
        self.conn.execute(
            "UPDATE items SET unsynced = 0, version = ?1 WHERE id = ?2",
            params![version as i64, item.id.to_string()],
        )?;
        Ok(())
    }

    /// Upsert a collection pulled from a sync server without dirtying it.
    pub fn upsert_collection_from_sync(
        &mut self,
        collection: &Collection,
        version: u64,
    ) -> Result<()> {
        self.upsert_collection(collection)?;
        self.conn.execute(
            "UPDATE collections SET unsynced = 0, version = ?1 WHERE id = ?2",
            params![version as i64, collection.id.to_string()],
        )?;
        Ok(())
    }

    /// Server versions for a set of object ids, used to detect pull-side conflicts.
    pub fn object_versions(
        &self,
        object_type: &str,
        ids: &[String],
    ) -> Result<Vec<(String, u64, bool)>> {
        let table = match object_type {
            "item" => "items",
            "collection" => "collections",
            _ => return Ok(Vec::new()),
        };
        let mut out = Vec::new();
        for id in ids {
            let row = self
                .conn
                .query_row(
                    &format!("SELECT version, unsynced FROM {table} WHERE id = ?1"),
                    params![id],
                    |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
                )
                .optional()?;
            if let Some((version, unsynced)) = row {
                out.push((id.clone(), version as u64, unsynced != 0));
            }
        }
        Ok(()).map(|()| out)
    }

    /// Local deletions not yet pushed to the sync server.
    pub fn pending_sync_deletions(&self) -> Result<Vec<(String, String)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT object_type, object_id FROM sync_pending_deletions")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Clear pending deletions after the server acknowledges them.
    pub fn clear_pending_sync_deletions(
        &mut self,
        object_type: &str,
        ids: &[String],
    ) -> Result<()> {
        let tx = self.conn.transaction()?;
        for id in ids {
            tx.execute(
                "DELETE FROM sync_pending_deletions WHERE object_type = ?1 AND object_id = ?2",
                params![object_type, id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    fn ensure_column(&self, table: &str, column: &str, migration: &str) -> Result<()> {
        let mut stmt = self.conn.prepare(&format!("PRAGMA table_info({table})"))?;
        let columns = stmt
            .query_map([], |row| row.get::<_, String>(1))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if !columns.iter().any(|existing| existing == column) {
            self.conn.execute_batch(migration)?;
        }
        Ok(())
    }

    pub fn ensure_library(&self, name: &str) -> Result<LibraryId> {
        if let Some(id) = self
            .conn
            .query_row(
                "SELECT id FROM libraries ORDER BY rowid LIMIT 1",
                [],
                |row| row.get::<_, String>(0),
            )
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

    /// Apply the shared typed command surface used by the CLI, native UI, tests,
    /// local API, and future sync engine.
    pub fn apply(&mut self, command: LibraryCommand) -> Result<LibraryEvent> {
        match command {
            LibraryCommand::CreateItem { item } => self.upsert_item(&item),
            LibraryCommand::UpdateItemFields { item_id, fields } => {
                let Some(mut item) = self.item(item_id)? else {
                    return Err(StoreError::MissingItem(item_id.to_string()));
                };
                for (key, value) in fields {
                    item.set_field(key, value.as_text())?;
                }
                item.modified_at = studium_core::time::now_iso8601();
                self.upsert_item(&item)?;
                Ok(LibraryEvent::ItemUpdated { item_id })
            }
            LibraryCommand::UpdateItemCreators { item_id, creators } => {
                let Some(mut item) = self.item(item_id)? else {
                    return Err(StoreError::MissingItem(item_id.to_string()));
                };
                let mut creators = creators;
                for (order, creator) in creators.iter_mut().enumerate() {
                    creator.order = order as u32;
                    creator.validate()?;
                }
                item.creators = creators;
                item.modified_at = studium_core::time::now_iso8601();
                self.upsert_item(&item)?;
                Ok(LibraryEvent::ItemUpdated { item_id })
            }
            LibraryCommand::ChangeItemKind { item_id, kind } => {
                let Some(mut item) = self.item(item_id)? else {
                    return Err(StoreError::MissingItem(item_id.to_string()));
                };
                let child_kind = |kind: ItemKind| {
                    matches!(
                        kind,
                        ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
                    )
                };
                if child_kind(item.kind) || child_kind(kind) {
                    return Err(studium_core::Error::invalid(
                        "item kind",
                        "attachment, note, and annotation item kinds cannot be reassigned",
                    )
                    .into());
                }
                studium_core::migrate_fields_for_kind(&mut item, kind);
                item.kind = kind;
                item.modified_at = studium_core::time::now_iso8601();
                self.upsert_item(&item)?;
                Ok(LibraryEvent::ItemUpdated { item_id })
            }
            LibraryCommand::MergeItems {
                primary_item_id,
                duplicate_item_id,
                field_overrides,
            } => {
                self.merge_items_with_field_overrides(
                    primary_item_id,
                    duplicate_item_id,
                    field_overrides,
                )?;
                Ok(LibraryEvent::ItemsMerged {
                    primary_item_id,
                    duplicate_item_id,
                })
            }
            LibraryCommand::AddTag { item_id, tag } => {
                let Some(mut item) = self.item(item_id)? else {
                    return Err(StoreError::MissingItem(item_id.to_string()));
                };
                item.add_tag(tag)?;
                item.modified_at = studium_core::time::now_iso8601();
                self.upsert_item(&item)?;
                Ok(LibraryEvent::ItemUpdated { item_id })
            }
            LibraryCommand::RemoveTag { item_id, tag } => {
                let Some(mut item) = self.item(item_id)? else {
                    return Err(StoreError::MissingItem(item_id.to_string()));
                };
                item.tags.remove(&tag);
                item.modified_at = studium_core::time::now_iso8601();
                self.upsert_item(&item)?;
                Ok(LibraryEvent::ItemUpdated { item_id })
            }
            LibraryCommand::CreateCollection { collection } => {
                self.upsert_collection(&collection)?;
                Ok(LibraryEvent::CollectionCreated {
                    collection_id: collection.id,
                })
            }
            LibraryCommand::ReparentItem {
                item_id,
                parent_item_id,
            } => {
                let Some(item) = self.item(item_id)? else {
                    return Err(StoreError::MissingItem(item_id.to_string()));
                };
                if !matches!(item.kind, ItemKind::Attachment | ItemKind::Note) {
                    return Err(studium_core::Error::invalid(
                        "reparent",
                        "only attachment and note items can be re-parented",
                    )
                    .into());
                }
                if let Some(parent) = parent_item_id {
                    let Some(parent_item) = self.item(parent)? else {
                        return Err(StoreError::MissingItem(parent.to_string()));
                    };
                    if matches!(
                        parent_item.kind,
                        ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
                    ) {
                        return Err(studium_core::Error::invalid(
                            "reparent",
                            "child items cannot become parents",
                        )
                        .into());
                    }
                    if parent == item_id {
                        return Err(studium_core::Error::invalid(
                            "reparent",
                            "an item cannot parent itself",
                        )
                        .into());
                    }
                }
                let changed = if item.kind == ItemKind::Attachment {
                    self.conn.execute(
                        "UPDATE attachments SET parent_item_id = ?1 WHERE item_id = ?2",
                        params![parent_item_id.map(|id| id.to_string()), item_id.to_string()],
                    )?
                } else {
                    self.conn.execute(
                        "UPDATE notes SET parent_item_id = ?1 WHERE item_id = ?2",
                        params![parent_item_id.map(|id| id.to_string()), item_id.to_string()],
                    )?
                };
                if changed == 0 {
                    return Err(StoreError::MissingItem(item_id.to_string()));
                }
                let mut item = item;
                item.modified_at = studium_core::time::now_iso8601();
                self.upsert_item(&item)?;
                Ok(LibraryEvent::ItemUpdated { item_id })
            }
            LibraryCommand::MoveItemToCollection {
                item_id,
                collection_id,
            } => {
                self.add_item_to_collection(collection_id, item_id)?;
                Ok(LibraryEvent::CollectionMembershipChanged {
                    collection_id,
                    item_id,
                })
            }
            LibraryCommand::RemoveItemFromCollection {
                item_id,
                collection_id,
            } => {
                self.remove_item_from_collection(collection_id, item_id)?;
                Ok(LibraryEvent::CollectionMembershipChanged {
                    collection_id,
                    item_id,
                })
            }
            LibraryCommand::RenameCollection {
                collection_id,
                name,
            } => {
                self.rename_collection(collection_id, &name)?;
                Ok(LibraryEvent::CollectionUpdated { collection_id })
            }
            LibraryCommand::MoveCollection {
                collection_id,
                parent_id,
            } => {
                self.move_collection(collection_id, parent_id)?;
                Ok(LibraryEvent::CollectionUpdated { collection_id })
            }
            LibraryCommand::DeleteCollection {
                collection_id,
                trash_items,
            } => {
                self.delete_collection(collection_id, trash_items)?;
                Ok(LibraryEvent::CollectionDeleted { collection_id })
            }
            LibraryCommand::AddGraphEdge { edge } => {
                let event = LibraryEvent::GraphEdgeAdded {
                    source: edge.source,
                    target: edge.target,
                };
                self.add_graph_edge(&edge)?;
                Ok(event)
            }
            LibraryCommand::RemoveGraphEdge { edge } => {
                let event = LibraryEvent::GraphEdgeRemoved {
                    source: edge.source,
                    target: edge.target,
                };
                self.remove_graph_edge(&edge)?;
                Ok(event)
            }
            LibraryCommand::UpsertWorkspace { workspace } => {
                let workspace_id = workspace.id;
                self.upsert_workspace(&workspace)?;
                Ok(LibraryEvent::WorkspaceUpdated { workspace_id })
            }
            LibraryCommand::CreateAttachment {
                parent_item,
                attachment_item,
                attachment,
            } => {
                let item_id = attachment_item.id;
                let library_id = attachment_item.library_id;
                self.create_attachment(&parent_item, &attachment_item, &attachment)?;
                Ok(LibraryEvent::ItemCreated {
                    item_id,
                    library_id,
                })
            }
            LibraryCommand::CreateNote { item, note } => {
                let item_id = note.item_id;
                self.create_note(&item, &note)?;
                Ok(LibraryEvent::NoteUpdated { item_id })
            }
            LibraryCommand::UpsertNote { note } => {
                let item_id = note.item_id;
                self.upsert_note(&note)?;
                Ok(LibraryEvent::NoteUpdated { item_id })
            }
            LibraryCommand::CreateAnnotation { item, annotation } => {
                let item_id = annotation.id;
                self.create_annotation(&item, &annotation)?;
                Ok(LibraryEvent::AnnotationUpdated { item_id })
            }
            LibraryCommand::UpsertAnnotation { annotation } => {
                let item_id = annotation.id;
                self.upsert_annotation(&annotation)?;
                Ok(LibraryEvent::AnnotationUpdated { item_id })
            }
            LibraryCommand::EraseInkAnnotations { updated, deleted } => {
                self.erase_ink_annotations(&updated, &deleted)?;
                Ok(LibraryEvent::InkAnnotationsErased {
                    updated: updated.iter().map(|annotation| annotation.id).collect(),
                    deleted,
                })
            }
            LibraryCommand::DeleteAnnotation { annotation_item_id } => {
                self.delete_annotation(annotation_item_id)?;
                Ok(LibraryEvent::AnnotationDeleted {
                    item_id: annotation_item_id,
                })
            }
            LibraryCommand::UpsertSavedSearch { search } => {
                self.upsert_saved_search(&search)?;
                Ok(LibraryEvent::SavedSearchUpdated {
                    search_id: search.id,
                })
            }
            LibraryCommand::DeleteSavedSearch { search_id } => {
                self.delete_saved_search(search_id)?;
                Ok(LibraryEvent::SavedSearchDeleted { search_id })
            }
            LibraryCommand::TrashItem { item_id } => {
                let Some(mut item) = self.item(item_id)? else {
                    return Err(StoreError::MissingItem(item_id.to_string()));
                };
                item.deleted = true;
                item.modified_at = studium_core::time::now_iso8601();
                self.upsert_item(&item)?;
                Ok(LibraryEvent::ItemTrashed { item_id })
            }
            LibraryCommand::RestoreItem { item_id } => {
                let Some(mut item) = self.item(item_id)? else {
                    return Err(StoreError::MissingItem(item_id.to_string()));
                };
                item.deleted = false;
                item.modified_at = studium_core::time::now_iso8601();
                self.upsert_item(&item)?;
                Ok(LibraryEvent::ItemRestored { item_id })
            }
            LibraryCommand::DeleteItemPermanently { item_id } => {
                self.delete_item_permanently(item_id)?;
                Ok(LibraryEvent::ItemDeletedPermanently { item_id })
            }
        }
    }

    pub fn upsert_item(&mut self, item: &Item) -> Result<LibraryEvent> {
        item.validate()?;
        let tx = self.conn.transaction()?;
        Self::upsert_item_tx(&tx, item)?;
        tx.commit()?;
        Ok(LibraryEvent::ItemCreated {
            item_id: item.id,
            library_id: item.library_id,
        })
    }

    fn retarget_graph_edges_tx(
        tx: &Connection,
        from_item_id: &str,
        to_item_id: &str,
    ) -> Result<()> {
        tx.execute(
            "UPDATE OR IGNORE graph_edges SET source_item_id = ?1 WHERE source_item_id = ?2",
            params![to_item_id, from_item_id],
        )?;
        tx.execute(
            "DELETE FROM graph_edges WHERE source_item_id = ?1",
            params![from_item_id],
        )?;
        tx.execute(
            "UPDATE OR IGNORE graph_edges SET target_item_id = ?1 WHERE target_item_id = ?2",
            params![to_item_id, from_item_id],
        )?;
        tx.execute(
            "DELETE FROM graph_edges WHERE target_item_id = ?1",
            params![from_item_id],
        )?;
        tx.execute(
            "DELETE FROM graph_edges WHERE source_item_id = target_item_id",
            [],
        )?;
        Ok(())
    }

    fn upsert_item_tx(tx: &Connection, item: &Item) -> Result<()> {
        tx.execute(
            "INSERT INTO libraries (id, name, kind)
             SELECT ?1, 'My Library', 'user'
             WHERE NOT EXISTS (SELECT 1 FROM libraries WHERE id = ?1)",
            params![item.library_id.to_string()],
        )?;
        tx.execute(
            "INSERT INTO items (id, library_id, kind, created_at, modified_at, deleted, unsynced)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1)
             ON CONFLICT(id) DO UPDATE SET
               library_id = excluded.library_id,
               kind = excluded.kind,
               modified_at = excluded.modified_at,
               deleted = excluded.deleted,
               unsynced = 1",
            params![
                item.id.to_string(),
                item.library_id.to_string(),
                item.kind.as_str(),
                item.created_at,
                item.modified_at,
                item.deleted as i64,
            ],
        )?;
        tx.execute(
            "DELETE FROM item_fields WHERE item_id = ?1",
            params![item.id.to_string()],
        )?;
        for (key, value) in &item.fields {
            let text = value.as_text();
            tx.execute(
                "INSERT INTO item_fields (item_id, field_key, value, value_normalized)
                 VALUES (?1, ?2, ?3, ?4)",
                params![item.id.to_string(), key, text, normalize_text(&text)],
            )?;
        }
        tx.execute(
            "DELETE FROM item_creators WHERE item_id = ?1",
            params![item.id.to_string()],
        )?;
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
        tx.execute(
            "DELETE FROM item_tags WHERE item_id = ?1",
            params![item.id.to_string()],
        )?;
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
        Self::reindex_item_tx(tx, item)?;
        Ok(())
    }

    fn reindex_item_tx(tx: &Connection, item: &Item) -> Result<()> {
        let id = item.id.to_string();
        tx.execute(
            "DELETE FROM item_search WHERE rowid IN (SELECT row_id FROM item_search_rows WHERE item_id = ?1)",
            params![id],
        )?;
        tx.execute(
            "DELETE FROM item_search_rows WHERE item_id = ?1",
            params![id],
        )?;
        let creators = item
            .creators
            .iter()
            .map(|c| c.name.display())
            .collect::<Vec<_>>()
            .join("; ");
        let tags = item.tags.iter().cloned().collect::<Vec<_>>().join("; ");
        let body = item
            .fields
            .values()
            .map(MetadataValue::as_text)
            .collect::<Vec<_>>()
            .join("\n");
        tx.execute(
            "INSERT INTO item_search (item_id, title, creators, tags, body)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![item.id.to_string(), item.title(), creators, tags, body],
        )?;
        tx.execute(
            "INSERT OR REPLACE INTO item_search_rows (item_id, row_id) VALUES (?1, ?2)",
            params![item.id.to_string(), tx.last_insert_rowid()],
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
                CreatorName::Person {
                    first: first.unwrap_or_default(),
                    last: last.unwrap_or_default(),
                }
            };
            creators.push(studium_core::Creator {
                name,
                role: CreatorRole::parse(&role)
                    .map_err(|_| StoreError::InvalidEnum(role.clone()))?,
                order: position as u32,
            });
        }

        let mut tags = BTreeSet::new();
        let mut stmt = self
            .conn
            .prepare("SELECT tag_name FROM item_tags WHERE item_id = ?1 ORDER BY tag_name")?;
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

    /// Merge one bibliographic duplicate into the primary item, preserving the primary's
    /// populated metadata while retargeting children, memberships, graph edges, external-work
    /// links, and workspace references transactionally before moving the duplicate to trash.
    pub fn merge_items(
        &mut self,
        primary_item_id: ItemId,
        duplicate_item_id: ItemId,
    ) -> Result<()> {
        self.merge_items_with_field_overrides(primary_item_id, duplicate_item_id, BTreeMap::new())
    }

    pub fn merge_items_with_field_overrides(
        &mut self,
        primary_item_id: ItemId,
        duplicate_item_id: ItemId,
        field_overrides: BTreeMap<String, MetadataValue>,
    ) -> Result<()> {
        if primary_item_id == duplicate_item_id {
            return Err(studium_core::Error::invalid(
                "duplicate item",
                "an item cannot be merged into itself",
            )
            .into());
        }
        let Some(mut primary) = self.item(primary_item_id)? else {
            return Err(StoreError::MissingItem(primary_item_id.to_string()));
        };
        let Some(mut duplicate) = self.item(duplicate_item_id)? else {
            return Err(StoreError::MissingItem(duplicate_item_id.to_string()));
        };
        for item in [&primary, &duplicate] {
            if item.deleted {
                return Err(studium_core::Error::invalid(
                    "item",
                    "trashed items must be restored before merging",
                )
                .into());
            }
            if matches!(
                item.kind,
                ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
            ) {
                return Err(studium_core::Error::invalid(
                    "item",
                    "attachment, note, and annotation backing items cannot merge directly",
                )
                .into());
            }
        }
        if primary.library_id != duplicate.library_id || primary.kind != duplicate.kind {
            return Err(studium_core::Error::invalid(
                "item",
                "only same-kind items in the same library can merge",
            )
            .into());
        }
        for (key, value) in &duplicate.fields {
            if field_overrides.contains_key(key) {
                continue;
            }
            let missing = primary
                .fields
                .get(key)
                .map(|current| current.as_text().trim().is_empty())
                .unwrap_or(true);
            if missing {
                primary.fields.insert(key.clone(), value.clone());
            }
        }
        for (key, value) in field_overrides {
            if value.as_text().trim().is_empty() {
                primary.fields.remove(&key);
            } else {
                primary.fields.insert(key, value);
            }
        }
        let mut existing_creators = primary
            .creators
            .iter()
            .map(|creator| {
                format!(
                    "{}|{}",
                    creator.role.as_str(),
                    creator.name.display().to_lowercase()
                )
            })
            .collect::<BTreeSet<_>>();
        for creator in &duplicate.creators {
            let key = format!(
                "{}|{}",
                creator.role.as_str(),
                creator.name.display().to_lowercase()
            );
            if existing_creators.insert(key) {
                primary.creators.push(creator.clone());
            }
        }
        for (order, creator) in primary.creators.iter_mut().enumerate() {
            creator.order = order as u32;
        }
        primary.tags.extend(duplicate.tags.iter().cloned());
        if duplicate.created_at < primary.created_at {
            primary.created_at = duplicate.created_at.clone();
        }
        primary.modified_at = studium_core::time::now_iso8601();
        duplicate.deleted = true;
        duplicate.modified_at = primary.modified_at.clone();

        let mut workspaces = self.workspaces(primary.library_id)?;
        for workspace in &mut workspaces {
            for entry in &mut workspace.reading_queue {
                if entry.item_id == duplicate_item_id {
                    entry.item_id = primary_item_id;
                }
            }
            let mut seen_queue = BTreeSet::new();
            workspace
                .reading_queue
                .retain(|entry| seen_queue.insert(entry.item_id));
            for card in &mut workspace.evidence_board {
                if card.source_kind == studium_core::EvidenceSourceKind::Item
                    && card.source_item_id == duplicate_item_id
                {
                    card.source_item_id = primary_item_id;
                }
            }
        }

        let primary_attachments = self.attachments_for_item(primary_item_id)?;
        let duplicate_attachments = self.attachments_for_item(duplicate_item_id)?;
        let mut used_primary_attachments = BTreeSet::new();
        let mut attachment_merges = Vec::new();
        for duplicate_attachment in duplicate_attachments {
            let Some(duplicate_backing) = self.item(duplicate_attachment.item_id)? else {
                continue;
            };
            if duplicate_backing.deleted {
                continue;
            }
            let duplicate_has_annotations = !self
                .annotations_for_attachment(duplicate_attachment.item_id)?
                .is_empty();
            let mut matched_primary = None;
            for primary_attachment in &primary_attachments {
                if used_primary_attachments.contains(&primary_attachment.item_id) {
                    continue;
                }
                let Some(primary_backing) = self.item(primary_attachment.item_id)? else {
                    continue;
                };
                if primary_backing.deleted
                    || !attachments_merge_compatible(primary_attachment, &duplicate_attachment)
                {
                    continue;
                }
                let primary_has_annotations = !self
                    .annotations_for_attachment(primary_attachment.item_id)?
                    .is_empty();
                if duplicate_has_annotations && primary_has_annotations {
                    continue;
                }
                matched_primary = Some(primary_attachment.clone());
                break;
            }
            if let Some(primary_attachment) = matched_primary {
                used_primary_attachments.insert(primary_attachment.item_id);
                attachment_merges.push((
                    duplicate_attachment,
                    primary_attachment,
                    duplicate_backing,
                ));
            }
        }

        let primary_id = primary_item_id.to_string();
        let duplicate_id = duplicate_item_id.to_string();
        let tx = self.conn.transaction()?;
        Self::upsert_item_tx(&tx, &primary)?;
        tx.execute(
            "UPDATE attachments SET parent_item_id = ?1 WHERE parent_item_id = ?2",
            params![primary_id, duplicate_id],
        )?;
        tx.execute(
            "UPDATE notes SET parent_item_id = ?1 WHERE parent_item_id = ?2",
            params![primary_id, duplicate_id],
        )?;
        tx.execute(
            "INSERT OR IGNORE INTO collection_items (collection_id, item_id, position)
             SELECT collection_id, ?1, position FROM collection_items WHERE item_id = ?2",
            params![primary_id, duplicate_id],
        )?;
        tx.execute(
            "INSERT OR IGNORE INTO item_external_works (item_id, external_work_id)
             SELECT ?1, external_work_id FROM item_external_works WHERE item_id = ?2",
            params![primary_id, duplicate_id],
        )?;
        Self::retarget_graph_edges_tx(&tx, &duplicate_id, &primary_id)?;
        for (duplicate_attachment, primary_attachment, mut backing_item) in attachment_merges {
            let duplicate_attachment_id = duplicate_attachment.item_id.to_string();
            let primary_attachment_id = primary_attachment.item_id.to_string();
            tx.execute(
                "UPDATE annotations SET attachment_item_id = ?1 WHERE attachment_item_id = ?2",
                params![primary_attachment_id, duplicate_attachment_id],
            )?;
            tx.execute(
                "UPDATE notes SET parent_item_id = ?1 WHERE parent_item_id = ?2",
                params![primary_attachment_id, duplicate_attachment_id],
            )?;
            tx.execute(
                "INSERT OR IGNORE INTO attachment_view_states (attachment_item_id, page, zoom, scroll_mode)
                 SELECT ?1, page, zoom, scroll_mode FROM attachment_view_states WHERE attachment_item_id = ?2",
                params![primary_attachment_id, duplicate_attachment_id],
            )?;
            tx.execute(
                "DELETE FROM attachment_view_states WHERE attachment_item_id = ?1",
                params![duplicate_attachment_id],
            )?;
            Self::retarget_graph_edges_tx(&tx, &duplicate_attachment_id, &primary_attachment_id)?;
            backing_item.deleted = true;
            backing_item.modified_at = primary.modified_at.clone();
            Self::upsert_item_tx(&tx, &backing_item)?;
        }
        for workspace in &workspaces {
            tx.execute(
                "UPDATE workspaces SET model_json = ?1, name = ?2 WHERE id = ?3",
                params![
                    serde_json::to_string(workspace)?,
                    workspace.name,
                    workspace.id.to_string()
                ],
            )?;
        }
        Self::upsert_item_tx(&tx, &duplicate)?;
        tx.commit()?;
        Ok(())
    }

    /// Permanently delete a trashed item and every backing child item reachable through
    /// attachment, note and annotation parentage. Attachment files are intentionally left in
    /// place because imported paths may refer to user-owned source documents rather than
    /// library-managed storage copies.
    pub fn delete_item_permanently(&mut self, item_id: ItemId) -> Result<()> {
        self.purge_item(item_id, true)
    }

    /// Permanently delete an item as the application of a remote sync deletion:
    /// no local tombstone is recorded because the server already knows.
    pub fn delete_item_permanently_from_sync(&mut self, item_id: ItemId) -> Result<()> {
        self.purge_item(item_id, false)
    }

    fn purge_item(&mut self, item_id: ItemId, record_tombstone: bool) -> Result<()> {
        let Some(item) = self.item(item_id)? else {
            return Err(studium_core::Error::invalid("item", "item does not exist").into());
        };
        if !item.deleted {
            return Err(studium_core::Error::invalid(
                "item",
                "only trashed items can be deleted permanently",
            )
            .into());
        }
        let mut descendants = vec![item_id];
        let mut index = 0;
        while index < descendants.len() {
            let current = descendants[index];
            index += 1;
            let mut stmt = self.conn.prepare(
                "SELECT item_id FROM attachments WHERE parent_item_id = ?1
                 UNION
                 SELECT item_id FROM notes WHERE parent_item_id = ?1
                 UNION
                 SELECT item_id FROM annotations WHERE attachment_item_id = ?1",
            )?;
            let rows =
                stmt.query_map(params![current.to_string()], |row| row.get::<_, String>(0))?;
            for row in rows {
                let child = ItemId::parse(&row?)?;
                if !descendants.contains(&child) {
                    descendants.push(child);
                }
            }
        }
        let tx = self.conn.transaction()?;
        if record_tombstone {
            tx.execute(
                "INSERT OR IGNORE INTO sync_pending_deletions (object_type, object_id) VALUES ('item', ?1)",
                params![item_id.to_string()],
            )?;
        }
        for id in &descendants {
            tx.execute(
                "DELETE FROM item_search WHERE rowid IN (SELECT row_id FROM item_search_rows WHERE item_id = ?1)",
                params![id.to_string()],
            )?;
            tx.execute("DELETE FROM items WHERE id = ?1", params![id.to_string()])?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn search(&self, text: &str, limit: u32) -> Result<Vec<Item>> {
        let query = fts_query(text);
        if query.is_empty() {
            return self.list_items(limit);
        }
        let mut stmt = self.conn.prepare(
            "SELECT item_search.item_id FROM item_search
             JOIN items ON items.id = item_search.item_id
             WHERE item_search MATCH ?1 AND items.deleted = 0
             ORDER BY rank LIMIT ?2",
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

    pub fn advanced_search(
        &self,
        query: &studium_core::AdvancedSearchQuery,
        limit: u32,
    ) -> Result<Vec<Item>> {
        query.validate()?;
        if query.clauses.len() == 1 {
            let clause = &query.clauses[0];
            if clause.field == studium_core::SearchField::Any
                && clause.operator == studium_core::SearchOperator::Contains
            {
                return self.search(&clause.value, limit);
            }
        }
        let mut items = self
            .list_items(limit.max(100_000))?
            .into_iter()
            .filter(|item| query.matches(item))
            .take(limit as usize)
            .collect::<Vec<_>>();
        items.truncate(limit as usize);
        Ok(items)
    }

    pub fn upsert_saved_search(&self, search: &SavedSearch) -> Result<()> {
        search.validate()?;
        self.conn.execute(
            "INSERT INTO libraries (id, name, kind)
             SELECT ?1, 'My Library', 'user'
             WHERE NOT EXISTS (SELECT 1 FROM libraries WHERE id = ?1)",
            params![search.library_id.to_string()],
        )?;
        self.conn.execute(
            "INSERT INTO saved_searches (id, library_id, name, query_json) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET
               library_id = excluded.library_id,
               name = excluded.name,
               query_json = excluded.query_json",
            params![
                search.id.to_string(),
                search.library_id.to_string(),
                search.name,
                serde_json::to_string(&search.query)?,
            ],
        )?;
        Ok(())
    }

    pub fn delete_saved_search(&self, search_id: SavedSearchId) -> Result<()> {
        self.conn.execute(
            "DELETE FROM saved_searches WHERE id = ?1",
            params![search_id.to_string()],
        )?;
        Ok(())
    }

    pub fn saved_search(&self, search_id: SavedSearchId) -> Result<Option<SavedSearch>> {
        self.conn
            .query_row(
                "SELECT id, library_id, name, query_json FROM saved_searches WHERE id = ?1",
                params![search_id.to_string()],
                saved_search_from_row,
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn saved_searches(&self, library_id: LibraryId) -> Result<Vec<SavedSearch>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, library_id, name, query_json FROM saved_searches
             WHERE library_id = ?1 ORDER BY name COLLATE NOCASE",
        )?;
        let rows = stmt.query_map(params![library_id.to_string()], saved_search_from_row)?;
        let mut searches = Vec::new();
        for row in rows {
            searches.push(row?);
        }
        Ok(searches)
    }

    pub fn list_trash_items(&self, limit: u32) -> Result<Vec<Item>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM items WHERE deleted = 1 ORDER BY modified_at DESC LIMIT ?1")?;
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

    pub fn list_items(&self, limit: u32) -> Result<Vec<Item>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM items WHERE deleted = 0 ORDER BY modified_at DESC LIMIT ?1")?;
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

    /// Re-parent a collection, rejecting moves into itself or its own descendants.
    pub fn move_collection(
        &mut self,
        collection_id: CollectionId,
        parent_id: Option<CollectionId>,
    ) -> Result<()> {
        if parent_id == Some(collection_id) {
            return Err(studium_core::Error::invalid(
                "collection",
                "cannot nest a collection in itself",
            )
            .into());
        }
        if let Some(target) = parent_id {
            let mut ancestor = Some(target);
            while let Some(current) = ancestor {
                if current == collection_id {
                    return Err(studium_core::Error::invalid(
                        "collection",
                        "cannot nest a collection in its own descendant",
                    )
                    .into());
                }
                ancestor = self
                    .conn
                    .query_row(
                        "SELECT parent_id FROM collections WHERE id = ?1",
                        params![current.to_string()],
                        |row| row.get::<_, Option<String>>(0),
                    )
                    .optional()?
                    .flatten()
                    .and_then(|parent| CollectionId::parse(&parent).ok());
            }
        }
        let changed = self.conn.execute(
            "UPDATE collections SET parent_id = ?1, unsynced = 1 WHERE id = ?2",
            params![
                parent_id.map(|parent| parent.to_string()),
                collection_id.to_string()
            ],
        )?;
        if changed == 0 {
            return Err(StoreError::MissingCollection(collection_id.to_string()));
        }
        Ok(())
    }

    pub fn rename_collection(&mut self, collection_id: CollectionId, name: &str) -> Result<()> {
        if name.trim().is_empty() {
            return Err(studium_core::Error::invalid("collection", "name cannot be empty").into());
        }
        let changed = self.conn.execute(
            "UPDATE collections SET name = ?1 WHERE id = ?2",
            params![name.trim(), collection_id.to_string()],
        )?;
        if changed == 0 {
            return Err(StoreError::MissingCollection(collection_id.to_string()));
        }
        Ok(())
    }

    /// Delete a collection and its descendant collections without destroying library items.
    /// With `trash_items`, member items are moved to trash first, matching the explicit
    /// destructive collection action in the reference interaction model.
    pub fn delete_collection(
        &mut self,
        collection_id: CollectionId,
        trash_items: bool,
    ) -> Result<()> {
        self.purge_collection(collection_id, trash_items, true)
    }

    /// Delete a collection as the application of a remote sync deletion.
    pub fn delete_collection_from_sync(&mut self, collection_id: CollectionId) -> Result<()> {
        self.purge_collection(collection_id, false, false)
    }

    fn purge_collection(
        &mut self,
        collection_id: CollectionId,
        trash_items: bool,
        record_tombstone: bool,
    ) -> Result<()> {
        let tx = self.conn.transaction()?;
        if record_tombstone {
            tx.execute(
                "INSERT OR IGNORE INTO sync_pending_deletions (object_type, object_id) VALUES ('collection', ?1)",
                params![collection_id.to_string()],
            )?;
        }
        let mut descendants = vec![collection_id];
        let mut cursor = 0usize;
        while cursor < descendants.len() {
            let current = descendants[cursor];
            cursor += 1;
            let mut stmt = tx.prepare("SELECT id FROM collections WHERE parent_id = ?1")?;
            let children =
                stmt.query_map(params![current.to_string()], |row| row.get::<_, String>(0))?;
            for child in children {
                let child = CollectionId::parse(&child?)
                    .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
                if !descendants.contains(&child) {
                    descendants.push(child);
                }
            }
        }
        if descendants.len() == 1 {
            let exists: Option<String> = tx
                .query_row(
                    "SELECT id FROM collections WHERE id = ?1",
                    params![collection_id.to_string()],
                    |row| row.get(0),
                )
                .optional()?;
            if exists.is_none() {
                return Err(StoreError::MissingCollection(collection_id.to_string()));
            }
        }
        for chunk in descendants.chunks(500) {
            let placeholders = chunk.iter().map(|_| "?").collect::<Vec<_>>().join(",");
            let ids = chunk
                .iter()
                .map(|id| rusqlite::types::Value::Text(id.to_string()))
                .collect::<Vec<_>>();
            if trash_items {
                tx.execute(
                    &format!(
                        "UPDATE items SET deleted = 1 WHERE id IN (
                           SELECT item_id FROM collection_items WHERE collection_id IN ({placeholders})
                         )"
                    ),
                    rusqlite::params_from_iter(ids.iter().cloned()),
                )?;
            }
            tx.execute(
                &format!("DELETE FROM collection_items WHERE collection_id IN ({placeholders})"),
                rusqlite::params_from_iter(ids.iter().cloned()),
            )?;
            tx.execute(
                &format!("DELETE FROM collections WHERE id IN ({placeholders})"),
                rusqlite::params_from_iter(ids.iter().cloned()),
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn upsert_collection(&mut self, collection: &Collection) -> Result<()> {
        if collection.name.trim().is_empty() {
            return Err(studium_core::Error::invalid("collection", "name cannot be empty").into());
        }
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO libraries (id, name, kind)
             SELECT ?1, 'My Library', 'user'
             WHERE NOT EXISTS (SELECT 1 FROM libraries WHERE id = ?1)",
            params![collection.library_id.to_string()],
        )?;
        tx.execute(
            "INSERT INTO collections (id, library_id, parent_id, name, unsynced) VALUES (?1, ?2, ?3, ?4, 1)
             ON CONFLICT(id) DO UPDATE SET
               library_id = excluded.library_id,
               parent_id = excluded.parent_id,
               name = excluded.name,
               unsynced = 1",
            params![
                collection.id.to_string(),
                collection.library_id.to_string(),
                collection.parent_id.map(|parent| parent.to_string()),
                collection.name.trim(),
            ],
        )?;
        tx.execute(
            "DELETE FROM collection_items WHERE collection_id = ?1",
            params![collection.id.to_string()],
        )?;
        for item_id in &collection.item_ids {
            tx.execute(
                "INSERT INTO collection_items (collection_id, item_id) VALUES (?1, ?2)",
                params![collection.id.to_string(), item_id.to_string()],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn create_collection(
        &self,
        library_id: LibraryId,
        name: &str,
        parent: Option<CollectionId>,
    ) -> Result<CollectionId> {
        let id = CollectionId::new();
        self.conn.execute(
            "INSERT INTO collections (id, library_id, parent_id, name) VALUES (?1, ?2, ?3, ?4)",
            params![
                id.to_string(),
                library_id.to_string(),
                parent.map(|p| p.to_string()),
                name
            ],
        )?;
        Ok(id)
    }

    pub fn add_item_to_collection(
        &self,
        collection_id: CollectionId,
        item_id: ItemId,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO collection_items (collection_id, item_id) VALUES (?1, ?2)
             ON CONFLICT(collection_id, item_id) DO NOTHING",
            params![collection_id.to_string(), item_id.to_string()],
        )?;
        Ok(())
    }

    pub fn remove_item_from_collection(
        &self,
        collection_id: CollectionId,
        item_id: ItemId,
    ) -> Result<()> {
        self.conn.execute(
            "DELETE FROM collection_items WHERE collection_id = ?1 AND item_id = ?2",
            params![collection_id.to_string(), item_id.to_string()],
        )?;
        Ok(())
    }

    pub fn collection(&self, collection_id: CollectionId) -> Result<Option<Collection>> {
        let mut stmt = self
            .conn
            .prepare("SELECT library_id FROM collections WHERE id = ?1")?;
        let library_id = stmt
            .query_row(params![collection_id.to_string()], |row| {
                row.get::<_, String>(0)
            })
            .ok()
            .map(|value| LibraryId::parse(&value))
            .transpose()?;
        let Some(library_id) = library_id else {
            return Ok(None);
        };
        Ok(self
            .list_collections(library_id)?
            .into_iter()
            .find(|collection| collection.id == collection_id))
    }

    pub fn list_collections(&self, library_id: LibraryId) -> Result<Vec<Collection>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, parent_id, name FROM collections WHERE library_id = ?1 ORDER BY name COLLATE NOCASE",
        )?;
        let rows = stmt.query_map(params![library_id.to_string()], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        let mut collections = Vec::new();
        for row in rows {
            let (id, parent_id, name) = row?;
            let id = CollectionId::parse(&id)?;
            let mut item_stmt = self.conn.prepare(
                "SELECT item_id FROM collection_items WHERE collection_id = ?1 ORDER BY position, rowid",
            )?;
            let item_rows =
                item_stmt.query_map(params![id.to_string()], |row| row.get::<_, String>(0))?;
            let mut item_ids = BTreeSet::new();
            for item_id in item_rows {
                item_ids.insert(ItemId::parse(&item_id?)?);
            }
            collections.push(Collection {
                id,
                library_id,
                parent_id: parent_id
                    .map(|value| CollectionId::parse(&value))
                    .transpose()?,
                name,
                item_ids,
            });
        }
        Ok(collections)
    }

    pub fn items_in_collection(&self, collection_id: CollectionId) -> Result<Vec<Item>> {
        let mut stmt = self.conn.prepare(
            "SELECT item_id FROM collection_items WHERE collection_id = ?1 ORDER BY position, rowid",
        )?;
        let rows = stmt.query_map(params![collection_id.to_string()], |row| {
            row.get::<_, String>(0)
        })?;
        let mut items = Vec::new();
        for row in rows {
            if let Some(item) = self.item(ItemId::parse(&row?)?)? {
                if !item.deleted {
                    items.push(item);
                }
            }
        }
        Ok(items)
    }

    pub fn create_attachment(
        &mut self,
        parent_item: &Item,
        attachment_item: &Item,
        attachment: &Attachment,
    ) -> Result<()> {
        parent_item.validate()?;
        attachment_item.validate()?;
        if attachment_item.id != attachment.item_id {
            return Err(studium_core::Error::invalid(
                "attachment",
                "backing item does not match attachment item",
            )
            .into());
        }
        if attachment_item.kind != ItemKind::Attachment {
            return Err(studium_core::Error::invalid(
                "attachment",
                "backing item must have attachment kind",
            )
            .into());
        }
        if attachment.parent_item_id != Some(parent_item.id) {
            return Err(studium_core::Error::invalid(
                "attachment",
                "attachment does not point at its parent item",
            )
            .into());
        }
        let tx = self.conn.transaction()?;
        Self::upsert_item_tx(&tx, parent_item)?;
        Self::upsert_item_tx(&tx, attachment_item)?;
        Self::upsert_attachment_tx(&tx, attachment)?;
        tx.commit()?;
        Ok(())
    }

    pub fn add_attachment(&self, attachment: &Attachment) -> Result<()> {
        Self::upsert_attachment_tx(&self.conn, attachment)
    }

    fn upsert_attachment_tx(tx: &Connection, attachment: &Attachment) -> Result<()> {
        tx.execute(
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

    /// Insert or replace the attachment row keyed by backing item; sync pulls
    /// reconstruct rows whose original ids never traveled with the object.
    pub fn upsert_attachment_from_sync(&self, attachment: &Attachment) -> Result<()> {
        self.conn.execute(
            "DELETE FROM attachments WHERE item_id = ?1",
            params![attachment.item_id.to_string()],
        )?;
        Self::upsert_attachment_tx(&self.conn, attachment)
    }

    pub fn set_tag_color(&self, tag: &str, color: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO tag_colors (tag, color) VALUES (?1, ?2)
             ON CONFLICT(tag) DO UPDATE SET color = excluded.color",
            params![tag, color],
        )?;
        Ok(())
    }

    pub fn remove_tag_color(&self, tag: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM tag_colors WHERE tag = ?1", params![tag])?;
        Ok(())
    }

    pub fn tag_colors(&self) -> Result<std::collections::BTreeMap<String, String>> {
        let mut stmt = self.conn.prepare("SELECT tag, color FROM tag_colors")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut out = std::collections::BTreeMap::new();
        for row in rows {
            let (tag, color) = row?;
            out.insert(tag, color);
        }
        Ok(out)
    }

    pub fn update_attachment_hash(&self, item_id: ItemId, hash: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE attachments SET content_hash = ?1 WHERE item_id = ?2",
            params![hash, item_id.to_string()],
        )?;
        Ok(())
    }

    pub fn update_attachment_path(&self, item_id: ItemId, path: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE attachments SET path = ?1 WHERE item_id = ?2",
            params![path, item_id.to_string()],
        )?;
        Ok(())
    }

    pub fn attachment_by_item_id(&self, item_id: ItemId) -> Result<Option<Attachment>> {
        self.conn
            .query_row(
                "SELECT id, item_id, parent_item_id, link_mode, content_type, path, content_hash, title
                 FROM attachments WHERE item_id = ?1",
                params![item_id.to_string()],
                attachment_from_row,
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn child_item_links(&self) -> Result<Vec<ChildItemLink>> {
        let mut stmt = self.conn.prepare(
            "SELECT item_id, parent_item_id, 'attachment' AS kind FROM attachments WHERE parent_item_id IS NOT NULL
             UNION ALL
             SELECT item_id, parent_item_id, 'note' AS kind FROM notes WHERE parent_item_id IS NOT NULL
             UNION ALL
             SELECT item_id, attachment_item_id, 'annotation' AS kind FROM annotations",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        let mut links = Vec::new();
        for row in rows {
            let (child, parent, kind) = row?;
            links.push(ChildItemLink {
                child_item_id: ItemId::parse(&child)?,
                parent_item_id: ItemId::parse(&parent)?,
                kind: match kind.as_str() {
                    "attachment" => ChildItemKind::Attachment,
                    "note" => ChildItemKind::Note,
                    "annotation" => ChildItemKind::Annotation,
                    _ => ChildItemKind::Note,
                },
            });
        }
        Ok(links)
    }

    pub fn create_note(&mut self, item: &Item, note: &Note) -> Result<()> {
        item.validate()?;
        if item.id != note.item_id {
            return Err(studium_core::Error::invalid(
                "note",
                "backing item does not match note item",
            )
            .into());
        }
        let tx = self.conn.transaction()?;
        Self::upsert_item_tx(&tx, item)?;
        Self::upsert_note_tx(&tx, note)?;
        tx.commit()?;
        Ok(())
    }

    fn upsert_note_tx(tx: &Connection, note: &Note) -> Result<()> {
        tx.execute(
            "INSERT INTO notes (id, item_id, parent_item_id, title, html, plain_text)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET
               item_id = excluded.item_id,
               parent_item_id = excluded.parent_item_id,
               title = excluded.title,
               html = excluded.html,
               plain_text = excluded.plain_text",
            params![
                note.id.to_string(),
                note.item_id.to_string(),
                note.parent_item_id.map(|id| id.to_string()),
                note.title,
                note.html,
                note.plain_text,
            ],
        )?;
        Self::reindex_note_item_tx(tx, note.item_id)?;
        Ok(())
    }

    fn reindex_note_item_tx(tx: &Connection, item_id: ItemId) -> Result<()> {
        let mut field_stmt =
            tx.prepare("SELECT value FROM item_fields WHERE item_id = ?1 ORDER BY field_key")?;
        let fields = field_stmt
            .query_map(params![item_id.to_string()], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut note_stmt =
            tx.prepare("SELECT plain_text FROM notes WHERE item_id = ?1 ORDER BY title")?;
        let notes = note_stmt
            .query_map(params![item_id.to_string()], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let body = fields
            .into_iter()
            .chain(notes)
            .collect::<Vec<_>>()
            .join("\n");
        tx.execute(
            "UPDATE item_search SET body = ?1 WHERE item_id = ?2",
            params![body, item_id.to_string()],
        )?;
        Ok(())
    }

    pub fn upsert_note(&self, note: &Note) -> Result<()> {
        Self::upsert_note_tx(&self.conn, note)
    }

    /// Moves a child note up or down within its parent's manual ordering,
    /// initializing positions lazily from title order on first use. Returns
    /// whether the note actually moved.
    pub fn move_child_note(
        &self,
        parent_item_id: ItemId,
        note_item_id: ItemId,
        delta: i32,
    ) -> Result<bool> {
        let siblings = self.notes_for_item(parent_item_id)?;
        let mut ordered: Vec<ItemId> = siblings
            .iter()
            .filter(|note| note.parent_item_id == Some(parent_item_id))
            .map(|note| note.item_id)
            .collect();
        // lazily backfill positions in the current (title) order
        let mut positions: std::collections::BTreeMap<ItemId, i64> =
            std::collections::BTreeMap::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT o.item_id, o.position FROM note_order o
                 JOIN notes n ON n.item_id = o.item_id
                 WHERE n.parent_item_id = ?1",
            )?;
            let rows = stmt.query_map(params![parent_item_id.to_string()], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })?;
            for row in rows {
                let (id, position) = row?;
                if let Ok(id) = ItemId::parse(&id) {
                    positions.insert(id, position);
                }
            }
        }
        let mut backfilled = positions.clone();
        for (index, id) in ordered.iter().enumerate() {
            backfilled.entry(*id).or_insert(index as i64);
        }
        ordered.sort_by_key(|id| backfilled.get(id).copied().unwrap_or(i64::MAX));
        let Some(index) = ordered.iter().position(|id| *id == note_item_id) else {
            return Ok(false);
        };
        let target = index as i32 + delta;
        if target < 0 || target as usize >= ordered.len() {
            return Ok(false);
        }
        let neighbor = ordered[target as usize];
        let tx = self.conn.unchecked_transaction()?;
        for (index, id) in ordered.iter().enumerate() {
            tx.execute(
                "INSERT OR REPLACE INTO note_order (item_id, position) VALUES (?1, ?2)",
                params![id.to_string(), index as i64],
            )?;
        }
        let a = backfilled
            .get(&note_item_id)
            .copied()
            .unwrap_or(index as i64);
        let b = backfilled.get(&neighbor).copied().unwrap_or(target as i64);
        tx.execute(
            "UPDATE note_order SET position = ?2 WHERE item_id = ?1",
            params![note_item_id.to_string(), b],
        )?;
        tx.execute(
            "UPDATE note_order SET position = ?2 WHERE item_id = ?1",
            params![neighbor.to_string(), a],
        )?;
        tx.commit()?;
        Ok(true)
    }

    pub fn all_notes(&self) -> Result<Vec<Note>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, item_id, parent_item_id, title, html, plain_text FROM notes ORDER BY COALESCE((SELECT position FROM note_order o WHERE o.item_id = notes.item_id), 2147483647), title",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
            ))
        })?;
        let mut notes = Vec::new();
        for row in rows {
            let (id, note_item_id, parent_item_id, title, html, plain_text) = row?;
            notes.push(Note {
                id: studium_core::NoteId::parse(&id)?,
                item_id: ItemId::parse(&note_item_id)?,
                parent_item_id: parent_item_id.map(|id| ItemId::parse(&id)).transpose()?,
                title,
                html,
                plain_text,
            });
        }
        Ok(notes)
    }

    pub fn notes_for_item(&self, item_id: ItemId) -> Result<Vec<Note>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, item_id, parent_item_id, title, html, plain_text
             FROM notes WHERE item_id = ?1 OR parent_item_id = ?1 ORDER BY COALESCE((SELECT position FROM note_order o WHERE o.item_id = notes.item_id), 2147483647), title",
        )?;
        let rows = stmt.query_map(params![item_id.to_string()], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
            ))
        })?;
        let mut notes = Vec::new();
        for row in rows {
            let (id, note_item_id, parent_item_id, title, html, plain_text) = row?;
            notes.push(Note {
                id: studium_core::NoteId::parse(&id)?,
                item_id: ItemId::parse(&note_item_id)?,
                parent_item_id: parent_item_id
                    .map(|value| ItemId::parse(&value))
                    .transpose()?,
                title,
                html,
                plain_text,
            });
        }
        Ok(notes)
    }

    pub fn upsert_reader_view_state(&self, state: ReaderViewState) -> Result<()> {
        self.conn.execute(
            "INSERT INTO attachment_view_states (attachment_item_id, page, zoom, scroll_mode, last_ink_annotation_id, last_ink_epoch_ms, fit_mode)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(attachment_item_id) DO UPDATE SET
               page = excluded.page,
               zoom = excluded.zoom,
               scroll_mode = excluded.scroll_mode,
               last_ink_annotation_id = excluded.last_ink_annotation_id,
               last_ink_epoch_ms = excluded.last_ink_epoch_ms,
               fit_mode = excluded.fit_mode,
               updated_at = CURRENT_TIMESTAMP",
            params![
                state.attachment_item_id.to_string(),
                state.page,
                state.zoom.clamp(0.25, 8.0),
                state.scroll_mode.as_str(),
                state.last_ink_annotation_id.map(|id| id.to_string()),
                state.last_ink_epoch_ms,
                state.fit_mode.map(|fit_page| fit_page as i64),
            ],
        )?;
        Ok(())
    }

    pub fn reader_view_state(&self, attachment_item_id: ItemId) -> Result<Option<ReaderViewState>> {
        self.conn
            .query_row(
                "SELECT page, zoom, scroll_mode, last_ink_annotation_id, last_ink_epoch_ms, fit_mode FROM attachment_view_states WHERE attachment_item_id = ?1",
                params![attachment_item_id.to_string()],
                |row| {
                    Ok(ReaderViewState {
                        attachment_item_id,
                        page: row.get::<_, u32>(0)?,
                        zoom: row.get::<_, f32>(1)?,
                        scroll_mode: row
                            .get::<_, String>(2)
                            .ok()
                            .and_then(|mode| studium_core::ReaderScrollMode::parse(&mode))
                            .unwrap_or_default(),
                        last_ink_annotation_id: row
                            .get::<_, Option<String>>(3)?
                            .and_then(|id| ItemId::parse(&id).ok()),
                        last_ink_epoch_ms: row.get::<_, Option<i64>>(4)?,
                        fit_mode: row.get::<_, Option<i64>>(5)?.map(|value| value != 0),
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    /// Persist a verified PDF password so encrypted documents unlock across restarts.
    pub fn save_pdf_password(&self, path: &str, password: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO pdf_passwords (path, password) VALUES (?1, ?2)
             ON CONFLICT(path) DO UPDATE SET password = excluded.password,
                 updated_at = CURRENT_TIMESTAMP",
            params![path, password],
        )?;
        Ok(())
    }

    /// Every persisted PDF password as (path, password) pairs.
    pub fn pdf_passwords(&self) -> Result<Vec<(String, String)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT path, password FROM pdf_passwords")?;
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn set_ui_state(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO ui_state (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = CURRENT_TIMESTAMP",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn ui_state(&self, key: &str) -> Result<Option<String>> {
        self.conn
            .query_row(
                "SELECT value FROM ui_state WHERE key = ?1",
                params![key],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn upsert_feed(&self, feed: &studium_core::Feed) -> Result<()> {
        self.conn.execute(
            "INSERT INTO feeds (id, library_id, url, title, last_refreshed) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET url = excluded.url, title = excluded.title, last_refreshed = excluded.last_refreshed",
            params![
                feed.id.to_string(),
                feed.library_id.to_string(),
                feed.url,
                feed.title,
                feed.last_refreshed,
            ],
        )?;
        Ok(())
    }

    pub fn list_feeds(&self, library_id: LibraryId) -> Result<Vec<studium_core::Feed>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, library_id, url, title, last_refreshed FROM feeds WHERE library_id = ?1 ORDER BY title",
        )?;
        let rows = stmt.query_map(params![library_id.to_string()], |row| {
            Ok(studium_core::Feed {
                id: studium_core::FeedId::parse(&row.get::<_, String>(0)?)
                    .map_err(|_| rusqlite::Error::InvalidQuery)?,
                library_id: LibraryId::parse(&row.get::<_, String>(1)?)
                    .map_err(|_| rusqlite::Error::InvalidQuery)?,
                url: row.get(2)?,
                title: row.get(3)?,
                last_refreshed: row.get(4)?,
            })
        })?;
        let mut feeds = Vec::new();
        for row in rows {
            feeds.push(row?);
        }
        Ok(feeds)
    }

    pub fn delete_feed(&self, feed_id: studium_core::FeedId) -> Result<()> {
        self.conn.execute(
            "DELETE FROM feed_entries WHERE feed_id = ?1",
            params![feed_id.to_string()],
        )?;
        self.conn.execute(
            "DELETE FROM feeds WHERE id = ?1",
            params![feed_id.to_string()],
        )?;
        Ok(())
    }

    pub fn upsert_feed_entry(&self, entry: &studium_core::FeedEntry) -> Result<()> {
        self.conn.execute(
            "INSERT INTO feed_entries (id, feed_id, guid, title, url, summary, published, read, item_id, categories, authors)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(feed_id, guid) DO UPDATE SET
                title = excluded.title, url = excluded.url, summary = excluded.summary, published = excluded.published, categories = excluded.categories, authors = excluded.authors",
            params![
                entry.id.to_string(),
                entry.feed_id.to_string(),
                entry.guid,
                entry.title,
                entry.url,
                entry.summary,
                entry.published,
                entry.read as i64,
                entry.item_id.map(|id| id.to_string()),
                serde_json::to_string(&entry.categories).unwrap_or_else(|_| "[]".to_owned()),
                serde_json::to_string(&entry.authors).unwrap_or_else(|_| "[]".to_owned()),
            ],
        )?;
        Ok(())
    }

    pub fn feed_entries(
        &self,
        feed_id: studium_core::FeedId,
    ) -> Result<Vec<studium_core::FeedEntry>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, feed_id, guid, title, url, summary, published, read, item_id, categories, authors
             FROM feed_entries WHERE feed_id = ?1 ORDER BY published DESC, rowid DESC",
        )?;
        let rows = stmt.query_map(params![feed_id.to_string()], |row| {
            Ok(studium_core::FeedEntry {
                id: studium_core::FeedEntryId::parse(&row.get::<_, String>(0)?)
                    .map_err(|_| rusqlite::Error::InvalidQuery)?,
                feed_id: studium_core::FeedId::parse(&row.get::<_, String>(1)?)
                    .map_err(|_| rusqlite::Error::InvalidQuery)?,
                guid: row.get(2)?,
                title: row.get(3)?,
                url: row.get(4)?,
                summary: row.get(5)?,
                published: row.get(6)?,
                read: row.get::<_, i64>(7)? != 0,
                item_id: row
                    .get::<_, Option<String>>(8)?
                    .and_then(|id| studium_core::ItemId::parse(&id).ok()),
                categories: row
                    .get::<_, String>(9)
                    .ok()
                    .and_then(|json| serde_json::from_str::<Vec<String>>(&json).ok())
                    .unwrap_or_default(),
                authors: row
                    .get::<_, String>(10)
                    .ok()
                    .and_then(|json| serde_json::from_str::<Vec<String>>(&json).ok())
                    .unwrap_or_default(),
            })
        })?;
        let mut entries = Vec::new();
        for row in rows {
            entries.push(row?);
        }
        Ok(entries)
    }

    pub fn mark_feed_entry_read(
        &self,
        entry_id: studium_core::FeedEntryId,
        read: bool,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE feed_entries SET read = ?1 WHERE id = ?2",
            params![read as i64, entry_id.to_string()],
        )?;
        Ok(())
    }

    pub fn mark_feed_entries_read(
        &self,
        feed_id: studium_core::FeedId,
        read: bool,
    ) -> Result<usize> {
        let changed = self.conn.execute(
            "UPDATE feed_entries SET read = ?1 WHERE feed_id = ?2 AND read != ?1",
            params![read as i64, feed_id.to_string()],
        )?;
        Ok(changed)
    }

    /// Purges read entries older than `retention_days` that were never
    /// converted into library items. Unread entries always survive.
    pub fn purge_feed_entries(
        &self,
        feed_id: studium_core::FeedId,
        retention_days: i64,
    ) -> Result<usize> {
        let now_unix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        let cutoff = studium_core::time::unix_iso8601(now_unix - retention_days * 86_400);
        let changed = self.conn.execute(
            "DELETE FROM feed_entries WHERE feed_id = ?1 AND read = 1 AND item_id IS NULL AND published < ?2",
            params![feed_id.to_string(), cutoff],
        )?;
        Ok(changed)
    }

    pub fn set_feed_entry_item(
        &self,
        entry_id: studium_core::FeedEntryId,
        item_id: ItemId,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE feed_entries SET item_id = ?1 WHERE id = ?2",
            params![item_id.to_string(), entry_id.to_string()],
        )?;
        Ok(())
    }

    pub fn feed_entry(
        &self,
        entry_id: studium_core::FeedEntryId,
    ) -> Result<Option<studium_core::FeedEntry>> {
        self.conn
            .query_row(
                "SELECT id, feed_id, guid, title, url, summary, published, read, item_id, categories, authors
                 FROM feed_entries WHERE id = ?1",
                params![entry_id.to_string()],
                |row| {
                    Ok(studium_core::FeedEntry {
                        id: studium_core::FeedEntryId::parse(&row.get::<_, String>(0)?)
                            .map_err(|_| rusqlite::Error::InvalidQuery)?,
                        feed_id: studium_core::FeedId::parse(&row.get::<_, String>(1)?)
                            .map_err(|_| rusqlite::Error::InvalidQuery)?,
                        guid: row.get(2)?,
                        title: row.get(3)?,
                        url: row.get(4)?,
                        summary: row.get(5)?,
                        published: row.get(6)?,
                        read: row.get::<_, i64>(7)? != 0,
                        item_id: row
                            .get::<_, Option<String>>(8)?
                            .and_then(|id| studium_core::ItemId::parse(&id).ok()),
                        categories: row
                            .get::<_, String>(9)
                            .ok()
                            .and_then(|json| serde_json::from_str::<Vec<String>>(&json).ok())
                            .unwrap_or_default(),
                        authors: row
                            .get::<_, String>(10)
                            .ok()
                            .and_then(|json| serde_json::from_str::<Vec<String>>(&json).ok())
                            .unwrap_or_default(),
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn create_annotation(&mut self, item: &Item, annotation: &Annotation) -> Result<()> {
        item.validate()?;
        if item.id != annotation.id {
            return Err(studium_core::Error::invalid(
                "annotation",
                "backing item does not match annotation item",
            )
            .into());
        }
        if item.kind != ItemKind::Annotation {
            return Err(studium_core::Error::invalid(
                "annotation",
                "backing item must have annotation kind",
            )
            .into());
        }
        let tx = self.conn.transaction()?;
        Self::upsert_item_tx(&tx, item)?;
        Self::upsert_annotation_tx(&tx, annotation)?;
        tx.commit()?;
        Ok(())
    }

    pub fn upsert_annotation(&self, annotation: &Annotation) -> Result<()> {
        Self::upsert_annotation_tx(&self.conn, annotation)
    }

    pub fn upsert_annotations(&mut self, annotations: &[Annotation]) -> Result<()> {
        let tx = self.conn.transaction()?;
        for annotation in annotations {
            Self::upsert_annotation_tx(&tx, annotation)?;
        }
        tx.commit()?;
        Ok(())
    }

    fn upsert_annotation_tx(tx: &Connection, annotation: &Annotation) -> Result<()> {
        tx.execute(
            "INSERT INTO annotations (item_id, attachment_item_id, kind, page_label, sort_index, position_json, text, comment, color)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(item_id) DO UPDATE SET
               attachment_item_id = excluded.attachment_item_id,
               kind = excluded.kind,
               page_label = excluded.page_label,
               sort_index = excluded.sort_index,
               position_json = excluded.position_json,
               text = excluded.text,
               comment = excluded.comment,
               color = excluded.color",
            params![
                annotation.id.to_string(),
                annotation.attachment_item_id.to_string(),
                annotation_kind_name(annotation.kind),
                annotation.page_label,
                annotation.sort_index,
                serde_json::to_string(&annotation.position)?,
                annotation.text,
                annotation.comment,
                annotation.color,
            ],
        )?;
        Ok(())
    }

    fn delete_annotation_tx(tx: &Connection, item_id: ItemId) -> Result<()> {
        tx.execute(
            "DELETE FROM annotations WHERE item_id = ?1",
            params![item_id.to_string()],
        )?;
        tx.execute(
            "DELETE FROM items WHERE id = ?1",
            params![item_id.to_string()],
        )?;
        Ok(())
    }

    pub fn delete_annotation(&mut self, item_id: ItemId) -> Result<()> {
        let tx = self.conn.transaction()?;
        Self::delete_annotation_tx(&tx, item_id)?;
        tx.commit()?;
        Ok(())
    }

    pub fn erase_ink_annotations(
        &mut self,
        updated: &[Annotation],
        deleted: &[ItemId],
    ) -> Result<()> {
        let tx = self.conn.transaction()?;
        for annotation in updated {
            Self::upsert_annotation_tx(&tx, annotation)?;
        }
        for item_id in deleted {
            Self::delete_annotation_tx(&tx, *item_id)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The current parent of an attachment or note child item, if any.
    pub fn child_parent(&self, item_id: ItemId) -> Result<Option<ItemId>> {
        for table in ["attachments", "notes"] {
            let mut stmt = self.conn.prepare(&format!(
                "SELECT parent_item_id FROM {table} WHERE item_id = ?1"
            ))?;
            let mut rows = stmt.query_map(params![item_id.to_string()], |row| {
                row.get::<_, Option<String>>(0)
            })?;
            if let Some(row) = rows.next() {
                return Ok(row?
                    .and_then(|raw| uuid::Uuid::parse_str(&raw).ok())
                    .map(ItemId::from_uuid));
            }
        }
        Ok(None)
    }

    pub fn annotation(&self, item_id: ItemId) -> Result<Option<Annotation>> {
        let mut stmt = self.conn.prepare(
            "SELECT item_id, attachment_item_id, kind, page_label, sort_index, position_json, text, comment, color
             FROM annotations WHERE item_id = ?1",
        )?;
        let mut rows = stmt.query_map(params![item_id.to_string()], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, Option<String>>(7)?,
                row.get::<_, String>(8)?,
            ))
        })?;
        let Some(row) = rows.next() else {
            return Ok(None);
        };
        let (id, attachment_id, kind, page_label, sort_index, position_json, text, comment, color) =
            row?;
        Ok(Some(Annotation {
            id: ItemId::parse(&id)?,
            attachment_item_id: ItemId::parse(&attachment_id)?,
            kind: parse_annotation_kind(&kind)
                .ok_or_else(|| StoreError::InvalidEnum(kind.clone()))?,
            page_label,
            sort_index,
            position: serde_json::from_str(&position_json)?,
            text,
            comment,
            color,
        }))
    }

    pub fn note_by_item_id(&self, item_id: ItemId) -> Result<Option<Note>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, item_id, parent_item_id, title, html, plain_text FROM notes WHERE item_id = ?1",
        )?;
        let mut rows = stmt.query_map(params![item_id.to_string()], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
            ))
        })?;
        let Some(row) = rows.next() else {
            return Ok(None);
        };
        let (id, note_item_id, parent_item_id, title, html, plain_text) = row?;
        Ok(Some(Note {
            id: studium_core::NoteId::parse(&id)?,
            item_id: ItemId::parse(&note_item_id)?,
            parent_item_id: parent_item_id.map(|id| ItemId::parse(&id)).transpose()?,
            title,
            html,
            plain_text,
        }))
    }

    pub fn annotations_for_attachment(
        &self,
        attachment_item_id: ItemId,
    ) -> Result<Vec<Annotation>> {
        let mut stmt = self.conn.prepare(
            "SELECT item_id, attachment_item_id, kind, page_label, sort_index, position_json, text, comment, color
             FROM annotations WHERE attachment_item_id = ?1 ORDER BY sort_index",
        )?;
        let rows = stmt.query_map(params![attachment_item_id.to_string()], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, Option<String>>(7)?,
                row.get::<_, String>(8)?,
            ))
        })?;
        let mut annotations = Vec::new();
        for row in rows {
            let (
                id,
                attachment_id,
                kind,
                page_label,
                sort_index,
                position_json,
                text,
                comment,
                color,
            ) = row?;
            annotations.push(Annotation {
                id: ItemId::parse(&id)?,
                attachment_item_id: ItemId::parse(&attachment_id)?,
                kind: parse_annotation_kind(&kind)
                    .ok_or_else(|| StoreError::InvalidEnum(kind.clone()))?,
                page_label,
                sort_index,
                position: serde_json::from_str(&position_json)?,
                text,
                comment,
                color,
            });
        }
        Ok(annotations)
    }

    pub fn upsert_workspace(&self, workspace: &Workspace) -> Result<()> {
        self.conn.execute(
            "INSERT INTO libraries (id, name, kind)
             SELECT ?1, 'My Library', 'user'
             WHERE NOT EXISTS (SELECT 1 FROM libraries WHERE id = ?1)",
            params![workspace.library_id.to_string()],
        )?;
        self.conn.execute(
            "INSERT INTO workspaces (id, library_id, name, model_json)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET
               library_id = excluded.library_id,
               name = excluded.name,
               model_json = excluded.model_json",
            params![
                workspace.id.to_string(),
                workspace.library_id.to_string(),
                workspace.name,
                serde_json::to_string(workspace)?,
            ],
        )?;
        Ok(())
    }

    pub fn upsert_external_work(&self, work: &ExternalWork) -> Result<()> {
        self.conn.execute(
            "INSERT INTO external_works (id, title, doi, work_type, publication_year, cited_by_count, authorships_json, topics_json, referenced_works_json, is_retracted, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, CURRENT_TIMESTAMP)
             ON CONFLICT(id) DO UPDATE SET
               title = excluded.title,
               doi = excluded.doi,
               work_type = excluded.work_type,
               publication_year = excluded.publication_year,
               cited_by_count = excluded.cited_by_count,
               authorships_json = excluded.authorships_json,
               topics_json = excluded.topics_json,
               referenced_works_json = excluded.referenced_works_json,
               is_retracted = excluded.is_retracted,
               updated_at = CURRENT_TIMESTAMP",
            params![
                work.id,
                work.title,
                work.doi,
                work.work_type,
                work.publication_year,
                work.cited_by_count as i64,
                serde_json::to_string(&work.authorships)?,
                serde_json::to_string(&work.topics)?,
                serde_json::to_string(&work.referenced_work_ids)?,
                work.is_retracted as i64,
            ],
        )?;
        Ok(())
    }

    pub fn link_external_work(&self, item_id: ItemId, external_work_id: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO item_external_works (item_id, external_work_id) VALUES (?1, ?2)
             ON CONFLICT(item_id, external_work_id) DO NOTHING",
            params![item_id.to_string(), external_work_id],
        )?;
        Ok(())
    }

    pub fn external_work(&self, external_work_id: &str) -> Result<Option<ExternalWork>> {
        self.conn
            .query_row(
                "SELECT id, title, doi, work_type, publication_year, cited_by_count, authorships_json, topics_json, referenced_works_json, is_retracted
                 FROM external_works WHERE id = ?1",
                params![external_work_id],
                external_work_from_row,
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn external_works_for_item(&self, item_id: ItemId) -> Result<Vec<ExternalWork>> {
        let mut stmt = self.conn.prepare(
            "SELECT w.id, w.title, w.doi, w.work_type, w.publication_year, w.cited_by_count, w.authorships_json, w.topics_json, w.referenced_works_json, w.is_retracted
             FROM external_works w
             JOIN item_external_works link ON link.external_work_id = w.id
             WHERE link.item_id = ?1
             ORDER BY w.cited_by_count DESC",
        )?;
        let rows = stmt.query_map(params![item_id.to_string()], external_work_from_row)?;
        let mut works = Vec::new();
        for row in rows {
            works.push(row?);
        }
        Ok(works)
    }

    pub fn workspaces(&self, library_id: LibraryId) -> Result<Vec<Workspace>> {
        let mut stmt = self.conn.prepare(
            "SELECT model_json FROM workspaces WHERE library_id = ?1 ORDER BY name COLLATE NOCASE",
        )?;
        let rows = stmt.query_map(params![library_id.to_string()], |row| {
            row.get::<_, String>(0)
        })?;
        let mut workspaces = Vec::new();
        for row in rows {
            workspaces.push(serde_json::from_str(&row?)?);
        }
        Ok(workspaces)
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

    pub fn remove_graph_edge(&self, edge: &GraphEdge) -> Result<()> {
        edge.validate()?;
        self.conn.execute(
            "DELETE FROM graph_edges
             WHERE kind = ?3 AND provenance = ?4 AND (
               (source_item_id = ?1 AND target_item_id = ?2)
               OR (source_item_id = ?2 AND target_item_id = ?1)
             )",
            params![
                edge.source.to_string(),
                edge.target.to_string(),
                relationship_kind_name(edge.kind),
                provenance_name(edge.provenance),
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
                kind: parse_relationship_kind(&kind)
                    .ok_or_else(|| StoreError::InvalidEnum(kind.clone()))?,
                provenance: parse_provenance(&provenance)
                    .ok_or_else(|| StoreError::InvalidEnum(provenance.clone()))?,
                confidence,
                evidence,
            });
        }

        let push_derived = |edges: &mut Vec<GraphEdge>, edge: GraphEdge| {
            if edge.source != edge.target
                && !edges.iter().any(|existing| {
                    existing.source == edge.source
                        && existing.target == edge.target
                        && existing.kind == edge.kind
                        && existing.provenance == edge.provenance
                })
            {
                edges.push(edge);
            }
        };
        let mut note_stmt = self.conn.prepare(
            "SELECT item_id, parent_item_id FROM notes
             WHERE parent_item_id = ?1 OR item_id = ?1",
        )?;
        let note_rows = note_stmt.query_map(params![item_id.to_string()], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
        })?;
        for row in note_rows {
            let (note_item, parent_item) = row?;
            let Some(parent_item) = parent_item else {
                continue;
            };
            push_derived(
                &mut edges,
                GraphEdge {
                    source: ItemId::parse(&parent_item)?,
                    target: ItemId::parse(&note_item)?,
                    kind: RelationshipKind::NoteLink,
                    provenance: Provenance::User,
                    confidence: 1.0,
                    evidence: Some("personal note".to_owned()),
                },
            );
        }

        let mut annotation_stmt = self.conn.prepare(
            "SELECT item_id, attachment_item_id FROM annotations
             WHERE attachment_item_id = ?1 OR item_id = ?1",
        )?;
        let annotation_rows = annotation_stmt.query_map(params![item_id.to_string()], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        for row in annotation_rows {
            let (annotation_item, attachment_item) = row?;
            push_derived(
                &mut edges,
                GraphEdge {
                    source: ItemId::parse(&attachment_item)?,
                    target: ItemId::parse(&annotation_item)?,
                    kind: RelationshipKind::NoteLink,
                    provenance: Provenance::User,
                    confidence: 1.0,
                    evidence: Some("PDF annotation".to_owned()),
                },
            );
        }

        let mut parent_annotation_stmt = self.conn.prepare(
            "SELECT annotations.item_id, attachments.parent_item_id
             FROM annotations
             JOIN attachments ON attachments.item_id = annotations.attachment_item_id
             WHERE attachments.parent_item_id = ?1 OR annotations.item_id = ?1",
        )?;
        let parent_annotation_rows = parent_annotation_stmt
            .query_map(params![item_id.to_string()], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
            })?;
        for row in parent_annotation_rows {
            let (annotation_item, parent_item) = row?;
            let Some(parent_item) = parent_item else {
                continue;
            };
            push_derived(
                &mut edges,
                GraphEdge {
                    source: ItemId::parse(&parent_item)?,
                    target: ItemId::parse(&annotation_item)?,
                    kind: RelationshipKind::NoteLink,
                    provenance: Provenance::User,
                    confidence: 1.0,
                    evidence: Some("PDF annotation".to_owned()),
                },
            );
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
        parent_item_id: parent_item_id.and_then(|id| ItemId::parse(&id).ok()),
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

fn annotation_kind_name(value: AnnotationKind) -> &'static str {
    match value {
        AnnotationKind::Highlight => "highlight",
        AnnotationKind::Underline => "underline",
        AnnotationKind::Ink => "ink",
        AnnotationKind::Text => "text",
        AnnotationKind::Image => "image",
        AnnotationKind::Note => "note",
    }
}

fn parse_annotation_kind(value: &str) -> Option<AnnotationKind> {
    Some(match value {
        "highlight" => AnnotationKind::Highlight,
        "underline" => AnnotationKind::Underline,
        "ink" => AnnotationKind::Ink,
        "text" => AnnotationKind::Text,
        "image" => AnnotationKind::Image,
        "note" => AnnotationKind::Note,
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

fn saved_search_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SavedSearch> {
    let query_json = row.get::<_, String>(3)?;
    Ok(SavedSearch {
        id: SavedSearchId::parse(&row.get::<_, String>(0)?).unwrap_or_default(),
        library_id: LibraryId::parse(&row.get::<_, String>(1)?).unwrap_or_default(),
        name: row.get(2)?,
        query: serde_json::from_str(&query_json).unwrap_or(studium_core::AdvancedSearchQuery {
            join: studium_core::SearchJoinMode::All,
            clauses: vec![studium_core::SearchClause {
                field: studium_core::SearchField::Any,
                operator: studium_core::SearchOperator::Contains,
                value: String::new(),
            }],
        }),
    })
}

fn external_work_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ExternalWork> {
    let authorships_json = row.get::<_, String>(6)?;
    let topics_json = row.get::<_, String>(7)?;
    let referenced_json = row.get::<_, String>(8)?;
    Ok(ExternalWork {
        id: row.get(0)?,
        title: row.get(1)?,
        doi: row.get(2)?,
        work_type: row.get(3)?,
        publication_year: row.get(4)?,
        cited_by_count: row.get::<_, i64>(5)?.max(0) as u64,
        authorships: serde_json::from_str(&authorships_json).unwrap_or_default(),
        topics: serde_json::from_str(&topics_json).unwrap_or_default(),
        referenced_work_ids: serde_json::from_str(&referenced_json).unwrap_or_default(),
        is_retracted: row.get::<_, i64>(9).unwrap_or(0) != 0,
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

CREATE TABLE IF NOT EXISTS tag_colors (
    tag TEXT PRIMARY KEY,
    color TEXT NOT NULL
);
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
CREATE TABLE IF NOT EXISTS note_order (
    item_id TEXT PRIMARY KEY REFERENCES items(id) ON DELETE CASCADE,
    position INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS attachment_view_states (
    attachment_item_id TEXT PRIMARY KEY REFERENCES items(id) ON DELETE CASCADE,
    page INTEGER NOT NULL DEFAULT 0,
    zoom REAL NOT NULL DEFAULT 1.0,
    scroll_mode TEXT NOT NULL DEFAULT 'continuous',
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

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

CREATE TABLE IF NOT EXISTS external_works (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    doi TEXT,
    work_type TEXT,
    publication_year INTEGER,
    cited_by_count INTEGER NOT NULL DEFAULT 0,
    authorships_json TEXT NOT NULL,
    topics_json TEXT NOT NULL DEFAULT '[]',
    referenced_works_json TEXT NOT NULL,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);
CREATE INDEX IF NOT EXISTS external_works_doi ON external_works(doi);

CREATE TABLE IF NOT EXISTS item_external_works (
    item_id TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    external_work_id TEXT NOT NULL REFERENCES external_works(id) ON DELETE CASCADE,
    PRIMARY KEY (item_id, external_work_id)
);
CREATE INDEX IF NOT EXISTS item_external_works_work ON item_external_works(external_work_id);

CREATE TABLE IF NOT EXISTS feeds (
    id TEXT PRIMARY KEY,
    library_id TEXT NOT NULL,
    url TEXT NOT NULL,
    title TEXT NOT NULL,
    last_refreshed TEXT
);

CREATE TABLE IF NOT EXISTS feed_entries (
    id TEXT PRIMARY KEY,
    feed_id TEXT NOT NULL,
    guid TEXT NOT NULL,
    title TEXT NOT NULL,
    url TEXT,
    summary TEXT NOT NULL DEFAULT '',
    published TEXT,
    read INTEGER NOT NULL DEFAULT 0,
    item_id TEXT,
    UNIQUE(feed_id, guid)
);

CREATE TABLE IF NOT EXISTS sync_state (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS sync_pending_deletions (
    object_type TEXT NOT NULL,
    object_id TEXT NOT NULL,
    PRIMARY KEY (object_type, object_id)
);

CREATE TABLE IF NOT EXISTS sync_conflicts (
    object_type TEXT NOT NULL,
    object_id TEXT NOT NULL,
    remote_json TEXT NOT NULL,
    remote_version INTEGER NOT NULL,
    detected_at TEXT NOT NULL,
    PRIMARY KEY (object_type, object_id)
);

CREATE TABLE IF NOT EXISTS sync_deletions (
    object_type TEXT NOT NULL,
    object_id TEXT NOT NULL,
    deleted_at_version INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (object_type, object_id)
);

CREATE TABLE IF NOT EXISTS ui_state (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS pdf_passwords (
    path TEXT PRIMARY KEY,
    password TEXT NOT NULL,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS saved_searches (
    id TEXT PRIMARY KEY,
    library_id TEXT NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    query_json TEXT NOT NULL,
    UNIQUE(library_id, name)
);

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

CREATE TABLE IF NOT EXISTS item_search_rows (
    item_id TEXT PRIMARY KEY,
    row_id INTEGER NOT NULL
);

INSERT OR IGNORE INTO schema_migrations (version) VALUES (1);
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use studium_core::{
        Creator, Hypothesis, ReadingQueueEntry, ReadingStatus, ResearchQuestion, WorkspaceId,
    };

    #[test]
    fn item_round_trips_through_sqlite() {
        let mut store = Store::in_memory().unwrap();
        let library = store.ensure_library("Test").unwrap();
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Memory safety in practice")
            .unwrap();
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
        item.set_field("abstractNote", "Memory safety and concurrent systems")
            .unwrap();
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
    #[test]
    fn graph_edges_include_personal_notes_and_annotations() {
        let mut store = Store::in_memory().unwrap();
        let library = store.ensure_library("Test").unwrap();
        let mut parent = Item::new(library, ItemKind::JournalArticle);
        parent.set_field("title", "Paper").unwrap();
        let mut attachment_item = Item::new(library, ItemKind::Attachment);
        attachment_item.set_field("title", "PDF").unwrap();
        let attachment = Attachment {
            id: AttachmentId::new(),
            item_id: attachment_item.id,
            parent_item_id: Some(parent.id),
            link_mode: studium_core::AttachmentLinkMode::ImportedFile,
            content_type: "application/pdf".into(),
            path: "paper.pdf".into(),
            content_hash: None,
            title: "PDF".into(),
        };
        store
            .create_attachment(&parent, &attachment_item, &attachment)
            .unwrap();

        let mut note_item = Item::new(library, ItemKind::Note);
        note_item.set_field("title", "Reading note").unwrap();
        let note = Note {
            id: studium_core::NoteId::new(),
            item_id: note_item.id,
            parent_item_id: Some(parent.id),
            title: "Reading note".into(),
            html: "<p>Important</p>".into(),
            plain_text: "Important".into(),
        };
        store.create_note(&note_item, &note).unwrap();

        let mut annotation_item = Item::new(library, ItemKind::Annotation);
        annotation_item.set_field("title", "Highlight").unwrap();
        let annotation = Annotation {
            id: annotation_item.id,
            attachment_item_id: attachment_item.id,
            kind: AnnotationKind::Highlight,
            page_label: "1".into(),
            sort_index: "00001".into(),
            position: serde_json::json!({"range": [0, 4]}),
            text: Some("Important".into()),
            comment: None,
            color: "#ffd400".into(),
        };
        store
            .create_annotation(&annotation_item, &annotation)
            .unwrap();

        let parent_edges = store.graph_edges(parent.id).unwrap();
        assert!(parent_edges.iter().any(|edge| {
            edge.source == parent.id
                && edge.target == note_item.id
                && edge.kind == RelationshipKind::NoteLink
                && edge.evidence.as_deref() == Some("personal note")
        }));
        assert!(parent_edges.iter().any(|edge| {
            edge.source == parent.id
                && edge.target == annotation_item.id
                && edge.kind == RelationshipKind::NoteLink
                && edge.evidence.as_deref() == Some("PDF annotation")
        }));
        let note_edges = store.graph_edges(note_item.id).unwrap();
        assert!(
            note_edges
                .iter()
                .any(|edge| edge.source == parent.id && edge.target == note_item.id)
        );
        let annotation_edges = store.graph_edges(annotation_item.id).unwrap();
        assert!(
            annotation_edges
                .iter()
                .any(|edge| edge.target == annotation_item.id)
        );
    }

    #[test]
    fn standalone_notes_do_not_derive_parent_graph_edges() {
        let mut store = Store::in_memory().unwrap();
        let library = store.ensure_library("Test").unwrap();
        let mut note_item = Item::new(library, ItemKind::Note);
        note_item.set_field("title", "Standalone").unwrap();
        let note = Note {
            id: studium_core::NoteId::new(),
            item_id: note_item.id,
            parent_item_id: None,
            title: "Standalone".into(),
            html: String::new(),
            plain_text: "Unlinked".into(),
        };
        store.create_note(&note_item, &note).unwrap();
        assert!(store.graph_edges(note_item.id).unwrap().is_empty());
    }

    #[test]
    fn collection_membership_round_trips_without_owning_items() {
        let mut store = Store::in_memory().unwrap();
        let library = store.ensure_library("Test").unwrap();
        let root = store.create_collection(library, "Systems", None).unwrap();
        let child = store
            .create_collection(library, "Memory safety", Some(root))
            .unwrap();
        let item = Item::new(library, ItemKind::JournalArticle);
        store.upsert_item(&item).unwrap();
        store.add_item_to_collection(child, item.id).unwrap();

        let collections = store.list_collections(library).unwrap();
        assert_eq!(collections.len(), 2);
        let child_loaded = collections
            .iter()
            .find(|collection| collection.id == child)
            .unwrap();
        assert_eq!(child_loaded.parent_id, Some(root));
        assert!(child_loaded.item_ids.contains(&item.id));
        assert_eq!(store.items_in_collection(child).unwrap()[0].id, item.id);

        store.remove_item_from_collection(child, item.id).unwrap();
        assert!(store.items_in_collection(child).unwrap().is_empty());
        assert!(
            store.item(item.id).unwrap().is_some(),
            "collection membership never owns the item"
        );
        store.delete_collection(child, false).unwrap();
        assert_eq!(store.list_collections(library).unwrap().len(), 1);
    }

    #[test]
    fn notes_annotations_and_workspaces_round_trip() {
        let mut store = Store::in_memory().unwrap();
        let library = store.ensure_library("Test").unwrap();
        let document = Item::new(library, ItemKind::Document);
        let attachment_item = Item::new(library, ItemKind::Attachment);
        let note_item = Item::new(library, ItemKind::Note);
        let annotation_item = Item::new(library, ItemKind::Annotation);
        store.upsert_item(&document).unwrap();
        store.upsert_item(&attachment_item).unwrap();
        store.upsert_item(&note_item).unwrap();
        store.upsert_item(&annotation_item).unwrap();

        let note = Note {
            id: studium_core::NoteId::new(),
            item_id: note_item.id,
            parent_item_id: Some(document.id),
            title: "Reading note".into(),
            html: "<p>Evidence matters</p>".into(),
            plain_text: "Evidence matters".into(),
        };
        store.upsert_note(&note).unwrap();
        assert_eq!(
            store.notes_for_item(document.id).unwrap()[0].plain_text,
            "Evidence matters"
        );
        let child_links = store.child_item_links().unwrap();
        assert_eq!(child_links.len(), 1);
        assert_eq!(child_links[0].child_item_id, note_item.id);
        assert_eq!(child_links[0].parent_item_id, document.id);
        assert_eq!(child_links[0].kind, ChildItemKind::Note);

        let annotation = Annotation {
            id: annotation_item.id,
            attachment_item_id: attachment_item.id,
            kind: AnnotationKind::Highlight,
            page_label: "1".into(),
            sort_index: "00001".into(),
            position: serde_json::json!({"page": 0, "rects": [[10.0, 20.0, 100.0, 30.0]]}),
            text: Some("Memory safety".into()),
            comment: Some("Core claim".into()),
            color: "#ffd400".into(),
        };
        store.upsert_annotation(&annotation).unwrap();
        let loaded = store
            .annotations_for_attachment(attachment_item.id)
            .unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].text.as_deref(), Some("Memory safety"));
        store.delete_annotation(annotation_item.id).unwrap();
        assert!(
            store
                .annotations_for_attachment(attachment_item.id)
                .unwrap()
                .is_empty()
        );
        assert!(store.item(annotation_item.id).unwrap().is_none());

        let workspace = Workspace {
            id: WorkspaceId::new(),
            library_id: library,
            name: "Memory safety".into(),
            questions: vec![ResearchQuestion {
                text: "Which mitigations compose?".into(),
                item_ids: [document.id].into_iter().collect(),
                priority: 3,
                status: studium_core::ResearchQuestionStatus::Open,
            }],
            hypotheses: vec![Hypothesis {
                statement: "Capability isolation reduces exploitability".into(),
                confidence: 70,
                evidence_item_ids: [document.id].into_iter().collect(),
                history: Vec::new(),
            }],
            reading_queue: vec![ReadingQueueEntry {
                item_id: document.id,
                status: ReadingStatus::Queued,
                position: 0,
                priority: 1,
            }],
            evidence_board: vec![],
            notes: [note.id].into_iter().collect(),
        };
        store.upsert_workspace(&workspace).unwrap();
        let workspaces = store.workspaces(library).unwrap();
        assert_eq!(workspaces.len(), 1);
        assert_eq!(
            workspaces[0].questions[0].text,
            "Which mitigations compose?"
        );
        assert_eq!(workspaces[0].reading_queue[0].status, ReadingStatus::Queued);
    }

    #[test]
    fn reader_view_state_round_trips() {
        let mut store = Store::in_memory().unwrap();
        let library = store.ensure_library("test").unwrap();
        let attachment = Item::new(library, ItemKind::Attachment);
        store.upsert_item(&attachment).unwrap();
        let state = ReaderViewState {
            attachment_item_id: attachment.id,
            page: 7,
            zoom: 1.5,
            scroll_mode: studium_core::ReaderScrollMode::Paginated,
            last_ink_annotation_id: None,
            last_ink_epoch_ms: None,
            fit_mode: None,
        };
        store.upsert_reader_view_state(state).unwrap();
        assert_eq!(store.reader_view_state(attachment.id).unwrap(), Some(state));
    }

    #[test]
    fn external_work_round_trips_without_joining_library_items() {
        let mut store = Store::in_memory().unwrap();
        let library = store.ensure_library("test").unwrap();
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Local paper").unwrap();
        store.upsert_item(&item).unwrap();
        let work = ExternalWork {
            id: "https://openalex.org/W1".into(),
            title: "External paper".into(),
            doi: Some("10.1234/example".into()),
            work_type: Some("article".into()),
            publication_year: Some(2024),
            cited_by_count: 12,
            authorships: vec!["Ada Lovelace".into()],
            topics: vec!["Memory safety".into()],
            referenced_work_ids: vec!["https://openalex.org/W0".into()],
            is_retracted: false,
        };
        store.upsert_external_work(&work).unwrap();
        store.link_external_work(item.id, &work.id).unwrap();
        assert_eq!(store.external_work(&work.id).unwrap(), Some(work.clone()));
        assert_eq!(store.external_works_for_item(item.id).unwrap(), vec![work]);
        assert_eq!(
            store.item(item.id).unwrap().unwrap().kind,
            ItemKind::JournalArticle
        );
    }

    #[test]
    fn external_work_retraction_round_trips() {
        let mut store = Store::in_memory().unwrap();
        let mut work = ExternalWork {
            id: "W1".to_owned(),
            title: "Retracted paper".to_owned(),
            doi: None,
            work_type: None,
            publication_year: None,
            cited_by_count: 0,
            authorships: Vec::new(),
            topics: Vec::new(),
            referenced_work_ids: Vec::new(),
            is_retracted: true,
        };
        store.upsert_external_work(&work).unwrap();
        let loaded = store.external_work("W1").unwrap().unwrap();
        assert!(loaded.is_retracted, "retraction persists");
        work.is_retracted = false;
        store.upsert_external_work(&work).unwrap();
        assert!(
            !store.external_work("W1").unwrap().unwrap().is_retracted,
            "retraction updates"
        );
    }

    #[test]
    fn shared_command_surface_mutates_items_and_trash_state() {
        let mut store = Store::in_memory().unwrap();
        let library = store.ensure_library("test").unwrap();
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Command surface").unwrap();
        store
            .apply(LibraryCommand::CreateItem { item: item.clone() })
            .unwrap();
        store
            .apply(LibraryCommand::UpdateItemFields {
                item_id: item.id,
                fields: [("date".to_owned(), MetadataValue::Text("2024".into()))]
                    .into_iter()
                    .collect(),
            })
            .unwrap();
        store
            .apply(LibraryCommand::UpdateItemCreators {
                item_id: item.id,
                creators: vec![Creator::person("Ada", "Lovelace", 99)],
            })
            .unwrap();
        let loaded = store.item(item.id).unwrap().unwrap();
        assert_eq!(loaded.creators.len(), 1);
        assert_eq!(loaded.creators[0].order, 0);
        assert_eq!(loaded.creators[0].name.display(), "Lovelace, Ada");
        store
            .apply(LibraryCommand::AddTag {
                item_id: item.id,
                tag: "rust".into(),
            })
            .unwrap();
        assert!(store.item(item.id).unwrap().unwrap().tags.contains("rust"));
        store
            .apply(LibraryCommand::TrashItem { item_id: item.id })
            .unwrap();
        assert!(store.search("Command", 10).unwrap().is_empty());
        store
            .apply(LibraryCommand::RestoreItem { item_id: item.id })
            .unwrap();
        assert_eq!(store.search("Command", 10).unwrap().len(), 1);
    }

    #[test]
    fn create_note_and_collection_commands_are_typed_and_persistent() {
        let mut store = Store::in_memory().unwrap();
        let library = store.ensure_library("test").unwrap();
        let parent = Item::new(library, ItemKind::JournalArticle);
        store
            .apply(LibraryCommand::CreateItem {
                item: parent.clone(),
            })
            .unwrap();
        let mut note_item = Item::new(library, ItemKind::Note);
        note_item.set_field("title", "Evidence note").unwrap();
        let note = studium_core::Note {
            id: studium_core::NoteId::new(),
            item_id: note_item.id,
            parent_item_id: Some(parent.id),
            title: "Evidence note".into(),
            html: "<p>Evidence</p>".into(),
            plain_text: "Evidence".into(),
        };
        store
            .apply(LibraryCommand::CreateNote {
                item: note_item.clone(),
                note: note.clone(),
            })
            .unwrap();
        assert_eq!(store.notes_for_item(parent.id).unwrap().len(), 1);
        assert_eq!(
            store
                .child_item_links()
                .unwrap()
                .iter()
                .filter(|link| link.child_item_id == note_item.id)
                .count(),
            1
        );
        let collection = studium_core::Collection {
            id: studium_core::CollectionId::new(),
            library_id: library,
            parent_id: None,
            name: "Evidence".into(),
            item_ids: [parent.id].into_iter().collect(),
        };
        store
            .apply(LibraryCommand::CreateCollection {
                collection: collection.clone(),
            })
            .unwrap();
        let collections = store.list_collections(library).unwrap();
        assert_eq!(collections.len(), 1);
        assert!(collections[0].item_ids.contains(&parent.id));
    }

    #[test]
    fn permanent_delete_requires_trash_and_removes_child_backing_items() {
        let mut store = Store::in_memory().unwrap();
        let library = store.ensure_library("test").unwrap();
        let mut parent = Item::new(library, ItemKind::JournalArticle);
        parent.set_field("title", "Purgeable root").unwrap();
        store
            .apply(LibraryCommand::CreateItem {
                item: parent.clone(),
            })
            .unwrap();
        let mut note_item = Item::new(library, ItemKind::Note);
        note_item.set_field("title", "Purge child").unwrap();
        let note = studium_core::Note {
            id: studium_core::NoteId::new(),
            item_id: note_item.id,
            parent_item_id: Some(parent.id),
            title: "Purge child".into(),
            html: "<p>Child</p>".into(),
            plain_text: "Child".into(),
        };
        store
            .apply(LibraryCommand::CreateNote {
                item: note_item.clone(),
                note,
            })
            .unwrap();
        assert!(store.delete_item_permanently(parent.id).is_err());
        store
            .apply(LibraryCommand::TrashItem { item_id: parent.id })
            .unwrap();
        store
            .apply(LibraryCommand::DeleteItemPermanently { item_id: parent.id })
            .unwrap();
        assert!(store.item(parent.id).unwrap().is_none());
        assert!(store.item(note_item.id).unwrap().is_none());
        assert!(store.search("Purgeable", 10).unwrap().is_empty());
    }

    #[test]
    fn item_kind_changes_only_for_bibliographic_items() {
        let mut store = Store::in_memory().unwrap();
        let library = store.ensure_library("test").unwrap();
        let item = Item::new(library, ItemKind::JournalArticle);
        store.upsert_item(&item).unwrap();
        store
            .apply(LibraryCommand::ChangeItemKind {
                item_id: item.id,
                kind: ItemKind::Book,
            })
            .unwrap();
        assert_eq!(store.item(item.id).unwrap().unwrap().kind, ItemKind::Book);
        assert!(
            store
                .apply(LibraryCommand::ChangeItemKind {
                    item_id: item.id,
                    kind: ItemKind::Note,
                })
                .is_err()
        );
        let note = Item::new(library, ItemKind::Note);
        store.upsert_item(&note).unwrap();
        assert!(
            store
                .apply(LibraryCommand::ChangeItemKind {
                    item_id: note.id,
                    kind: ItemKind::Book,
                })
                .is_err()
        );
    }

    #[test]
    fn changing_item_kind_migrates_invalid_fields_into_extra() {
        let mut store = Store::in_memory().unwrap();
        let library = store.ensure_library("test").unwrap();
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Migration target").unwrap();
        item.set_field("publication", "Journal of Tests").unwrap();
        item.set_field("volume", "12").unwrap();
        item.set_field("issue", "3").unwrap();
        item.set_field("doi", "10.0000/test").unwrap();
        item.set_field("_risId", "provenance-key").unwrap();
        store.upsert_item(&item).unwrap();

        store
            .apply(LibraryCommand::ChangeItemKind {
                item_id: item.id,
                kind: ItemKind::Book,
            })
            .unwrap();
        let migrated = store.item(item.id).unwrap().unwrap();
        assert_eq!(migrated.kind, ItemKind::Book);
        assert!(
            migrated.fields.get("publication").is_none(),
            "journal-only field leaves its slot"
        );
        assert!(migrated.fields.get("volume").is_none());
        assert!(migrated.fields.get("issue").is_none());
        assert_eq!(
            migrated
                .fields
                .get("doi")
                .map(|value| value.as_text().to_owned()),
            Some("10.0000/test".to_owned()),
            "valid fields stay put"
        );
        assert_eq!(
            migrated
                .fields
                .get("_risId")
                .map(|value| value.as_text().to_owned()),
            Some("provenance-key".to_owned()),
            "internal provenance survives"
        );
        let extra = migrated
            .fields
            .get("extra")
            .map(|value| value.as_text().to_owned())
            .unwrap_or_default();
        assert!(extra.contains("publication: Journal of Tests"), "{extra}");
        assert!(extra.contains("volume: 12"), "{extra}");
        assert!(extra.contains("issue: 3"), "{extra}");

        // converting back keeps everything meaningful valid again without duplication
        store
            .apply(LibraryCommand::ChangeItemKind {
                item_id: item.id,
                kind: ItemKind::JournalArticle,
            })
            .unwrap();
        let reverted = store.item(item.id).unwrap().unwrap();
        let extra_after = reverted
            .fields
            .get("extra")
            .map(|value| value.as_text().to_owned())
            .unwrap_or_default();
        assert_eq!(extra_after, extra, "extra is stable when nothing moves");
    }

    #[test]
    fn child_notes_reorder_manually_within_parent() {
        let mut store = Store::in_memory().unwrap();
        let library = store.ensure_library("test").unwrap();
        let parent = Item::new(library, ItemKind::JournalArticle);
        store.upsert_item(&parent).unwrap();
        let mut ids = Vec::new();
        for title in ["Alpha", "Beta", "Gamma"] {
            let item = Item::new(library, ItemKind::Note);
            store.upsert_item(&item).unwrap();
            store
                .apply(LibraryCommand::CreateNote {
                    item: item.clone(),
                    note: studium_core::Note {
                        id: studium_core::NoteId::new(),
                        item_id: item.id,
                        parent_item_id: Some(parent.id),
                        title: title.into(),
                        html: format!("<p>{title}</p>"),
                        plain_text: title.into(),
                    },
                })
                .unwrap();
            ids.push(item.id);
        }
        let order = |store: &Store| {
            store
                .notes_for_item(parent.id)
                .unwrap()
                .iter()
                .map(|note| note.title.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(order(&store), vec!["Alpha", "Beta", "Gamma"]);

        // Beta moves up past Alpha
        assert!(store.move_child_note(parent.id, ids[1], -1).unwrap());
        assert_eq!(order(&store), vec!["Beta", "Alpha", "Gamma"]);

        // boundary: Beta is already first
        assert!(!store.move_child_note(parent.id, ids[1], -1).unwrap());
        assert_eq!(order(&store), vec!["Beta", "Alpha", "Gamma"]);

        // Gamma moves up past Alpha; ordering survives reopening
        assert!(store.move_child_note(parent.id, ids[2], -1).unwrap());
        assert_eq!(order(&store), vec!["Beta", "Gamma", "Alpha"]);
    }

    #[test]
    fn advanced_search_and_saved_search_round_trip() {
        let mut store = Store::in_memory().unwrap();
        let library = store.ensure_library("Test").unwrap();
        let mut rust = Item::new(library, ItemKind::JournalArticle);
        rust.set_field("title", "Rust memory safety").unwrap();
        rust.set_field("date", "2024").unwrap();
        rust.add_tag("systems").unwrap();
        let mut python = Item::new(library, ItemKind::JournalArticle);
        python.set_field("title", "Python memory safety").unwrap();
        python.set_field("date", "2020").unwrap();
        store.upsert_item(&rust).unwrap();
        store.upsert_item(&python).unwrap();

        let query = studium_core::AdvancedSearchQuery {
            join: studium_core::SearchJoinMode::All,
            clauses: vec![
                studium_core::SearchClause {
                    field: studium_core::SearchField::Title,
                    operator: studium_core::SearchOperator::Contains,
                    value: "memory".into(),
                },
                studium_core::SearchClause {
                    field: studium_core::SearchField::Date,
                    operator: studium_core::SearchOperator::BeginsWith,
                    value: "2024".into(),
                },
                studium_core::SearchClause {
                    field: studium_core::SearchField::Tag,
                    operator: studium_core::SearchOperator::Is,
                    value: "systems".into(),
                },
            ],
        };
        let results = store.advanced_search(&query, 10).unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].id, rust.id);

        let search = studium_core::SavedSearch {
            id: SavedSearchId::new(),
            library_id: library,
            name: "Recent systems memory".into(),
            query: query.clone(),
        };
        let event = store
            .apply(LibraryCommand::UpsertSavedSearch {
                search: search.clone(),
            })
            .unwrap();
        assert!(matches!(event, LibraryEvent::SavedSearchUpdated { .. }));
        assert_eq!(store.saved_search(search.id).unwrap(), Some(search.clone()));
        assert_eq!(store.saved_searches(library).unwrap(), vec![search.clone()]);
        store
            .apply(LibraryCommand::DeleteSavedSearch {
                search_id: search.id,
            })
            .unwrap();
        assert_eq!(store.saved_search(search.id).unwrap(), None);
    }

    #[test]
    fn collection_rename_and_delete_preserve_items_unless_requested() {
        let mut store = Store::in_memory().unwrap();
        let library = store.ensure_library("Test").unwrap();
        let root = store.create_collection(library, "Systems", None).unwrap();
        let child = store
            .create_collection(library, "Memory", Some(root))
            .unwrap();
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Paper").unwrap();
        store.upsert_item(&item).unwrap();
        store.add_item_to_collection(child, item.id).unwrap();

        let event = store
            .apply(LibraryCommand::RenameCollection {
                collection_id: root,
                name: "Renamed systems".into(),
            })
            .unwrap();
        assert!(matches!(event, LibraryEvent::CollectionUpdated { .. }));
        assert!(
            store
                .list_collections(library)
                .unwrap()
                .iter()
                .any(|collection| collection.name == "Renamed systems")
        );

        store
            .apply(LibraryCommand::DeleteCollection {
                collection_id: root,
                trash_items: false,
            })
            .unwrap();
        assert!(store.list_collections(library).unwrap().is_empty());
        assert!(!store.item(item.id).unwrap().unwrap().deleted);
    }

    #[test]
    fn collection_delete_with_items_moves_member_items_to_trash() {
        let mut store = Store::in_memory().unwrap();
        let library = store.ensure_library("Test").unwrap();
        let root = store.create_collection(library, "Systems", None).unwrap();
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Paper").unwrap();
        store.upsert_item(&item).unwrap();
        store.add_item_to_collection(root, item.id).unwrap();
        store
            .apply(LibraryCommand::DeleteCollection {
                collection_id: root,
                trash_items: true,
            })
            .unwrap();
        assert!(store.item(item.id).unwrap().unwrap().deleted);
        assert!(store.search("Paper", 10).unwrap().is_empty());
    }

    #[test]
    fn note_plain_text_is_indexed_and_reindexed_without_stale_text() {
        let mut store = Store::in_memory().unwrap();
        let library = store.ensure_library("Test").unwrap();
        let mut parent = Item::new(library, ItemKind::JournalArticle);
        parent.set_field("title", "Parent paper").unwrap();
        store.upsert_item(&parent).unwrap();
        let mut note_item = Item::new(library, ItemKind::Note);
        note_item.set_field("title", "Evidence").unwrap();
        let note = Note {
            id: studium_core::NoteId::new(),
            item_id: note_item.id,
            parent_item_id: Some(parent.id),
            title: "Evidence".into(),
            html: "<p>first phrase</p>".into(),
            plain_text: "first phrase".into(),
        };
        store.create_note(&note_item, &note).unwrap();
        assert!(
            store
                .search("extraordinary", 10)
                .unwrap()
                .iter()
                .all(|item| item.id != note_item.id)
        );
        let mut updated = note.clone();
        updated.plain_text = "extraordinary evidence".into();
        store.upsert_note(&updated).unwrap();
        assert!(
            store
                .search("extraordinary", 10)
                .unwrap()
                .iter()
                .any(|item| item.id == note_item.id)
        );
        assert!(
            store
                .search("phrase", 10)
                .unwrap()
                .iter()
                .all(|item| item.id != note_item.id)
        );
    }
    #[test]
    fn create_annotation_command_is_atomic() {
        let mut store = Store::in_memory().unwrap();
        let library = store.ensure_library("My Library").unwrap();
        let attachment = Item::new(library, ItemKind::Attachment);
        store.upsert_item(&attachment).unwrap();
        let annotation_item = Item::new(library, ItemKind::Annotation);
        let annotation = Annotation {
            id: annotation_item.id,
            attachment_item_id: attachment.id,
            kind: AnnotationKind::Text,
            page_label: "1".into(),
            sort_index: "00001".into(),
            position: serde_json::json!({"page": 0, "x": 10.0, "y": 20.0}),
            text: None,
            comment: None,
            color: "#f97316".into(),
        };
        store
            .apply(LibraryCommand::CreateAnnotation {
                item: annotation_item.clone(),
                annotation: annotation.clone(),
            })
            .unwrap();
        assert_eq!(
            store.item(annotation_item.id).unwrap().unwrap().kind,
            ItemKind::Annotation
        );
        assert_eq!(
            store
                .annotations_for_attachment(attachment.id)
                .unwrap()
                .len(),
            1
        );

        let mismatched_item = Item::new(library, ItemKind::Annotation);
        let mut mismatched = annotation.clone();
        mismatched.id = ItemId::new();
        assert!(
            store
                .apply(LibraryCommand::CreateAnnotation {
                    item: mismatched_item.clone(),
                    annotation: mismatched,
                })
                .is_err()
        );
        assert!(store.item(mismatched_item.id).unwrap().is_none());
    }

    #[test]
    fn merge_items_combines_metadata_children_collections_and_workspaces() {
        let mut store = Store::in_memory().unwrap();
        let library = store.ensure_library("Test").unwrap();
        let mut primary = Item::new(library, ItemKind::JournalArticle);
        primary.set_field("title", "Memory safety").unwrap();
        primary.set_field("date", "2024").unwrap();
        primary.creators.push(Creator::person("Ada", "Lovelace", 0));
        primary.add_tag("rust").unwrap();
        let mut duplicate = Item::new(library, ItemKind::JournalArticle);
        duplicate.set_field("title", "Memory safety").unwrap();
        duplicate.set_field("date", "2024").unwrap();
        duplicate.set_field("DOI", "10.1/memory").unwrap();
        duplicate
            .set_field("abstractNote", "Merged abstract")
            .unwrap();
        duplicate
            .creators
            .push(Creator::person("Ada", "Lovelace", 0));
        duplicate
            .creators
            .push(Creator::person("Grace", "Hopper", 1));
        duplicate.add_tag("memory").unwrap();
        store.upsert_item(&primary).unwrap();
        store.upsert_item(&duplicate).unwrap();

        let mut collection = Collection {
            id: CollectionId::new(),
            library_id: library,
            parent_id: None,
            name: "Systems".into(),
            item_ids: BTreeSet::new(),
        };
        collection.item_ids.insert(duplicate.id);
        store.upsert_collection(&collection).unwrap();

        let mut note_item = Item::new(library, ItemKind::Note);
        note_item.set_field("title", "Duplicate note").unwrap();
        store
            .apply(LibraryCommand::CreateNote {
                item: note_item.clone(),
                note: Note {
                    id: studium_core::NoteId::new(),
                    item_id: note_item.id,
                    parent_item_id: Some(duplicate.id),
                    title: "Duplicate note".into(),
                    html: "<p>Note</p>".into(),
                    plain_text: "Note".into(),
                },
            })
            .unwrap();

        let mut workspace = Workspace {
            id: WorkspaceId::new(),
            library_id: library,
            name: "Workspace".into(),
            questions: vec![],
            hypotheses: vec![],
            reading_queue: vec![],
            evidence_board: vec![],
            notes: BTreeSet::new(),
        };
        workspace.reading_queue.push(ReadingQueueEntry {
            item_id: primary.id,
            status: ReadingStatus::Reading,
            position: 0,
            priority: 1,
        });
        workspace.reading_queue.push(ReadingQueueEntry {
            item_id: duplicate.id,
            status: ReadingStatus::Queued,
            position: 1,
            priority: 1,
        });
        store.upsert_workspace(&workspace).unwrap();

        store.merge_items(primary.id, duplicate.id).unwrap();
        let merged = store.item(primary.id).unwrap().unwrap();
        assert!(store.item(duplicate.id).unwrap().unwrap().deleted);
        assert_eq!(merged.fields["DOI"].as_text(), "10.1/memory");
        assert_eq!(merged.fields["abstractNote"].as_text(), "Merged abstract");
        assert!(merged.tags.contains("rust"));
        assert!(merged.tags.contains("memory"));
        assert_eq!(merged.creators.len(), 2);
        assert_eq!(merged.creators[1].name.display(), "Hopper, Grace");
        let notes = store.notes_for_item(primary.id).unwrap();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].title, "Duplicate note");
        let collections = store.list_collections(library).unwrap();
        assert!(collections[0].item_ids.contains(&primary.id));
        assert!(collections[0].item_ids.contains(&duplicate.id));
        let workspaces = store.workspaces(library).unwrap();
        assert_eq!(workspaces[0].reading_queue.len(), 1);
        assert_eq!(workspaces[0].reading_queue[0].item_id, primary.id);
        assert!(
            store
                .search("Merged abstract", 10)
                .unwrap()
                .iter()
                .any(|item| item.id == primary.id)
        );
    }

    #[test]
    fn merge_items_honors_explicit_field_overrides() {
        let mut store = Store::in_memory().unwrap();
        let library = store.ensure_library("Test").unwrap();
        let mut primary = Item::new(library, ItemKind::JournalArticle);
        primary.set_field("title", "Primary title").unwrap();
        let mut duplicate = Item::new(library, ItemKind::JournalArticle);
        duplicate.set_field("title", "Duplicate title").unwrap();
        duplicate.set_field("DOI", "10.1/duplicate").unwrap();
        store.upsert_item(&primary).unwrap();
        store.upsert_item(&duplicate).unwrap();
        let overrides = [
            (
                "title".to_owned(),
                MetadataValue::Text("Duplicate title".into()),
            ),
            ("DOI".to_owned(), MetadataValue::Text(String::new())),
        ]
        .into_iter()
        .collect();
        store
            .merge_items_with_field_overrides(primary.id, duplicate.id, overrides)
            .unwrap();
        let merged = store.item(primary.id).unwrap().unwrap();
        assert_eq!(merged.fields["title"].as_text(), "Duplicate title");
        assert!(!merged.fields.contains_key("DOI"));
    }

    #[test]
    fn gc_orphaned_files_removes_only_unreferenced_managed_files() {
        let dir = std::env::temp_dir().join(format!("studium-gc-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("test.sqlite");
        let mut store = Store::open(&db_path).unwrap();
        let library = store.ensure_library("Test").unwrap();
        let files_dir = store.files_dir();
        std::fs::create_dir_all(&files_dir).unwrap();

        let referenced = files_dir.join("key1-referenced.pdf");
        std::fs::write(&referenced, b"pdf").unwrap();
        let orphan = files_dir.join("key2-orphan.pdf");
        std::fs::write(&orphan, b"pdf").unwrap();

        let parent = Item::new(library, ItemKind::JournalArticle);
        store.upsert_item(&parent).unwrap();
        let mut backing = Item::new(library, ItemKind::Attachment);
        backing.set_field("title", "referenced").unwrap();
        let attachment = Attachment {
            id: AttachmentId::new(),
            item_id: backing.id,
            parent_item_id: Some(parent.id),
            link_mode: AttachmentLinkMode::ImportedFile,
            content_type: "application/pdf".into(),
            path: referenced.to_string_lossy().into_owned(),
            content_hash: None,
            title: "referenced".into(),
        };
        store
            .create_attachment(&parent, &backing, &attachment)
            .unwrap();

        assert_eq!(store.gc_orphaned_files().unwrap(), 1);
        assert!(referenced.is_file(), "referenced file survives");
        assert!(!orphan.exists(), "orphan removed");
        assert_eq!(store.gc_orphaned_files().unwrap(), 0, "idempotent");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn merge_items_merges_matching_pdf_attachments_and_annotations() {
        let mut store = Store::in_memory().unwrap();
        let library = store.ensure_library("Test").unwrap();
        let mut primary = Item::new(library, ItemKind::JournalArticle);
        primary.set_field("title", "Memory safety").unwrap();
        let mut duplicate = Item::new(library, ItemKind::JournalArticle);
        duplicate.set_field("title", "Memory safety").unwrap();
        store.upsert_item(&primary).unwrap();
        store.upsert_item(&duplicate).unwrap();

        let attachment_pair = |parent: &Item, title: &str| {
            let mut backing = Item::new(library, ItemKind::Attachment);
            backing.set_field("title", title).unwrap();
            let attachment = Attachment {
                id: AttachmentId::new(),
                item_id: backing.id,
                parent_item_id: Some(parent.id),
                link_mode: AttachmentLinkMode::ImportedFile,
                content_type: "application/pdf".into(),
                path: format!("/tmp/{title}.pdf"),
                content_hash: Some("same-sha256".into()),
                title: title.into(),
            };
            (backing, attachment)
        };
        let (primary_attachment_item, primary_attachment) =
            attachment_pair(&primary, "primary.pdf");
        store
            .create_attachment(&primary, &primary_attachment_item, &primary_attachment)
            .unwrap();
        let (duplicate_attachment_item, duplicate_attachment) =
            attachment_pair(&duplicate, "duplicate.pdf");
        store
            .create_attachment(
                &duplicate,
                &duplicate_attachment_item,
                &duplicate_attachment,
            )
            .unwrap();

        let annotation_item = Item::new(library, ItemKind::Annotation);
        let annotation = Annotation {
            id: annotation_item.id,
            attachment_item_id: duplicate_attachment_item.id,
            kind: AnnotationKind::Highlight,
            page_label: "1".into(),
            sort_index: "00001".into(),
            position: serde_json::json!({"page": 0, "rects": []}),
            text: Some("important".into()),
            comment: None,
            color: "#ffd400".into(),
        };
        store
            .apply(LibraryCommand::CreateAnnotation {
                item: annotation_item,
                annotation,
            })
            .unwrap();
        store
            .upsert_reader_view_state(ReaderViewState {
                attachment_item_id: duplicate_attachment_item.id,
                page: 7,
                zoom: 1.5,
                scroll_mode: studium_core::ReaderScrollMode::Paginated,
                last_ink_annotation_id: None,
                last_ink_epoch_ms: None,
                fit_mode: None,
            })
            .unwrap();

        store.merge_items(primary.id, duplicate.id).unwrap();
        assert!(
            store
                .item(duplicate_attachment_item.id)
                .unwrap()
                .unwrap()
                .deleted
        );
        assert_eq!(
            store
                .annotations_for_attachment(primary_attachment_item.id)
                .unwrap()
                .len(),
            1
        );
        assert!(
            store
                .annotations_for_attachment(duplicate_attachment_item.id)
                .unwrap()
                .is_empty()
        );
        let view_state = store
            .reader_view_state(primary_attachment_item.id)
            .unwrap()
            .unwrap();
        assert_eq!(view_state.page, 7);
        assert_eq!(view_state.zoom, 1.5);
        assert!(
            store
                .reader_view_state(duplicate_attachment_item.id)
                .unwrap()
                .is_none()
        );
        assert_eq!(store.attachments_for_item(primary.id).unwrap().len(), 2);
    }

    #[test]
    fn sync_dirty_tracking_marks_and_clears() {
        let mut store = Store::in_memory().unwrap();
        let library = LibraryId::new();
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Syncable").unwrap();
        store.upsert_item(&item).unwrap();
        assert_eq!(
            store.unsynced_items(library).unwrap().len(),
            1,
            "new items start dirty"
        );

        store
            .mark_objects_synced("item", &[(item.id.to_string(), 42)])
            .unwrap();
        assert!(
            store.unsynced_items(library).unwrap().is_empty(),
            "push clears the dirty flag"
        );

        store
            .apply(LibraryCommand::UpdateItemFields {
                item_id: item.id,
                fields: [("title".to_owned(), MetadataValue::Text("Edited".to_owned()))]
                    .into_iter()
                    .collect(),
            })
            .unwrap();
        assert_eq!(
            store.unsynced_items(library).unwrap().len(),
            1,
            "edits dirty the item again"
        );

        // version is readable through the row
        let version: i64 = store
            .conn
            .query_row(
                "SELECT version FROM items WHERE id = ?1",
                params![item.id.to_string()],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(version, 42, "server version persists");

        store
            .record_sync_deletion("item", &item.id.to_string(), 50)
            .unwrap();
        assert_eq!(
            store.sync_deletions_since(40).unwrap(),
            vec![("item".to_owned(), item.id.to_string())],
            "tombstones query by version"
        );
        assert!(
            store.sync_deletions_since(50).unwrap().is_empty(),
            "already-seen tombstones excluded"
        );
    }
}
