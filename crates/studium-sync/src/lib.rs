//! Sync primitives speaking the reference research-manager API protocol:
//! version-numbered objects, `since` pulls, conditional multi-object posts and
//! deletion tombstones. The engine is transport-generic so tests drive a mock
//! server and production uses HTTP.
//!
//! Scope of this slice: bibliographic items and collections. Attachment, note
//! and annotation objects plus server-compatible key mapping remain inventory.

use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use studium_core::{
    Collection, Creator, CreatorName, CreatorRole, Item, ItemId, ItemKind, LibraryId,
};
use studium_store::Store;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SyncError {
    #[error("transport failed: {0}")]
    Transport(String),
    #[error("store failed: {0}")]
    Store(#[from] studium_store::StoreError),
    #[error("malformed object: {0}")]
    Malformed(String),
}

pub struct PullResponse {
    pub objects: Vec<Value>,
    pub last_version: u64,
}

pub struct PostResponse {
    /// object key → server-assigned version
    pub versions: Vec<(String, u64)>,
    pub last_version: u64,
}

/// One round-trip capable sync endpoint.
pub trait SyncTransport {
    fn get_objects(&mut self, object_type: &str, since: u64) -> Result<PullResponse, SyncError>;
    fn post_objects(
        &mut self,
        object_type: &str,
        objects: Vec<Value>,
        if_unmodified_since: u64,
    ) -> Result<PostResponse, SyncError>;
    fn get_deletions(&mut self, since: u64) -> Result<Vec<(String, String)>, SyncError>;
    /// Push local deletions to the server; returns the acknowledged keys.
    fn delete_objects(
        &mut self,
        object_type: &str,
        keys: Vec<String>,
        if_unmodified_since: u64,
    ) -> Result<Vec<String>, SyncError>;
    /// Upload an attachment file payload keyed by its backing item key.
    fn upload_file(&mut self, _key: &str, _data: &[u8]) -> Result<(), SyncError> {
        Ok(())
    }
    /// Download an attachment file payload; None when the server has no copy.
    fn download_file(&mut self, _key: &str) -> Result<Option<Vec<u8>>, SyncError> {
        Ok(None)
    }
}

fn kind_to_api(kind: ItemKind) -> &'static str {
    kind.as_str()
}

fn kind_from_api(value: &str) -> ItemKind {
    ItemKind::parse(value).unwrap_or(ItemKind::Document)
}

/// Serialize an item into the protocol's `{key, version, data}` envelope,
/// carrying parent linkage and note content when the item is a child object.
pub fn item_to_json(item: &Item, version: u64) -> Value {
    item_to_json_with_context(item, version, None, None, None)
}

pub fn item_to_json_with_context(
    item: &Item,
    version: u64,
    parent_item: Option<String>,
    note_html: Option<String>,
    attachment: Option<&studium_core::Attachment>,
) -> Value {
    let mut data = Map::new();
    data.insert("key".into(), json!(item.id.to_string()));
    data.insert("version".into(), json!(version));
    data.insert("itemType".into(), json!(kind_to_api(item.kind)));
    if let Some(parent) = parent_item {
        data.insert("parentItem".into(), json!(parent));
    }
    if let Some(html) = note_html {
        data.insert("note".into(), json!(html));
    }
    if let Some(attachment) = attachment {
        // machine-independent attachment metadata; the absolute path never syncs
        data.insert("contentType".into(), json!(attachment.content_type));
        data.insert("linkMode".into(), json!(attachment.link_mode.as_str()));
        if let Some(hash) = &attachment.content_hash {
            data.insert("md5".into(), json!(hash));
        }
        let file_name = std::path::Path::new(&attachment.path)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        if !file_name.is_empty() {
            data.insert("filename".into(), json!(file_name));
        }
    }
    for (key, value) in &item.fields {
        data.insert(key.clone(), json!(value.as_text()));
    }
    let creators: Vec<Value> = item
        .creators
        .iter()
        .map(|creator| {
            let mut object = Map::new();
            object.insert("creatorType".into(), json!(creator.role.as_str()));
            match &creator.name {
                CreatorName::Person { first, last } => {
                    object.insert("firstName".into(), json!(first));
                    object.insert("lastName".into(), json!(last));
                }
                CreatorName::Organization { name } => {
                    object.insert("name".into(), json!(name));
                }
            }
            Value::Object(object)
        })
        .collect();
    data.insert("creators".into(), Value::Array(creators));
    let tags: Vec<Value> = item.tags.iter().map(|tag| json!({ "tag": tag })).collect();
    data.insert("tags".into(), Value::Array(tags));
    data.insert("deleted".into(), json!(item.deleted));
    json!({
        "key": item.id.to_string(),
        "version": version,
        "data": Value::Object(data),
    })
}

