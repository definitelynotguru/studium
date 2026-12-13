use crate::{AttachmentId, CollectionId, Error, ItemId, LibraryId, NoteId, Result, WorkspaceId};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ItemKind {
    Annotation,
    Artwork,
    Attachment,
    AudioRecording,
    Bill,
    BlogPost,
    Book,
    BookSection,
    Case,
    ComputerProgram,
    ConferencePaper,
    Dataset,
    DictionaryEntry,
    Document,
    Email,
    EncyclopediaArticle,
    Film,
    ForumPost,
    Hearing,
    InstantMessage,
    Interview,
    JournalArticle,
    Letter,
    MagazineArticle,
    Manuscript,
    Map,
    NewspaperArticle,
    Note,
    Patent,
    Podcast,
    Preprint,
    Presentation,
    RadioBroadcast,
    Report,
    Standard,
    Statute,
    Thesis,
    TvBroadcast,
    VideoRecording,
    Webpage,
}

impl ItemKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Annotation => "annotation",
            Self::Artwork => "artwork",
            Self::Attachment => "attachment",
            Self::AudioRecording => "audioRecording",
            Self::Bill => "bill",
            Self::BlogPost => "blogPost",
            Self::Book => "book",
            Self::BookSection => "bookSection",
            Self::Case => "case",
            Self::ComputerProgram => "computerProgram",
            Self::ConferencePaper => "conferencePaper",
            Self::Dataset => "dataset",
            Self::DictionaryEntry => "dictionaryEntry",
            Self::Document => "document",
            Self::Email => "email",
            Self::EncyclopediaArticle => "encyclopediaArticle",
            Self::Film => "film",
            Self::ForumPost => "forumPost",
            Self::Hearing => "hearing",
            Self::InstantMessage => "instantMessage",
            Self::Interview => "interview",
            Self::JournalArticle => "journalArticle",
            Self::Letter => "letter",
            Self::MagazineArticle => "magazineArticle",
            Self::Manuscript => "manuscript",
            Self::Map => "map",
            Self::NewspaperArticle => "newspaperArticle",
            Self::Note => "note",
            Self::Patent => "patent",
            Self::Podcast => "podcast",
            Self::Preprint => "preprint",
            Self::Presentation => "presentation",
            Self::RadioBroadcast => "radioBroadcast",
            Self::Report => "report",
            Self::Standard => "standard",
            Self::Statute => "statute",
            Self::Thesis => "thesis",
            Self::TvBroadcast => "tvBroadcast",
            Self::VideoRecording => "videoRecording",
            Self::Webpage => "webpage",
        }
    }

    pub fn parse(value: &str) -> Result<Self> {
        Ok(match value {
            "annotation" => Self::Annotation,
            "artwork" => Self::Artwork,
            "attachment" => Self::Attachment,
            "audioRecording" => Self::AudioRecording,
            "bill" => Self::Bill,
            "blogPost" => Self::BlogPost,
            "book" => Self::Book,
            "bookSection" => Self::BookSection,
            "case" => Self::Case,
            "computerProgram" => Self::ComputerProgram,
            "conferencePaper" => Self::ConferencePaper,
            "dataset" => Self::Dataset,
            "dictionaryEntry" => Self::DictionaryEntry,
            "document" => Self::Document,
            "email" => Self::Email,
            "encyclopediaArticle" => Self::EncyclopediaArticle,
            "film" => Self::Film,
            "forumPost" => Self::ForumPost,
            "hearing" => Self::Hearing,
            "instantMessage" => Self::InstantMessage,
            "interview" => Self::Interview,
            "journalArticle" => Self::JournalArticle,
            "letter" => Self::Letter,
            "magazineArticle" => Self::MagazineArticle,
            "manuscript" => Self::Manuscript,
            "map" => Self::Map,
            "newspaperArticle" => Self::NewspaperArticle,
            "note" => Self::Note,
            "patent" => Self::Patent,
            "podcast" => Self::Podcast,
            "preprint" => Self::Preprint,
            "presentation" => Self::Presentation,
            "radioBroadcast" => Self::RadioBroadcast,
            "report" => Self::Report,
            "standard" => Self::Standard,
            "statute" => Self::Statute,
            "thesis" => Self::Thesis,
            "tvBroadcast" => Self::TvBroadcast,
            "videoRecording" => Self::VideoRecording,
            "webpage" => Self::Webpage,
            _ => {
                return Err(Error::invalid(
                    "item kind",
                    format!("unknown item kind `{value}`"),
                ));
            }
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CreatorRole {
    Artist,
    AttorneyAgent,
    Author,
    BookAuthor,
    Cartographer,
    CastMember,
    Chair,
    Commenter,
    Composer,
    Contributor,
    Cosponsor,
    Counsel,
    Creator,
    Director,
    Editor,
    ExecutiveProducer,
    Guest,
    Host,
    Interviewee,
    Interviewer,
    Inventor,
    Narrator,
    Organizer,
    OriginalCreator,
    Performer,
    Podcaster,
    Presenter,
    Producer,
    Programmer,
    Recipient,
    ReviewedAuthor,
    Scriptwriter,
    SeriesCreator,
    SeriesEditor,
    Sponsor,
    Translator,
    WordsBy,
}

impl CreatorRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Artist => "artist",
            Self::AttorneyAgent => "attorneyAgent",
            Self::Author => "author",
            Self::BookAuthor => "bookAuthor",
            Self::Cartographer => "cartographer",
            Self::CastMember => "castMember",
            Self::Chair => "chair",
            Self::Commenter => "commenter",
            Self::Composer => "composer",
            Self::Contributor => "contributor",
            Self::Cosponsor => "cosponsor",
            Self::Counsel => "counsel",
            Self::Creator => "creator",
            Self::Director => "director",
            Self::Editor => "editor",
            Self::ExecutiveProducer => "executiveProducer",
            Self::Guest => "guest",
            Self::Host => "host",
            Self::Interviewee => "interviewee",
            Self::Interviewer => "interviewer",
            Self::Inventor => "inventor",
            Self::Narrator => "narrator",
            Self::Organizer => "organizer",
            Self::OriginalCreator => "originalCreator",
            Self::Performer => "performer",
            Self::Podcaster => "podcaster",
            Self::Presenter => "presenter",
            Self::Producer => "producer",
            Self::Programmer => "programmer",
            Self::Recipient => "recipient",
            Self::ReviewedAuthor => "reviewedAuthor",
            Self::Scriptwriter => "scriptwriter",
            Self::SeriesCreator => "seriesCreator",
            Self::SeriesEditor => "seriesEditor",
            Self::Sponsor => "sponsor",
            Self::Translator => "translator",
            Self::WordsBy => "wordsBy",
        }
    }

    pub fn parse(value: &str) -> Result<Self> {
        let all = [
            Self::Artist,
            Self::AttorneyAgent,
            Self::Author,
            Self::BookAuthor,
            Self::Cartographer,
            Self::CastMember,
            Self::Chair,
            Self::Commenter,
            Self::Composer,
            Self::Contributor,
            Self::Cosponsor,
            Self::Counsel,
            Self::Creator,
            Self::Director,
            Self::Editor,
            Self::ExecutiveProducer,
            Self::Guest,
            Self::Host,
            Self::Interviewee,
            Self::Interviewer,
            Self::Inventor,
            Self::Narrator,
            Self::Organizer,
            Self::OriginalCreator,
            Self::Performer,
            Self::Podcaster,
            Self::Presenter,
            Self::Producer,
            Self::Programmer,
            Self::Recipient,
            Self::ReviewedAuthor,
            Self::Scriptwriter,
            Self::SeriesCreator,
            Self::SeriesEditor,
            Self::Sponsor,
            Self::Translator,
            Self::WordsBy,
        ];
        all.into_iter()
            .find(|role| role.as_str() == value)
            .ok_or_else(|| {
                Error::invalid("creator role", format!("unknown creator role `{value}`"))
            })
    }
}

