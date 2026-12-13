use crate::{
    Annotation, Attachment, Collection, CollectionId, Creator, GraphEdge, Item, ItemId, ItemKind,
    LibraryId, MetadataValue, Note, SavedSearch, Workspace,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Small command surface shared by the UI, CLI, local API, tests, and future sync engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command", content = "payload", rename_all = "camelCase")]
pub enum LibraryCommand {
    CreateItem {
        item: Item,
    },
    UpdateItemFields {
        item_id: ItemId,
        fields: BTreeMap<String, MetadataValue>,
    },
    UpdateItemCreators {
        item_id: ItemId,
        creators: Vec<Creator>,
    },
    ChangeItemKind {
        item_id: ItemId,
        kind: ItemKind,
    },
    MergeItems {
        primary_item_id: ItemId,
        duplicate_item_id: ItemId,
        #[serde(default)]
        field_overrides: BTreeMap<String, MetadataValue>,
    },
    AddTag {
        item_id: ItemId,
        tag: String,
    },
    RemoveTag {
        item_id: ItemId,
        tag: String,
    },
    CreateCollection {
        collection: Collection,
    },
    ReparentItem {
        item_id: ItemId,
        parent_item_id: Option<ItemId>,
    },
    MoveItemToCollection {
        item_id: ItemId,
        collection_id: CollectionId,
    },
    RemoveItemFromCollection {
        item_id: ItemId,
        collection_id: CollectionId,
    },
    RenameCollection {
        collection_id: CollectionId,
        name: String,
    },
    MoveCollection {
        collection_id: CollectionId,
        parent_id: Option<CollectionId>,
    },
    DeleteCollection {
        collection_id: CollectionId,
        trash_items: bool,
    },
    AddGraphEdge {
        edge: GraphEdge,
    },
    RemoveGraphEdge {
        edge: GraphEdge,
    },
    UpsertWorkspace {
        workspace: Workspace,
    },
    CreateAttachment {
        parent_item: Item,
        attachment_item: Item,
        attachment: Attachment,
    },
    CreateNote {
        item: Item,
        note: Note,
    },
    UpsertNote {
        note: Note,
    },
    CreateAnnotation {
        item: Item,
        annotation: Annotation,
    },
    UpsertAnnotation {
        annotation: Annotation,
    },
    EraseInkAnnotations {
        updated: Vec<Annotation>,
        deleted: Vec<ItemId>,
    },
    DeleteAnnotation {
        annotation_item_id: ItemId,
    },
    TrashItem {
        item_id: ItemId,
    },
    RestoreItem {
        item_id: ItemId,
    },
    DeleteItemPermanently {
        item_id: ItemId,
    },
    UpsertSavedSearch {
        search: SavedSearch,
    },
    DeleteSavedSearch {
        search_id: crate::SavedSearchId,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", content = "payload", rename_all = "camelCase")]
pub enum LibraryEvent {
    ItemCreated {
        item_id: ItemId,
        library_id: LibraryId,
    },
    ItemUpdated {
        item_id: ItemId,
    },
    ItemsMerged {
        primary_item_id: ItemId,
        duplicate_item_id: ItemId,
    },
    ItemTrashed {
        item_id: ItemId,
    },
    ItemRestored {
        item_id: ItemId,
    },
    ItemDeletedPermanently {
        item_id: ItemId,
    },
    CollectionCreated {
        collection_id: CollectionId,
    },
    CollectionMembershipChanged {
        collection_id: CollectionId,
        item_id: ItemId,
    },
    CollectionUpdated {
        collection_id: CollectionId,
    },
    CollectionDeleted {
        collection_id: CollectionId,
    },
    GraphEdgeAdded {
        source: ItemId,
        target: ItemId,
    },
    GraphEdgeRemoved {
        source: ItemId,
        target: ItemId,
    },
    WorkspaceUpdated {
        workspace_id: crate::WorkspaceId,
    },
    NoteUpdated {
        item_id: ItemId,
    },
    AnnotationUpdated {
        item_id: ItemId,
    },
    AnnotationDeleted {
        item_id: ItemId,
    },
    InkAnnotationsErased {
        updated: Vec<ItemId>,
        deleted: Vec<ItemId>,
    },
    SavedSearchUpdated {
        search_id: crate::SavedSearchId,
    },
    SavedSearchDeleted {
        search_id: crate::SavedSearchId,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "query", content = "payload", rename_all = "camelCase")]
pub enum LibraryQuery {
    Item { item_id: ItemId },
    ItemsInCollection { collection_id: CollectionId },
    Search { text: String, limit: u32 },
    GraphNeighborhood { item_id: ItemId, depth: u8 },
}