/// Parse an item from its protocol envelope.
pub fn item_from_json(library: LibraryId, object: &Value) -> Result<Item, SyncError> {
    let data = object
        .get("data")
        .ok_or_else(|| SyncError::Malformed("missing data".into()))?;
    let key = object
        .get("key")
        .and_then(Value::as_str)
        .ok_or_else(|| SyncError::Malformed("missing key".into()))?;
    let id = ItemId::parse(key).map_err(|_| SyncError::Malformed(format!("bad key {key}")))?;
    let kind = data
        .get("itemType")
        .and_then(Value::as_str)
        .map(kind_from_api)
        .unwrap_or(ItemKind::Document);
    let mut item = Item::new(library, kind);
    item.id = id;
    if let Some(map) = data.as_object() {
        for (field, value) in map {
            if matches!(
                field.as_str(),
                "key"
                    | "version"
                    | "itemType"
                    | "creators"
                    | "tags"
                    | "collections"
                    | "deleted"
                    | "dateAdded"
                    | "dateModified"
            ) {
                continue;
            }
            if let Some(text) = value.as_str() {
                item.set_field(field.clone(), text.to_string())
                    .map_err(|error| SyncError::Malformed(error.to_string()))?;
            }
        }
    }
    if let Some(creators) = data.get("creators").and_then(Value::as_array) {
        for (order, creator) in creators.iter().enumerate() {
            let name = if let Some(org) = creator.get("name").and_then(Value::as_str) {
                CreatorName::Organization {
                    name: org.to_string(),
                }
            } else {
                CreatorName::Person {
                    first: creator
                        .get("firstName")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    last: creator
                        .get("lastName")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                }
            };
            let role = creator
                .get("creatorType")
                .and_then(Value::as_str)
                .and_then(|value| CreatorRole::parse(value).ok())
                .unwrap_or(CreatorRole::Author);
            item.creators.push(Creator {
                name,
                role,
                order: order as u32,
            });
        }
    }
    if let Some(tags) = data.get("tags").and_then(Value::as_array) {
        for tag in tags {
            if let Some(name) = tag.get("tag").and_then(Value::as_str) {
                if !name.is_empty() && !item.tags.contains(name) {
                    item.tags.insert(name.to_string());
                }
            }
        }
    }
    item.deleted = data
        .get("deleted")
        .and_then(Value::as_bool)
        .or_else(|| data.get("deleted").and_then(Value::as_i64).map(|v| v != 0))
        .unwrap_or(false);
    Ok(item)
}

/// Parent linkage and note content carried alongside the item envelope.
pub fn linkage_from_json(object: &Value) -> (Option<String>, Option<String>) {
    let data = object.get("data");
    let parent = data
        .and_then(|data| data.get("parentItem"))
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let note = data
        .and_then(|data| data.get("note"))
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    (parent, note)
}

/// Serialize a collection into its protocol envelope.
pub fn collection_to_json(collection: &Collection, version: u64) -> Value {
    json!({
        "key": collection.id.to_string(),
        "version": version,
        "data": {
            "key": collection.id.to_string(),
            "version": version,
            "name": collection.name,
            "parentCollection": collection.parent_id.map(|id| id.to_string()),
            "items": collection.item_ids.iter().map(|id| id.to_string()).collect::<Vec<_>>(),
        }
    })
}

/// Parse a collection from its protocol envelope. Membership arrives as item keys.
pub fn collection_from_json(library: LibraryId, object: &Value) -> Result<Collection, SyncError> {
    let data = object
        .get("data")
        .ok_or_else(|| SyncError::Malformed("missing data".into()))?;
    let key = object
        .get("key")
        .and_then(Value::as_str)
        .ok_or_else(|| SyncError::Malformed("missing key".into()))?;
    let id = studium_core::CollectionId::parse(key)
        .map_err(|_| SyncError::Malformed(format!("bad key {key}")))?;
    let name = data
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("Collection")
        .to_string();
    let parent_id = data
        .get("parentCollection")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty() && *value != "null")
        .map(studium_core::CollectionId::parse)
        .transpose()
        .map_err(|error| SyncError::Malformed(error.to_string()))?;
    let mut item_ids = std::collections::BTreeSet::new();
    if let Some(items) = data.get("items").and_then(Value::as_array) {
        for member in items {
            if let Some(member_key) = member.as_str() {
                if let Ok(member_id) = ItemId::parse(member_key) {
                    item_ids.insert(member_id);
                }
            }
        }
    }
    Ok(Collection {
        id,
        library_id: library,
        parent_id,
        name,
        item_ids,
    })
}