impl Default for CreatorRole {
    fn default() -> Self {
        Self::Author
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CreatorName {
    Person { first: String, last: String },
    Organization { name: String },
}

impl CreatorName {
    pub fn display(&self) -> String {
        match self {
            Self::Person { first, last } if first.is_empty() => last.clone(),
            Self::Person { first, last } if last.is_empty() => first.clone(),
            Self::Person { first, last } => format!("{last}, {first}"),
            Self::Organization { name } => name.clone(),
        }
    }

    pub fn validate(&self) -> Result<()> {
        let empty = match self {
            Self::Person { first, last } => first.trim().is_empty() && last.trim().is_empty(),
            Self::Organization { name } => name.trim().is_empty(),
        };
        if empty {
            return Err(Error::invalid("creator", "creator name cannot be empty"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Creator {
    pub name: CreatorName,
    pub role: CreatorRole,
    pub order: u32,
}

impl Creator {
    pub fn person(first: impl Into<String>, last: impl Into<String>, order: u32) -> Self {
        Self {
            name: CreatorName::Person {
                first: first.into(),
                last: last.into(),
            },
            role: CreatorRole::Author,
            order,
        }
    }

    pub fn validate(&self) -> Result<()> {
        self.name.validate()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum MetadataValue {
    Text(String),
    Date(String),
    Integer(i64),
    Number(f64),
    Url(String),
}

impl MetadataValue {
    pub fn text(value: impl Into<String>) -> Self {
        Self::Text(value.into())
    }

    pub fn as_text(&self) -> String {
        match self {
            Self::Text(value) | Self::Date(value) | Self::Url(value) => value.clone(),
            Self::Integer(value) => value.to_string(),
            Self::Number(value) => value.to_string(),
        }
    }
}

impl From<&str> for MetadataValue {
    fn from(value: &str) -> Self {
        Self::Text(value.to_owned())
    }
}

impl From<String> for MetadataValue {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

/// Metadata fields every bibliographic item type accepts regardless of kind.
const BASE_VALID_FIELDS: &[&str] = &[
    "title",
    "date",
    "url",
    "abstract",
    "abstractNote",
    "language",
    "doi",
    "DOI",
    "extra",
];

/// Type-specific valid metadata fields beyond the base set, mirroring the
/// reference application's per-type field schemas for the common kinds.
fn type_valid_fields(kind: ItemKind) -> &'static [&'static str] {
    match kind {
        ItemKind::JournalArticle | ItemKind::Preprint => &[
            "publication",
            "publicationTitle",
            "volume",
            "issue",
            "pages",
            "issn",
            "repository",
            "archiveID",
        ],
        ItemKind::MagazineArticle | ItemKind::NewspaperArticle => &[
            "publication",
            "publicationTitle",
            "volume",
            "issue",
            "pages",
            "issn",
        ],
        ItemKind::Book => &["publisher", "edition", "isbn", "pages", "place"],
        ItemKind::BookSection => &[
            "bookTitle",
            "publisher",
            "edition",
            "isbn",
            "pages",
            "place",
        ],
        ItemKind::ConferencePaper => &[
            "publication",
            "publicationTitle",
            "conferenceName",
            "pages",
            "publisher",
            "place",
        ],
        ItemKind::Thesis => &["university", "degreeType", "place"],
        ItemKind::Report | ItemKind::Standard => &["publisher", "reportNumber", "place"],
        ItemKind::Webpage | ItemKind::BlogPost | ItemKind::ForumPost => &["websiteTitle"],
        _ => &[
            "publication",
            "publicationTitle",
            "volume",
            "issue",
            "pages",
            "issn",
            "publisher",
            "edition",
            "isbn",
            "place",
            "conferenceName",
            "university",
            "degreeType",
            "reportNumber",
            "repository",
            "archiveID",
            "websiteTitle",
            "bookTitle",
        ],
    }
}

/// Whether a metadata field key is valid for the given item kind. Internal
/// provenance fields (prefixed with `_`) are always preserved.
pub fn field_valid_for_kind(kind: ItemKind, key: &str) -> bool {
    if key.starts_with('_') {
        return true;
    }
    if BASE_VALID_FIELDS.contains(&key) {
        return true;
    }
    type_valid_fields(kind).contains(&key)
}

/// Migrates an item's metadata fields after its kind changes, mirroring the
/// reference behavior: fields the target type does not accept are not deleted
/// but appended to `extra` as `key: value` lines so no data is lost. Returns
/// the moved (key, value) pairs in stable order.
pub fn migrate_fields_for_kind(item: &mut Item, target: ItemKind) -> Vec<(String, String)> {
    let mut moved = Vec::new();
    let keys: Vec<String> = item.fields.keys().cloned().collect();
    for key in keys {
        if key == "extra" || field_valid_for_kind(target, &key) {
            continue;
        }
        if let Some(value) = item.fields.remove(&key) {
            let text = value.as_text().trim().to_owned();
            if !text.is_empty() {
                moved.push((key, text));
            }
        }
    }
    if moved.is_empty() {
        return moved;
    }
    let mut extra = item
        .fields
        .get("extra")
        .map(|value| value.as_text().trim().to_owned())
        .unwrap_or_default();
    for (key, value) in &moved {
        if !extra.is_empty() {
            extra.push('\n');
        }
        extra.push_str(key);
        extra.push_str(": ");
        extra.push_str(value);
    }
    item.fields
        .insert("extra".to_owned(), MetadataValue::Text(extra));
    moved
}

pub fn normalize_text(value: &str) -> String {
    value
        .nfkd()
        .flat_map(char::to_lowercase)
        .filter(|c| !is_combining_mark(*c))
        .collect()
}

fn validate_key(kind: &'static str, key: &str) -> Result<()> {
    if key.trim().is_empty() {
        return Err(Error::invalid(kind, "key cannot be empty"));
    }
    if key.chars().any(char::is_whitespace) {
        return Err(Error::invalid(kind, "key cannot contain whitespace"));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: ItemId,
    pub library_id: LibraryId,
    pub kind: ItemKind,
    pub fields: BTreeMap<String, MetadataValue>,
    pub creators: Vec<Creator>,
    pub tags: BTreeSet<String>,
    pub created_at: String,
    pub modified_at: String,
    pub deleted: bool,
}

impl Item {
    pub fn new(library_id: LibraryId, kind: ItemKind) -> Self {
        let now = crate::time::now_iso8601();
        Self {
            id: ItemId::new(),
            library_id,
            kind,
            fields: BTreeMap::new(),
            creators: Vec::new(),
            tags: BTreeSet::new(),
            created_at: now.clone(),
            modified_at: now,
            deleted: false,
        }
    }

    pub fn title(&self) -> String {
        self.fields
            .get("title")
            .map(MetadataValue::as_text)
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_else(|| "Untitled".to_owned())
    }

    pub fn set_field(
        &mut self,
        key: impl Into<String>,
        value: impl Into<MetadataValue>,
    ) -> Result<()> {
        let key = key.into();
        validate_key("metadata field", &key)?;
        let value = value.into();
        if value.as_text().trim().is_empty() {
            self.fields.remove(&key);
        } else {
            self.fields.insert(key, value);
        }
        Ok(())
    }

    pub fn add_tag(&mut self, tag: impl Into<String>) -> Result<()> {
        let tag = tag.into();
        if tag.trim().is_empty() {
            return Err(Error::invalid("tag", "tag cannot be empty"));
        }
        self.tags.insert(tag.trim().to_owned());
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        for key in self.fields.keys() {
            validate_key("metadata field", key)?;
        }
        for creator in &self.creators {
            creator.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AttachmentLinkMode {
    ImportedFile,
    LinkedFile,
    EmbeddedImage,
    UrlSnapshot,
}

impl AttachmentLinkMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ImportedFile => "importedFile",
            Self::LinkedFile => "linkedFile",
            Self::EmbeddedImage => "embeddedImage",
            Self::UrlSnapshot => "urlSnapshot",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "importedFile" => Self::ImportedFile,
            "linkedFile" => Self::LinkedFile,
            "embeddedImage" => Self::EmbeddedImage,
            "urlSnapshot" => Self::UrlSnapshot,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    pub id: AttachmentId,
    pub item_id: ItemId,
    pub parent_item_id: Option<ItemId>,
    pub link_mode: AttachmentLinkMode,
    pub content_type: String,
    pub path: String,
    pub content_hash: Option<String>,
    pub title: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReaderScrollMode {
    #[default]
    Continuous,
    Paginated,
}

impl ReaderScrollMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Continuous => "continuous",
            Self::Paginated => "paginated",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "continuous" => Some(Self::Continuous),
            "paginated" => Some(Self::Paginated),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReaderViewState {
    pub attachment_item_id: ItemId,
    pub page: u32,
    pub zoom: f32,
    #[serde(default)]
    pub scroll_mode: ReaderScrollMode,
    #[serde(default)]
    pub last_ink_annotation_id: Option<ItemId>,
    #[serde(default)]
    pub last_ink_epoch_ms: Option<i64>,
    /// None = absolute zoom; Some(false) = fit-width, Some(true) = fit-page.
    #[serde(default)]
    pub fit_mode: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChildItemKind {
    Attachment,
    Note,
    Annotation,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChildItemLink {
    pub child_item_id: ItemId,
    pub parent_item_id: ItemId,
    pub kind: ChildItemKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub id: NoteId,
    pub item_id: ItemId,
    pub parent_item_id: Option<ItemId>,
    pub title: String,
    pub html: String,
    pub plain_text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AnnotationKind {
    Highlight,
    Underline,
    Ink,
    Text,
    Image,
    Note,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Annotation {
    pub id: ItemId,
    pub attachment_item_id: ItemId,
    pub kind: AnnotationKind,
    pub page_label: String,
    pub sort_index: String,
    pub position: serde_json::Value,
    pub text: Option<String>,
    pub comment: Option<String>,
    pub color: String,
}

/// A bibliographic work known to an external scholarly knowledge provider.
///
/// These records are intentionally separate from library items: discovering a paper
/// must not pretend the user has collected it or pollute the user's library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalWork {
    pub id: String,
    pub title: String,
    pub doi: Option<String>,
    #[serde(default)]
    pub work_type: Option<String>,
    pub publication_year: Option<i32>,
    pub cited_by_count: u64,
    pub authorships: Vec<String>,
    pub topics: Vec<String>,
    pub referenced_work_ids: Vec<String>,
    #[serde(default)]
    pub is_retracted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SearchField {
    Any,
    Title,
    Creator,
    Tag,
    Date,
    Doi,
    Publication,
    Abstract,
    ItemKind,
}

impl SearchField {
    pub fn parse(value: &str) -> Result<Self> {
        match value.to_ascii_lowercase().as_str() {
            "any" => Ok(Self::Any),
            "title" => Ok(Self::Title),
            "creator" | "author" => Ok(Self::Creator),
            "tag" => Ok(Self::Tag),
            "date" | "year" => Ok(Self::Date),
            "doi" => Ok(Self::Doi),
            "publication" | "publicationtitle" => Ok(Self::Publication),
            "abstract" | "abstractnote" => Ok(Self::Abstract),
            "kind" | "itemkind" | "itemtype" => Ok(Self::ItemKind),
            _ => Err(Error::invalid(
                "search field",
                "unsupported advanced-search field",
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SearchOperator {
    Contains,
    DoesNotContain,
    Is,
    IsNot,
    BeginsWith,
    EndsWith,
    IsEmpty,
    IsNotEmpty,
}

impl SearchOperator {
    pub fn parse(value: &str) -> Result<Self> {
        match value.to_ascii_lowercase().replace(['-', '_'], "").as_str() {
            "contains" => Ok(Self::Contains),
            "doesnotcontain" | "notcontains" => Ok(Self::DoesNotContain),
            "is" => Ok(Self::Is),
            "isnot" => Ok(Self::IsNot),
            "beginswith" | "startswith" => Ok(Self::BeginsWith),
            "endswith" => Ok(Self::EndsWith),
            "isempty" | "empty" => Ok(Self::IsEmpty),
            "isnotempty" | "notempty" => Ok(Self::IsNotEmpty),
            _ => Err(Error::invalid(
                "search operator",
                "unsupported advanced-search operator",
            )),
        }
    }

    fn matches(self, haystack: &str, needle: &str) -> bool {
        let haystack = haystack.to_lowercase();
        let needle = needle.to_lowercase();
        match self {
            Self::Contains => haystack.contains(&needle),
            Self::DoesNotContain => !haystack.contains(&needle),
            Self::Is => haystack == needle,
            Self::IsNot => haystack != needle,
            Self::BeginsWith => haystack.starts_with(&needle),
            Self::EndsWith => haystack.ends_with(&needle),
            Self::IsEmpty => haystack.trim().is_empty(),
            Self::IsNotEmpty => !haystack.trim().is_empty(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchClause {
    pub field: SearchField,
    pub operator: SearchOperator,
    pub value: String,
}

impl SearchClause {
    pub fn matches(&self, item: &Item) -> bool {
        let values: Vec<String> = match self.field {
            SearchField::Any => {
                let mut values = vec![item.title()];
                values.extend(item.creators.iter().map(|creator| creator.name.display()));
                values.extend(item.fields.values().map(|value| value.as_text()));
                values.extend(item.tags.iter().cloned());
                values
            }
            SearchField::Title => vec![item.title()],
            SearchField::Creator => item
                .creators
                .iter()
                .map(|creator| creator.name.display())
                .collect(),
            SearchField::Tag => item.tags.iter().cloned().collect(),
            SearchField::Date => item
                .fields
                .get("date")
                .map(|value| vec![value.as_text()])
                .unwrap_or_default(),
            SearchField::Doi => item
                .fields
                .get("DOI")
                .or_else(|| item.fields.get("doi"))
                .map(|value| vec![value.as_text()])
                .unwrap_or_default(),
            SearchField::Publication => [
                item.fields.get("publicationTitle"),
                item.fields.get("bookTitle"),
            ]
            .into_iter()
            .flatten()
            .map(|value| value.as_text())
            .collect(),
            SearchField::Abstract => item
                .fields
                .get("abstractNote")
                .map(|value| vec![value.as_text()])
                .unwrap_or_default(),
            SearchField::ItemKind => vec![item.kind.as_str().to_owned()],
        };
        if matches!(
            self.operator,
            SearchOperator::DoesNotContain | SearchOperator::IsNot | SearchOperator::IsEmpty
        ) && values.is_empty()
        {
            return true;
        }
        values
            .iter()
            .any(|value| self.operator.matches(value, &self.value))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SearchJoinMode {
    All,
    Any,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdvancedSearchQuery {
    pub join: SearchJoinMode,
    pub clauses: Vec<SearchClause>,
}

impl AdvancedSearchQuery {
    pub fn validate(&self) -> Result<()> {
        if self.clauses.is_empty() {
            return Err(Error::invalid(
                "advanced search",
                "at least one clause is required",
            ));
        }
        Ok(())
    }

    pub fn matches(&self, item: &Item) -> bool {
        match self.join {
            SearchJoinMode::All => self.clauses.iter().all(|clause| clause.matches(item)),
            SearchJoinMode::Any => self.clauses.iter().any(|clause| clause.matches(item)),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedSearch {
    pub id: crate::SavedSearchId,
    pub library_id: LibraryId,
    pub name: String,
    pub query: AdvancedSearchQuery,
}

impl SavedSearch {
    pub fn validate(&self) -> Result<()> {
        if self.name.trim().is_empty() {
            return Err(Error::invalid("saved search", "name cannot be empty"));
        }
        self.query.validate()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Collection {
    pub id: CollectionId,
    pub library_id: LibraryId,
    pub parent_id: Option<CollectionId>,
    pub name: String,
    pub item_ids: BTreeSet<ItemId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Feed {
    pub id: crate::FeedId,
    pub library_id: LibraryId,
    pub url: String,
    pub title: String,
    pub last_refreshed: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeedEntry {
    pub id: crate::FeedEntryId,
    pub feed_id: crate::FeedId,
    pub guid: String,
    pub title: String,
    pub url: Option<String>,
    pub summary: String,
    pub published: Option<String>,
    pub read: bool,
    pub item_id: Option<ItemId>,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub authors: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RelationshipKind {
    Cites,
    CitedBy,
    References,
    ReferencedBy,
    AuthoredBy,
    RelatedAuthor,
    Topic,
    NoteLink,
    EvidenceFor,
    EvidenceAgainst,
    UserRelated,
    ExternalMatch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Provenance {
    User,
    ImportedMetadata,
    PdfExtraction,
    OpenAlex,
    Inferred,
    ExternalRecord,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GraphEdge {
    pub source: ItemId,
    pub target: ItemId,
    pub kind: RelationshipKind,
    pub provenance: Provenance,
    pub confidence: f32,
    pub evidence: Option<String>,
}

impl GraphEdge {
    pub fn validate(&self) -> Result<()> {
        if self.source == self.target {
            return Err(Error::invalid(
                "graph edge",
                "self-edges are not valid research relationships",
            ));
        }
        if !(0.0..=1.0).contains(&self.confidence) {
            return Err(Error::invalid(
                "graph edge",
                "confidence must be between 0 and 1",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReadingStatus {
    Queued,
    Reading,
    Skimmed,
    Read,
    Archived,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadingQueueEntry {
    pub item_id: ItemId,
    pub status: ReadingStatus,
    pub position: u32,
    pub priority: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HypothesisEvent {
    pub at: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hypothesis {
    pub statement: String,
    pub confidence: u8,
    pub evidence_item_ids: BTreeSet<ItemId>,
    #[serde(default)]
    pub history: Vec<HypothesisEvent>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ResearchQuestionStatus {
    #[default]
    Open,
    Closed,
}

fn default_question_priority() -> u8 {
    3
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResearchQuestion {
    pub text: String,
    pub item_ids: BTreeSet<ItemId>,
    #[serde(default = "default_question_priority")]
    pub priority: u8,
    #[serde(default)]
    pub status: ResearchQuestionStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EvidenceSourceKind {
    Item,
    Note,
    Annotation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EvidencePolarity {
    Supports,
    Contradicts,
    Neutral,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidenceCard {
    pub id: crate::EvidenceId,
    pub hypothesis_index: usize,
    pub source_item_id: ItemId,
    pub source_kind: EvidenceSourceKind,
    pub polarity: EvidencePolarity,
    pub quote: String,
    pub comment: String,
    pub position: u32,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Workspace {
    pub id: WorkspaceId,
    pub library_id: LibraryId,
    pub name: String,
    pub questions: Vec<ResearchQuestion>,
    pub hypotheses: Vec<Hypothesis>,
    pub reading_queue: Vec<ReadingQueueEntry>,
    #[serde(default)]
    pub evidence_board: Vec<EvidenceCard>,
    pub notes: BTreeSet<NoteId>,
}

pub mod time {
    pub fn now_iso8601() -> String {
        unix_iso8601(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs() as i64,
        )
    }

    pub fn unix_iso8601(unix: i64) -> String {
        let Ok(datetime) = time::OffsetDateTime::from_unix_timestamp(unix) else {
            return "1970-01-01T00:00:00Z".to_owned();
        };
        datetime
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap_or_else(|_| "1970-01-01T00:00:00Z".to_owned())
            .replace("+00:00", "Z")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_rejects_empty_field_key() {
        let mut item = Item::new(LibraryId::new(), ItemKind::JournalArticle);
        assert!(item.set_field("", "bad").is_err());
    }

    #[test]
    fn item_kind_round_trips_reference_names() {
        for kind in [
            ItemKind::JournalArticle,
            ItemKind::ConferencePaper,
            ItemKind::TvBroadcast,
        ] {
            assert_eq!(ItemKind::parse(kind.as_str()).unwrap(), kind);
        }
    }

    #[test]
    fn graph_edges_reject_self_edges() {
        let id = ItemId::new();
        let edge = GraphEdge {
            source: id,
            target: id,
            kind: RelationshipKind::Cites,
            provenance: Provenance::User,
            confidence: 1.0,
            evidence: None,
        };
        assert!(edge.validate().is_err());
    }

    #[test]
    fn timestamps_are_utc_iso8601() {
        assert_eq!(time::unix_iso8601(0), "1970-01-01T00:00:00Z");
    }

    #[test]
    fn legacy_research_question_json_defaults_priority_and_open_status() {
        let question: ResearchQuestion =
            serde_json::from_str(r#"{"text":"Legacy question","item_ids":[]}"#).unwrap();
        assert_eq!(question.priority, 3);
        assert_eq!(question.status, ResearchQuestionStatus::Open);
    }

    #[test]
    fn workspace_json_without_evidence_board_defaults_to_empty_board() {
        let workspace: Workspace = serde_json::from_str(
            r#"{
                "id":"00000000-0000-0000-0000-000000000001",
                "library_id":"00000000-0000-0000-0000-000000000002",
                "name":"Legacy workspace",
                "questions":[],
                "hypotheses":[],
                "reading_queue":[],
                "notes":[]
            }"#,
        )
        .unwrap();
        assert!(workspace.evidence_board.is_empty());
    }
}
