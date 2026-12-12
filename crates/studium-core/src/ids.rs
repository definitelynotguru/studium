use serde::{Deserialize, Serialize};
use uuid::Uuid;

macro_rules! typed_id {
    ($name:ident, $kind:literal) => {
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
        )]
        #[serde(transparent)]
        pub struct $name(Uuid);

        impl $name {
            pub fn new() -> Self {
                Self(Uuid::now_v7())
            }

            pub fn from_uuid(uuid: Uuid) -> Self {
                Self(uuid)
            }

            pub fn parse(value: &str) -> crate::Result<Self> {
                Uuid::parse_str(value)
                    .map(Self)
                    .map_err(|_| crate::Error::invalid($kind, "expected a UUID"))
            }

            pub fn as_uuid(self) -> Uuid {
                self.0
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                self.0.fmt(f)
            }
        }

        impl From<Uuid> for $name {
            fn from(value: Uuid) -> Self {
                Self(value)
            }
        }
    };
}

typed_id!(LibraryId, "library id");
typed_id!(ItemId, "item id");
typed_id!(CollectionId, "collection id");
typed_id!(FeedId, "feed id");
typed_id!(FeedEntryId, "feed entry id");
typed_id!(AttachmentId, "attachment id");
typed_id!(NoteId, "note id");
typed_id!(WorkspaceId, "workspace id");
typed_id!(EvidenceId, "evidence id");
typed_id!(SavedSearchId, "saved search id");