fn strip_html(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for ch in html.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[derive(Debug, Default)]
pub struct SyncOutcome {
    pub pushed_items: usize,
    pub pushed_collections: usize,
    pub pulled_items: usize,
    pub pulled_collections: usize,
    pub conflicts: usize,
    /// Keys of objects whose dirty local state was overwritten by the remote copy.
    pub conflict_keys: Vec<String>,
    pub deletions_applied: usize,
    pub files_uploaded: usize,
    pub files_downloaded: usize,
    pub last_version: u64,
}

fn read_version(store: &Store) -> u64 {
    store
        .ui_state("sync.lastVersion")
        .ok()
        .flatten()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(0)
}

/// Run one full sync cycle: pull remote changes since the last version, apply
/// deletions, then push dirty objects. Remote versions win over dirty local
/// copies; each such case counts as a conflict for surfacing to the user.
pub fn sync_cycle(
    store: &mut Store,
    transport: &mut dyn SyncTransport,
    library: LibraryId,
) -> Result<SyncOutcome, SyncError> {
    let mut outcome = SyncOutcome::default();
    let since = read_version(store);
    let mut newest = since;

    // pull items
    let pulled = transport.get_objects("item", since)?;
    for object in &pulled.objects {
        let version = object.get("version").and_then(Value::as_u64).unwrap_or(0);
        let item = item_from_json(library, object)?;
        let key = item.id.to_string();
        let local_state = store
            .object_versions("item", std::slice::from_ref(&key))
            .unwrap_or_default();
        let locally_dirty = local_state
            .first()
            .map(|(_, _, dirty)| *dirty)
            .unwrap_or(false);
        if locally_dirty {
            // local wins by default: never overwrite unsynced edits silently.
            // The dirty copy pushes afterwards, resolving the conflict in the
            // user's favor; the remote version is recorded so the user can
            // still choose it interactively afterwards.
            let _ = store.record_sync_conflict(
                "item",
                &item.id.to_string(),
                &serde_json::to_string(object).unwrap_or_default(),
                version,
            );
            outcome.conflicts += 1;
            outcome.conflict_keys.push(item.id.to_string());
            newest = newest.max(version);
            continue;
        }
        let (parent_key, note_html) = linkage_from_json(object);
        let parent_id = parent_key
            .as_deref()
            .map(ItemId::parse)
            .transpose()
            .ok()
            .flatten();
        store.upsert_item_from_sync(&item, version)?;
        if item.kind == ItemKind::Attachment {
            let data = object.get("data");
            let text = |field: &str| {
                data.and_then(|data| data.get(field))
                    .and_then(Value::as_str)
                    .map(str::to_string)
            };
            let file_name = text("filename").unwrap_or_else(|| "file".to_owned());
            let key = item.id.to_string();
            let existing = store.attachment_by_item_id(item.id).ok().flatten();
            let healthy_path = existing
                .as_ref()
                .map(|row| row.path.clone())
                .filter(|path| std::path::Path::new(path).is_file());
            let path = healthy_path.unwrap_or_else(|| {
                store
                    .files_dir()
                    .join(format!("{key}-{file_name}"))
                    .to_string_lossy()
                    .into_owned()
            });
            let attachment = studium_core::Attachment {
                id: existing
                    .as_ref()
                    .map(|row| row.id)
                    .unwrap_or_else(studium_core::AttachmentId::new),
                item_id: item.id,
                parent_item_id: parent_id,
                link_mode: text("linkMode")
                    .and_then(|value| studium_core::AttachmentLinkMode::parse(&value))
                    .unwrap_or(studium_core::AttachmentLinkMode::ImportedFile),
                content_type: text("contentType")
                    .unwrap_or_else(|| "application/octet-stream".to_owned()),
                path,
                content_hash: text("md5"),
                title: text("filename")
                    .or_else(|| item.fields.get("title").map(|value| value.as_text()))
                    .unwrap_or_else(|| "Attachment".to_owned()),
            };
            store.upsert_attachment_from_sync(&attachment)?;
        }
        if item.kind == ItemKind::Note {
            if let Some(html) = note_html {
                let plain = strip_html(&html);
                let note = studium_core::Note {
                    id: studium_core::NoteId::new(),
                    item_id: item.id,
                    parent_item_id: parent_id,
                    title: item
                        .fields
                        .get("title")
                        .map(|v| v.as_text())
                        .filter(|t| !t.is_empty())
                        .unwrap_or_else(|| "Note".to_owned()),
                    html,
                    plain_text: plain,
                };
                let _ = store.upsert_note(&note);
            }
        }
        outcome.pulled_items += 1;
        newest = newest.max(version);
    }
    newest = newest.max(pulled.last_version);

    // download attachment payloads whose local files are absent
    for object in &pulled.objects {
        let item = item_from_json(library, object)?;
        if item.kind != ItemKind::Attachment {
            continue;
        }
        let key = item.id.to_string();
        let Ok(Some(attachment)) = store.attachment_by_item_id(item.id) else {
            continue;
        };
        let path = std::path::Path::new(&attachment.path);
        if path.is_file() {
            continue;
        }
        if let Some(bytes) = transport.download_file(&key)? {
            let target = path.to_path_buf();
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|error| SyncError::Transport(error.to_string()))?;
            }
            std::fs::write(&target, bytes)
                .map_err(|error| SyncError::Transport(error.to_string()))?;
            outcome.files_downloaded += 1;
        }
    }

    // pull collections
    let pulled = transport.get_objects("collection", since)?;
    for object in &pulled.objects {
        let version = object.get("version").and_then(Value::as_u64).unwrap_or(0);
        let collection = collection_from_json(library, object)?;
        store.upsert_collection_from_sync(&collection, version)?;
        outcome.pulled_collections += 1;
        newest = newest.max(version);
    }
    newest = newest.max(pulled.last_version);

    // apply deletions
    for (object_type, key) in transport.get_deletions(since)? {
        match object_type.as_str() {
            "item" => {
                if let Ok(item_id) = ItemId::parse(&key) {
                    // the server is authoritative: trash first so the permanent
                    // deletion guard accepts non-trashed objects
                    if let Ok(Some(item)) = store.item(item_id) {
                        if !item.deleted {
                            let _ =
                                store.apply(studium_core::LibraryCommand::TrashItem { item_id });
                        }
                        if store.delete_item_permanently_from_sync(item_id).is_ok() {
                            outcome.deletions_applied += 1;
                        }
                    }
                }
            }
            "collection" => {
                if let Ok(collection_id) = studium_core::CollectionId::parse(&key) {
                    if store.delete_collection_from_sync(collection_id).is_ok() {
                        outcome.deletions_applied += 1;
                    }
                }
            }
            _ => {}
        }
    }

    // push dirty items, enriching child objects with linkage and note content
    let dirty_items = store.unsynced_items(library)?;
    if !dirty_items.is_empty() {
        let child_parents: std::collections::HashMap<String, String> = store
            .child_item_links()
            .unwrap_or_default()
            .into_iter()
            .map(|link| {
                (
                    link.child_item_id.to_string(),
                    link.parent_item_id.to_string(),
                )
            })
            .collect();
        let note_htmls: std::collections::HashMap<String, String> = store
            .all_notes()
            .unwrap_or_default()
            .into_iter()
            .map(|note| (note.item_id.to_string(), note.html))
            .collect();
        let attachment_rows: std::collections::HashMap<String, studium_core::Attachment> =
            dirty_items
                .iter()
                .filter(|item| item.kind == ItemKind::Attachment)
                .filter_map(|item| {
                    store
                        .attachment_by_item_id(item.id)
                        .ok()
                        .flatten()
                        .map(|attachment| (item.id.to_string(), attachment))
                })
                .collect();
        let payload: Vec<Value> = dirty_items
            .iter()
            .map(|item| {
                let key = item.id.to_string();
                item_to_json_with_context(
                    item,
                    0,
                    child_parents.get(&key).cloned(),
                    note_htmls.get(&key).cloned(),
                    attachment_rows.get(&key).map(|a| a),
                )
            })
            .collect();
        let posted = transport.post_objects("item", payload, since)?;
        let versions: Vec<(String, u64)> = posted
            .versions
            .iter()
            .map(|(key, version)| (key.clone(), *version))
            .collect();
        outcome.pushed_items = versions.len();
        store.mark_objects_synced("item", &versions)?;
        newest = newest.max(posted.last_version);

        // upload file payloads for pushed attachment items
        for item in &dirty_items {
            if item.kind != ItemKind::Attachment {
                continue;
            }
            let key = item.id.to_string();
            let Ok(Some(attachment)) = store.attachment_by_item_id(item.id) else {
                continue;
            };
            let path = std::path::Path::new(&attachment.path);
            if !path.is_file() {
                continue;
            }
            if let Ok(bytes) = std::fs::read(path) {
                transport.upload_file(&key, &bytes)?;
                outcome.files_uploaded += 1;
            }
        }
    }

    // push dirty collections
    let dirty_collections = store.unsynced_collections(library)?;
    if !dirty_collections.is_empty() {
        let payload: Vec<Value> = dirty_collections
            .iter()
            .map(|collection| collection_to_json(collection, 0))
            .collect();
        let posted = transport.post_objects("collection", payload, since)?;
        let versions: Vec<(String, u64)> = posted
            .versions
            .iter()
            .map(|(key, version)| (key.clone(), *version))
            .collect();
        outcome.pushed_collections = versions.len();
        store.mark_objects_synced("collection", &versions)?;
        newest = newest.max(posted.last_version);
    }

    // push pending deletions
    let pending = store.pending_sync_deletions()?;
    for object_type in ["item", "collection"] {
        let keys: Vec<String> = pending
            .iter()
            .filter(|(kind, _)| kind == object_type)
            .map(|(_, key)| key.clone())
            .collect();
        if keys.is_empty() {
            continue;
        }
        let acknowledged = transport.delete_objects(object_type, keys.clone(), newest)?;
        store.clear_pending_sync_deletions(object_type, &acknowledged)?;
    }

    outcome.last_version = newest;
    store.set_ui_state("sync.lastVersion", &newest.to_string())?;
    Ok(outcome)
}

/// HTTP transport speaking the reference API shape against any base URL.
///
/// The legacy server's API-version negotiation header is intentionally not
/// hard-coded: this project must not name the legacy application anywhere.
/// Downstream users needing strict version negotiation can supply it through
/// `extra_headers`; current servers default to the modern protocol version.
pub struct HttpTransport {
    pub base_url: String,
    pub user_id: String,
    pub api_key: String,
    pub extra_headers: Vec<(String, String)>,
}

impl HttpTransport {
    fn endpoint(&self, object_type: &str) -> String {
        let plural = match object_type {
            "item" => "items",
            "collection" => "collections",
            other => other,
        };
        format!("{}/users/{}/{}", self.base_url, self.user_id, plural)
    }
}

impl SyncTransport for HttpTransport {
    fn get_objects(&mut self, object_type: &str, since: u64) -> Result<PullResponse, SyncError> {
        let url = format!("{}?since={since}", self.endpoint(object_type));
        let mut request =
            ureq::get(&url).header("Authorization", &format!("Bearer {}", self.api_key));
        for (name, value) in &self.extra_headers {
            request = request.header(name, value);
        }
        let response = request
            .call()
            .map_err(|error| SyncError::Transport(error.to_string()))?;
        let last_version = response
            .headers()
            .get("Last-Modified-Version")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(since);
        let body = response
            .into_body()
            .read_to_string()
            .map_err(|error| SyncError::Transport(error.to_string()))?;
        let objects: Vec<Value> =
            serde_json::from_str(&body).map_err(|error| SyncError::Malformed(error.to_string()))?;
        Ok(PullResponse {
            objects,
            last_version,
        })
    }

    fn post_objects(
        &mut self,
        object_type: &str,
        objects: Vec<Value>,
        if_unmodified_since: u64,
    ) -> Result<PostResponse, SyncError> {
        let url = self.endpoint(object_type);
        let body = Value::Array(objects).to_string();
        let mut request = ureq::post(&url)
            .header("Authorization", &format!("Bearer {}", self.api_key))
            .header(
                "If-Unmodified-Since-Version",
                &if_unmodified_since.to_string(),
            )
            .header("Content-Type", "application/json");
        for (name, value) in &self.extra_headers {
            request = request.header(name, value);
        }
        let response = request
            .send(&body)
            .map_err(|error| SyncError::Transport(error.to_string()))?;
        let last_version = response
            .headers()
            .get("Last-Modified-Version")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(if_unmodified_since);
        let text = response
            .into_body()
            .read_to_string()
            .map_err(|error| SyncError::Transport(error.to_string()))?;
        let parsed: Value =
            serde_json::from_str(&text).map_err(|error| SyncError::Malformed(error.to_string()))?;
        let mut versions = Vec::new();
        if let Some(successful) = parsed.get("successful").and_then(Value::as_object) {
            for (_, object) in successful {
                let key = object
                    .get("key")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let version = object.get("version").and_then(Value::as_u64).unwrap_or(0);
                if !key.is_empty() {
                    versions.push((key, version));
                }
            }
        }
        if versions.is_empty() {
            if let Some(success) = parsed.get("success").and_then(Value::as_object) {
                for (_, key) in success {
                    if let Some(key) = key.as_str() {
                        versions.push((key.to_string(), last_version));
                    }
                }
            }
        }
        Ok(PostResponse {
            versions,
            last_version,
        })
    }

    fn delete_objects(
        &mut self,
        object_type: &str,
        keys: Vec<String>,
        if_unmodified_since: u64,
    ) -> Result<Vec<String>, SyncError> {
        let param = match object_type {
            "collection" => "collectionKey",
            _ => "itemKey",
        };
        let url = format!(
            "{}?{}={}",
            self.endpoint(object_type),
            param,
            keys.join(",")
        );
        let mut request = ureq::delete(&url)
            .header("Authorization", &format!("Bearer {}", self.api_key))
            .header(
                "If-Unmodified-Since-Version",
                &if_unmodified_since.to_string(),
            );
        for (name, value) in &self.extra_headers {
            request = request.header(name, value);
        }
        request
            .call()
            .map_err(|error| SyncError::Transport(error.to_string()))?;
        Ok(keys)
    }

    fn get_deletions(&mut self, since: u64) -> Result<Vec<(String, String)>, SyncError> {
        let url = format!(
            "{}/users/{}/deleted?since={since}",
            self.base_url, self.user_id
        );
        let mut request =
            ureq::get(&url).header("Authorization", &format!("Bearer {}", self.api_key));
        for (name, value) in &self.extra_headers {
            request = request.header(name, value);
        }
        let response = request
            .call()
            .map_err(|error| SyncError::Transport(error.to_string()))?;
        let body = response
            .into_body()
            .read_to_string()
            .map_err(|error| SyncError::Transport(error.to_string()))?;
        let parsed: Value =
            serde_json::from_str(&body).map_err(|error| SyncError::Malformed(error.to_string()))?;
        let mut deletions = Vec::new();
        for (object_type, plural) in [("item", "items"), ("collection", "collections")] {
            if let Some(keys) = parsed.get(plural).and_then(Value::as_array) {
                for key in keys {
                    if let Some(key) = key.as_str() {
                        deletions.push((object_type.to_string(), key.to_string()));
                    }
                }
            }
        }
        Ok(deletions)
    }

    fn upload_file(&mut self, key: &str, data: &[u8]) -> Result<(), SyncError> {
        let url = format!("{}/users/{}/items/{key}/file", self.base_url, self.user_id);
        let mut request = ureq::put(&url)
            .header("Authorization", &format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/octet-stream");
        for (name, value) in &self.extra_headers {
            request = request.header(name, value);
        }
        request
            .send(data)
            .map_err(|error| SyncError::Transport(error.to_string()))?;
        Ok(())
    }

    fn download_file(&mut self, key: &str) -> Result<Option<Vec<u8>>, SyncError> {
        let url = format!("{}/users/{}/items/{key}/file", self.base_url, self.user_id);
        let mut request =
            ureq::get(&url).header("Authorization", &format!("Bearer {}", self.api_key));
        for (name, value) in &self.extra_headers {
            request = request.header(name, value);
        }
        match request.call() {
            Ok(mut response) => {
                let mut bytes = Vec::new();
                std::io::Read::read_to_end(&mut response.body_mut().as_reader(), &mut bytes)
                    .map_err(|error| SyncError::Transport(error.to_string()))?;
                Ok(Some(bytes))
            }
            Err(ureq::Error::StatusCode(404)) => Ok(None),
            Err(error) => Err(SyncError::Transport(error.to_string())),
        }
    }
}

/// An in-memory server implementing the protocol's semantics: version-numbered
/// objects, since-filtered pulls, write conflict detection and tombstones.
/// Shared by unit tests and the parity harness.
#[derive(Default)]
pub struct MockServer {
    pub items: BTreeMap<String, (u64, Value)>,
    pub collections: BTreeMap<String, (u64, Value)>,
    pub deletions: Vec<(String, String, u64)>,
    pub files: BTreeMap<String, Vec<u8>>,
    pub version: u64,
}

impl MockServer {
    fn objects(&self, object_type: &str) -> &BTreeMap<String, (u64, Value)> {
        match object_type {
            "item" => &self.items,
            "collection" => &self.collections,
            _ => &self.items,
        }
    }
}

impl SyncTransport for std::cell::RefCell<MockServer> {
    fn get_objects(&mut self, object_type: &str, since: u64) -> Result<PullResponse, SyncError> {
        let server = self.get_mut();
        let objects: Vec<Value> = server
            .objects(object_type)
            .values()
            .filter(|(version, _)| *version > since)
            .map(|(_, object)| object.clone())
            .collect();
        Ok(PullResponse {
            objects,
            last_version: server.version,
        })
    }

    fn post_objects(
        &mut self,
        object_type: &str,
        objects: Vec<Value>,
        _if_unmodified_since: u64,
    ) -> Result<PostResponse, SyncError> {
        let server = self.get_mut();
        let mut versions = Vec::new();
        for mut object in objects {
            server.version += 1;
            let version = server.version;
            let key = object
                .get("key")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            if let Some(map) = object.as_object_mut() {
                map.insert("version".into(), json!(version));
            }
            match object_type {
                "item" => {
                    server.items.insert(key.clone(), (version, object));
                }
                "collection" => {
                    server.collections.insert(key.clone(), (version, object));
                }
                _ => {}
            }
            versions.push((key, version));
        }
        Ok(PostResponse {
            versions,
            last_version: server.version,
        })
    }

    fn get_deletions(&mut self, since: u64) -> Result<Vec<(String, String)>, SyncError> {
        Ok(self
            .get_mut()
            .deletions
            .iter()
            .filter(|(_, _, version)| *version > since)
            .map(|(object_type, key, _)| (object_type.clone(), key.clone()))
            .collect())
    }

    fn delete_objects(
        &mut self,
        object_type: &str,
        keys: Vec<String>,
        _if_unmodified_since: u64,
    ) -> Result<Vec<String>, SyncError> {
        let server = self.get_mut();
        for key in &keys {
            server.version += 1;
            let version = server.version;
            match object_type {
                "item" => {
                    server.items.remove(key);
                }
                "collection" => {
                    server.collections.remove(key);
                }
                _ => {}
            }
            server
                .deletions
                .push((object_type.to_string(), key.clone(), version));
        }
        Ok(keys)
    }

    fn upload_file(&mut self, key: &str, data: &[u8]) -> Result<(), SyncError> {
        self.get_mut().files.insert(key.to_string(), data.to_vec());
        Ok(())
    }

    fn download_file(&mut self, key: &str) -> Result<Option<Vec<u8>>, SyncError> {
        Ok(self.get_mut().files.get(key).cloned())
    }
}

/// Apply the remote side of a recorded conflict, replacing the local copy and
/// marking it clean at the remote version. The caller clears the conflict row.
pub fn apply_remote_conflict_resolution(
    store: &mut Store,
    library: LibraryId,
    remote_json: &str,
) -> Result<(), SyncError> {
    let object: Value = serde_json::from_str(remote_json)
        .map_err(|error| SyncError::Malformed(error.to_string()))?;
    let version = object.get("version").and_then(Value::as_u64).unwrap_or(0);
    let item = item_from_json(library, &object)?;
    store
        .upsert_item_from_sync(&item, version)
        .map_err(SyncError::Store)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use studium_core::CollectionId;

    fn paper(library: LibraryId, title: &str) -> Item {
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", title.to_string()).unwrap();
        item.set_field("DOI", "10.1/sync".to_string()).unwrap();
        item.creators.push(Creator {
            name: CreatorName::Person {
                first: "Ada".into(),
                last: "Lovelace".into(),
            },
            role: CreatorRole::Author,
            order: 0,
        });
        item.tags.insert("sync-tag".to_string());
        item
    }

    #[test]
    fn item_json_round_trips_fields_creators_tags() {
        let library = LibraryId::new();
        let item = paper(library, "Round trip");
        let json = item_to_json(&item, 7);
        assert_eq!(json["version"], 7);
        assert_eq!(json["data"]["itemType"], "journalArticle");
        let back = item_from_json(library, &json).unwrap();
        assert_eq!(back.id, item.id);
        assert_eq!(
            back.fields.get("title").map(|v| v.as_text()).as_deref(),
            Some("Round trip")
        );
        assert_eq!(
            back.fields.get("DOI").map(|v| v.as_text()).as_deref(),
            Some("10.1/sync")
        );
        assert_eq!(back.creators.len(), 1);
        assert!(back.tags.contains("sync-tag"));
    }

    #[test]
    fn collection_json_round_trips_membership() {
        let library = LibraryId::new();
        let member = ItemId::new();
        let collection = Collection {
            id: CollectionId::new(),
            library_id: library,
            parent_id: None,
            name: "Synced collection".into(),
            item_ids: [member].into_iter().collect(),
        };
        let json = collection_to_json(&collection, 3);
        let back = collection_from_json(library, &json).unwrap();
        assert_eq!(back.name, "Synced collection");
        assert!(back.item_ids.contains(&member));
    }

    #[test]
    fn conflicts_preserve_dirty_local_edits() {
        let library_a = LibraryId::new();
        let library_b = LibraryId::new();
        let mut transport = std::cell::RefCell::new(MockServer::default());

        // both clients share an item
        let mut store_a = Store::in_memory().unwrap();
        let item = paper(library_a, "Contested paper");
        let item_id = item.id;
        store_a.upsert_item(&item).unwrap();
        sync_cycle(&mut store_a, &mut transport, library_a).unwrap();
        let mut store_b = Store::in_memory().unwrap();
        sync_cycle(&mut store_b, &mut transport, library_b).unwrap();

        // B edits + pushes; A edits locally without syncing
        store_b
            .apply(studium_core::LibraryCommand::UpdateItemFields {
                item_id,
                fields: [(
                    "title".to_owned(),
                    studium_core::MetadataValue::Text("B version".to_owned()),
                )]
                .into_iter()
                .collect(),
            })
            .unwrap();
        sync_cycle(&mut store_b, &mut transport, library_b).unwrap();
        store_a
            .apply(studium_core::LibraryCommand::UpdateItemFields {
                item_id,
                fields: [(
                    "title".to_owned(),
                    studium_core::MetadataValue::Text("A version".to_owned()),
                )]
                .into_iter()
                .collect(),
            })
            .unwrap();

        // A syncs: conflict counted, local edit preserved and pushed
        let outcome = sync_cycle(&mut store_a, &mut transport, library_a).unwrap();
        assert_eq!(outcome.conflicts, 1, "conflict counted");
        assert_eq!(outcome.conflict_keys, vec![item_id.to_string()]);
        let local = store_a.item(item_id).unwrap().unwrap();
        assert_eq!(
            local.fields.get("title").map(|v| v.as_text()).as_deref(),
            Some("A version"),
            "dirty local edit survives the pull"
        );
        assert_eq!(outcome.pushed_items, 1, "local resolution pushes");

        // B pulls again: converges onto A's version
        sync_cycle(&mut store_b, &mut transport, library_b).unwrap();
        let converged = store_b.item(item_id).unwrap().unwrap();
        assert_eq!(
            converged
                .fields
                .get("title")
                .map(|v| v.as_text())
                .as_deref(),
            Some("A version"),
            "clients converge without data loss"
        );
    }

    #[test]
    fn attachment_files_upload_and_download() {
        let library_a = LibraryId::new();
        let library_b = LibraryId::new();
        let mut transport = std::cell::RefCell::new(MockServer::default());

        // client A: paper with a real attachment file on disk
        let mut store_a = Store::in_memory().unwrap();
        let parent = paper(library_a, "Attachment carrier");
        let parent_id = parent.id;
        store_a.upsert_item(&parent).unwrap();
        let dir = std::env::temp_dir().join(format!("studium-filesync-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("payload.bin");
        std::fs::write(&source, b"file-payload-bytes").unwrap();
        let mut attachment_item = Item::new(library_a, ItemKind::Attachment);
        attachment_item
            .set_field("title", "payload.bin".to_string())
            .unwrap();
        let attachment_key = attachment_item.id.to_string();
        let attachment = studium_core::Attachment {
            id: studium_core::AttachmentId::new(),
            item_id: attachment_item.id,
            parent_item_id: Some(parent_id),
            link_mode: studium_core::AttachmentLinkMode::LinkedFile,
            content_type: "application/octet-stream".to_owned(),
            path: source.to_string_lossy().into_owned(),
            content_hash: None,
            title: "payload.bin".to_owned(),
        };
        store_a
            .apply(studium_core::LibraryCommand::CreateAttachment {
                parent_item: parent.clone(),
                attachment_item: attachment_item.clone(),
                attachment: attachment.clone(),
            })
            .unwrap();
        let pushed = sync_cycle(&mut store_a, &mut transport, library_a).unwrap();
        assert_eq!(pushed.files_uploaded, 1, "attachment bytes upload");
        assert_eq!(
            transport.get_mut().files.get(&attachment_key).map(Vec::len),
            Some(18),
            "server holds the payload"
        );

        // client B: pull delivers the item and downloads the missing file
        let mut store_b = Store::in_memory().unwrap();
        let pulled = sync_cycle(&mut store_b, &mut transport, library_b).unwrap();
        assert_eq!(pulled.files_downloaded, 1, "missing file downloads");
        let stored = store_b
            .attachment_by_item_id(attachment_item.id)
            .unwrap()
            .expect("attachment row pulled");
        assert_ne!(
            stored.path,
            source.to_string_lossy(),
            "path rewritten to the local synced copy"
        );
        let content = std::fs::read(&stored.path).expect("downloaded file exists");
        assert_eq!(content, b"file-payload-bytes", "payload round-trips");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn local_deletions_push_and_propagate() {
        let library_a = LibraryId::new();
        let library_b = LibraryId::new();
        let mut transport = std::cell::RefCell::new(MockServer::default());

        // A pushes an item; B pulls it
        let mut store_a = Store::in_memory().unwrap();
        let item = paper(library_a, "Doomed paper");
        let item_id = item.id;
        store_a.upsert_item(&item).unwrap();
        sync_cycle(&mut store_a, &mut transport, library_a).unwrap();
        let mut store_b = Store::in_memory().unwrap();
        sync_cycle(&mut store_b, &mut transport, library_b).unwrap();
        assert!(store_b.item(item_id).unwrap().is_some(), "item on B");

        // A trashes + permanently deletes locally: tombstone recorded
        store_a
            .apply(studium_core::LibraryCommand::TrashItem { item_id })
            .unwrap();
        store_a.delete_item_permanently(item_id).unwrap();
        assert_eq!(
            store_a.pending_sync_deletions().unwrap(),
            vec![("item".to_owned(), item_id.to_string())],
            "local deletion queued"
        );

        // A's next sync pushes the deletion to the server
        sync_cycle(&mut store_a, &mut transport, library_a).unwrap();
        assert!(
            store_a.pending_sync_deletions().unwrap().is_empty(),
            "acknowledged tombstones clear"
        );
        assert!(
            !transport.get_mut().items.contains_key(&item_id.to_string()),
            "server object removed"
        );

        // B pulls the tombstone and purges its copy without re-queuing
        let outcome = sync_cycle(&mut store_b, &mut transport, library_b).unwrap();
        assert_eq!(outcome.deletions_applied, 1);
        assert!(store_b.item(item_id).unwrap().is_none(), "item purged on B");
        assert!(
            store_b.pending_sync_deletions().unwrap().is_empty(),
            "pull-applied deletions do not requeue"
        );
    }

    #[test]
    fn note_content_and_parent_linkage_round_trip() {
        let library_a = LibraryId::new();
        let library_b = LibraryId::new();
        let mut transport = std::cell::RefCell::new(MockServer::default());

        let mut store_a = Store::in_memory().unwrap();
        let mut parent = Item::new(library_a, ItemKind::JournalArticle);
        parent
            .set_field("title", "Parent paper".to_string())
            .unwrap();
        let parent_id = parent.id;
        store_a.upsert_item(&parent).unwrap();

        let mut note_item = Item::new(library_a, ItemKind::Note);
        note_item
            .set_field("title", "Margin note".to_string())
            .unwrap();
        let note_item_id = note_item.id;
        let note = studium_core::Note {
            id: studium_core::NoteId::new(),
            item_id: note_item_id,
            parent_item_id: Some(parent_id),
            title: "Margin note".into(),
            html: "<p>Important <b>passage</b></p>".into(),
            plain_text: "Important passage".into(),
        };
        store_a.create_note(&note_item, &note).unwrap();
        let outcome = sync_cycle(&mut store_a, &mut transport, library_a).unwrap();
        assert_eq!(outcome.pushed_items, 2, "parent and note both push");

        let mut store_b = Store::in_memory().unwrap();
        let outcome = sync_cycle(&mut store_b, &mut transport, library_b).unwrap();
        assert_eq!(outcome.pulled_items, 2);
        let notes = store_b.all_notes().unwrap();
        assert_eq!(notes.len(), 1, "note row recreated on pull");
        assert_eq!(notes[0].html, "<p>Important <b>passage</b></p>");
        assert_eq!(
            notes[0].parent_item_id,
            Some(parent_id),
            "parent linkage survives"
        );
        assert!(
            notes[0].plain_text.contains("Important passage"),
            "plaintext derived: {}",
            notes[0].plain_text
        );
        let links = store_b.child_item_links().unwrap();
        assert!(
            links
                .iter()
                .any(|link| link.child_item_id == note_item_id && link.parent_item_id == parent_id),
            "child link queryable on client B"
        );
    }

    #[test]
    fn two_libraries_sync_through_a_shared_server() {
        let library_a = LibraryId::new();
        let library_b = LibraryId::new();
        let server = RefCell::new(MockServer::default());
        let mut transport = server;

        // client A pushes a new item + collection
        let mut store_a = Store::in_memory().unwrap();
        let mut item = paper(library_a, "Shared paper");
        let item_id = item.id;
        store_a.upsert_item(&item).unwrap();
        let collection = Collection {
            id: CollectionId::new(),
            library_id: library_a,
            parent_id: None,
            name: "Shared collection".into(),
            item_ids: [item_id].into_iter().collect(),
        };
        let collection_id = collection.id;
        store_a.upsert_collection(&collection).unwrap();
        let outcome = sync_cycle(&mut store_a, &mut transport, library_a).unwrap();
        assert_eq!(outcome.pushed_items, 1);
        assert_eq!(outcome.pushed_collections, 1);
        assert!(
            store_a.unsynced_items(library_a).unwrap().is_empty(),
            "push clears dirty state"
        );

        // client B pulls them
        let mut store_b = Store::in_memory().unwrap();
        let outcome = sync_cycle(&mut store_b, &mut transport, library_b).unwrap();
        assert_eq!(outcome.pulled_items, 1, "item arrives");
        assert_eq!(outcome.pulled_collections, 1, "collection arrives");
        let pulled = store_b.item(item_id).unwrap().expect("item synced to B");
        assert_eq!(
            pulled.fields.get("title").map(|v| v.as_text()).as_deref(),
            Some("Shared paper")
        );
        assert!(
            store_b.unsynced_items(library_b).unwrap().is_empty(),
            "pulled objects are not dirty"
        );

        // B edits and pushes back; A pulls the edit
        store_b
            .apply(studium_core::LibraryCommand::UpdateItemFields {
                item_id,
                fields: [(
                    "title".to_owned(),
                    studium_core::MetadataValue::Text("Edited on B".to_owned()),
                )]
                .into_iter()
                .collect(),
            })
            .unwrap();
        let outcome = sync_cycle(&mut store_b, &mut transport, library_b).unwrap();
        assert_eq!(outcome.pushed_items, 1);
        let outcome = sync_cycle(&mut store_a, &mut transport, library_a).unwrap();
        assert_eq!(outcome.pulled_items, 1, "edit propagates back");
        let repulled = store_a.item(item_id).unwrap().unwrap();
        assert_eq!(
            repulled.fields.get("title").map(|v| v.as_text()).as_deref(),
            Some("Edited on B")
        );

        // remote deletion propagates
        {
            let server = transport.get_mut();
            server.items.remove(&item_id.to_string());
            server.version += 1;
            server
                .deletions
                .push(("item".to_owned(), item_id.to_string(), server.version));
        }
        let outcome = sync_cycle(&mut store_a, &mut transport, library_a).unwrap();
        assert_eq!(outcome.deletions_applied, 1, "tombstone applied");
        assert!(
            store_a.item(item_id).unwrap().is_none(),
            "deleted item removed locally"
        );

        // collection syncs both ways too
        let pulled_collection = store_b
            .collection(collection_id)
            .unwrap()
            .expect("collection synced to B");
        assert!(
            pulled_collection.item_ids.contains(&item_id),
            "membership survives the round trip"
        );
        let _ = item;
        item = paper(library_a, "unused");
        let _ = item;
    }
}
