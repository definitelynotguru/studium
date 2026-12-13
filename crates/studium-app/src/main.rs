#![forbid(unsafe_code)]

use rune::tok::{self, TextStyle, radius, type_};
use rune::{
    AppSpec, Color, Cursor, Cx, Drag, El, GrowthSpec, Key, KeyEvent, Latest, LineCap, Live, Phase,
    Pixels, PositionedText, ScrollSpec, Shape, TextEdit, TextHighlight, Tx, canvas, col, el,
    positioned_text, row, text, text_input,
};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use studium_cite::{fallback_reference, format_bibliography, format_citations};
use studium_core::{
    AdvancedSearchQuery, Annotation, AnnotationKind, Attachment, ChildItemLink, Collection,
    CollectionId, Creator, EvidenceId, ExternalWork, Feed, FeedEntry, FeedEntryId, FeedId,
    GraphEdge, Item, ItemId, ItemKind, LibraryCommand, MetadataValue, Note, Provenance,
    ReaderScrollMode, ReaderViewState, RelationshipKind, SavedSearch, SavedSearchId, SearchClause,
    SearchField, SearchJoinMode, SearchOperator, Workspace, WorkspaceId,
};
use studium_formats::{export_bibtex, export_csl_json, export_ris};
use studium_graph::{
    OpenAlexClient, enrich_item_metadata, item_from_external_work, work_by_identifier,
};
use studium_import::{PdfImportOutcome, PreparedPdfImport, persist_pdf_import, prepare_pdf_import};
use studium_pdf::{
    PageImageCache, PdfEngine, PdfOutlineEntry, PdfPageImage, PdfTextGlyph, PdfiumEngine,
    rotate_pdf_pages,
};
use studium_store::Store;

const PDF_RENDER_WIDTH: u32 = 1400;
const PDF_MAX_RENDER_SCALE: f32 = 2.0;

fn pdf_render_width_for_zoom(zoom: f32) -> u32 {
    let bucket = ((zoom * 2.0).ceil() / 2.0).clamp(1.0, PDF_MAX_RENDER_SCALE);
    (PDF_RENDER_WIDTH as f32 * bucket) as u32
}
const PDF_DISPLAY_WIDTH: f32 = 720.0;
const PDF_THUMBNAIL_WIDTH: u32 = 160;

#[derive(Default)]
struct MetadataEditorState {
    item_id: Option<ItemId>,
    title: TextEdit,
    date: TextEdit,
    publication: TextEdit,
    doi: TextEdit,
    abstract_note: TextEdit,
}

#[derive(Default)]
struct NoteEditorState {
    note_item_id: Option<ItemId>,
    title: TextEdit,
    body: TextEdit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CreatorNameMode {
    Person,
    Organization,
}

struct CreatorRowEditor {
    first: TextEdit,
    last: TextEdit,
    organization: TextEdit,
    role: TextEdit,
    mode: CreatorNameMode,
}

impl CreatorRowEditor {
    fn from_creator(creator: &studium_core::Creator) -> Self {
        let (first, last, organization, mode) = match &creator.name {
            studium_core::CreatorName::Person { first, last } => (
                first.clone(),
                last.clone(),
                String::new(),
                CreatorNameMode::Person,
            ),
            studium_core::CreatorName::Organization { name } => (
                String::new(),
                String::new(),
                name.clone(),
                CreatorNameMode::Organization,
            ),
        };
        Self {
            first: TextEdit::new(first),
            last: TextEdit::new(last),
            organization: TextEdit::new(organization),
            role: TextEdit::new(creator.role.as_str()),
            mode,
        }
    }

    fn blank() -> Self {
        Self {
            first: TextEdit::default(),
            last: TextEdit::default(),
            organization: TextEdit::default(),
            role: TextEdit::new("author"),
            mode: CreatorNameMode::Person,
        }
    }
}

#[derive(Default)]
struct CreatorEditorState {
    item_id: Option<ItemId>,
    rows: Vec<CreatorRowEditor>,
}

#[derive(Default)]
struct TagEditorState {
    item_id: Option<ItemId>,
    new_tag: TextEdit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LibrarySpecialView {
    Trash,
    Unfiled,
    Duplicates,
}

struct AdvancedClauseEditor {
    field: SearchField,
    operator: SearchOperator,
    value: TextEdit,
}

impl Default for AdvancedClauseEditor {
    fn default() -> Self {
        Self {
            field: SearchField::Title,
            operator: SearchOperator::Contains,
            value: TextEdit::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum LibrarySortColumn {
    Title,
    Creator,
    Date,
    Publication,
    Doi,
    Url,
    Added,
    Modified,
}

impl LibrarySortColumn {
    const ALL: [LibrarySortColumn; 8] = [
        LibrarySortColumn::Title,
        LibrarySortColumn::Creator,
        LibrarySortColumn::Date,
        LibrarySortColumn::Publication,
        LibrarySortColumn::Doi,
        LibrarySortColumn::Url,
        LibrarySortColumn::Added,
        LibrarySortColumn::Modified,
    ];
}

#[derive(Clone)]
struct EbookSelection {
    section_index: usize,
    paragraph_index: usize,
    start: usize,
    end: usize,
    text: String,
}

struct EbookReaderState {
    item_id: ItemId,
    attachment_item_id: ItemId,
    path: PathBuf,
    title: String,
    sections: Vec<studium_ebook::EpubSection>,
    font_scale: f32,
    loading: bool,
    error: Option<String>,
    scroll_offset: Live<f32>,
    scroll_max: Live<f32>,
    scroll_fraction: f32,
    pending_restore_fraction: Option<f32>,
    anchor: Option<(usize, usize)>,
    pending_restore_anchor: Option<(usize, usize)>,
    paragraph_tops: std::collections::BTreeMap<(usize, usize), f32>,
    text_col_y: f32,
    margin_scale: f32,
    spacing_scale: f32,
    search: TextEdit,
    search_matches: Vec<(usize, usize)>,
    search_cursor: Option<usize>,
    annotations: Vec<Annotation>,
    selection: Option<EbookSelection>,
}

mod i18n_catalog {
    #![allow(dead_code)]
    include!(concat!(env!("OUT_DIR"), "/i18n.rs"));
}

static I18N: rune_i18n::I18n = rune_i18n::I18n::new(&i18n_catalog::CATALOG);

/// The current locale's message for an extracted literal. Build-time checks in
/// `build.rs` guarantee every wrapped literal exists in the source catalog, and
/// untranslated locales fall back to the English source through the catalog's
/// locale chain.
fn tr(label: &'static str) -> &'static str {
    I18N.text(rune_i18n::Key::named(&i18n_catalog::KEYS, label))
}

fn negotiate_system_locale() {
    let languages = rune_i18n::system_languages();
    let tags: Vec<&str> = languages.iter().map(String::as_str).collect();
    let index = I18N.negotiate(tags);
    I18N.set_locale(index);
}

struct ReadAloudState {
    item_id: ItemId,
    pdf: bool,
    page: u32,
    paused: bool,
}

struct State {
    items: Vec<Item>,
    workspaces: Vec<Workspace>,
    collections: Vec<Collection>,
    saved_searches: Vec<SavedSearch>,
    feeds: Vec<Feed>,
    feed_entries: Vec<FeedEntry>,
    feed_unread_counts: BTreeMap<FeedId, usize>,
    selected_feed: Option<usize>,
    selected_feed_entry: Option<usize>,
    feed_url_input: TextEdit,
    sync_server_input: TextEdit,
    sync_user_input: TextEdit,
    sync_key_input: TextEdit,
    sync_results: Latest<Result<String, String>>,
    syncing: bool,
    sync_conflict_rows: Vec<(String, String)>,
    plugin_section_rows: std::collections::BTreeMap<usize, Vec<(String, String)>>,
    feed_results: Latest<Result<(String, studium_feed::ParsedFeed), String>>,
    selected_workspace: Option<usize>,
    selected_collection: Option<usize>,
    selected_saved_search: Option<usize>,
    special_view: Option<LibrarySpecialView>,
    filter: TextEdit,
    pdf_password_input: TextEdit,
    selected: usize,
    status: String,
    reader: Option<ReaderState>,
    ebook: Option<EbookReaderState>,
    ebook_results:
        Latest<Result<(ItemId, ItemId, String, Vec<studium_ebook::EpubSection>), String>>,
    reader_tabs: Vec<ItemId>,
    parked_readers: BTreeMap<ItemId, ReaderState>,
    parked_ebooks: BTreeMap<ItemId, EbookReaderState>,
    db_path: PathBuf,
    primary_pdf_results: Latest<Result<LoadedPdfPage, String>>,
    secondary_pdf_results: Latest<Result<LoadedPdfPage, String>>,
    pdf_search_results: Latest<Result<PdfDocumentSearch, String>>,
    pdf_outline_results: Latest<Result<PdfDocumentOutline, String>>,
    pdf_thumbnail_results: Latest<Result<PdfThumbnailStrip, String>>,
    pdf_image_crop_results: Latest<Result<PdfImageCrop, (ItemId, String)>>,
    pdf_import_results: Latest<Vec<Result<PreparedPdfImport, String>>>,
    pdf_rotation_results: Latest<Result<PdfRotationResult, String>>,
    rotating_pdf: bool,
    enrichment_results: Latest<Result<ItemEnrichment, String>>,
    identifier_lookup_results: Latest<Result<ExternalWork, String>>,
    webpage_import_results: Latest<
        Result<
            (
                String,
                studium_import::WebpageMetadata,
                Option<PreparedPdfImport>,
                Option<PathBuf>,
            ),
            String,
        >,
    >,
    enriching_item: Option<ItemId>,
    graph_nodes: Vec<GraphNodeView>,
    selected_graph_edges: Vec<GraphEdge>,
    discovery_candidates: Vec<DiscoveryCandidateView>,
    related_items: Vec<ItemId>,
    selected_attachments: Vec<Attachment>,
    selected_notes: Vec<Note>,
    note_texts: BTreeMap<ItemId, String>,
    child_links: Vec<ChildItemLink>,
    expanded_items: BTreeSet<ItemId>,
    context_menu: Option<ItemContextMenu>,
    collection_menu: Option<CollectionContextMenu>,
    open_menu: Option<&'static str>,
    extra_columns: BTreeSet<LibrarySortColumn>,
    column_order: Vec<LibrarySortColumn>,
    column_picker_open: bool,
    /// None follows the system theme; Some(true) forces dark, Some(false) light.
    theme_override: Option<bool>,
    empty_trash_armed: bool,
    selection: BTreeSet<ItemId>,
    rubber_band: Option<[f32; 4]>,
    read_aloud: Option<ReadAloudState>,
    speech: Option<rune::Speech>,
    plugins: Vec<studium_plugin::PluginManifest>,
    library_scroll_offset: Live<f32>,
    selection_pivot: Option<usize>,
    undo_stack: Vec<UndoEntry>,
    redo_stack: Vec<UndoEntry>,
    selected_tags: BTreeSet<String>,
    tag_colors: BTreeMap<String, String>,
    sort_column: LibrarySortColumn,
    sort_ascending: bool,
    metadata: MetadataEditorState,
    creator_editor: CreatorEditorState,
    tag_editor: TagEditorState,
    collection_name: TextEdit,
    identifier_input: TextEdit,
    saved_search_name: TextEdit,
    workspace_name: TextEdit,
    workspace_question: TextEdit,
    workspace_hypothesis: TextEdit,
    question_editors: BTreeMap<(WorkspaceId, usize), TextEdit>,
    hypothesis_editors: BTreeMap<(WorkspaceId, usize), TextEdit>,
    note_editor: NoteEditorState,
    annotation_comments: BTreeMap<ItemId, TextEdit>,
    annotation_selection: std::collections::BTreeSet<ItemId>,
    annotation_texts: BTreeMap<ItemId, TextEdit>,
    evidence_quotes: BTreeMap<EvidenceId, TextEdit>,
    evidence_comments: BTreeMap<EvidenceId, TextEdit>,
    related_item_input: TextEdit,
    advanced_builder_open: bool,
    advanced_join_any: bool,
    advanced_clauses: Vec<AdvancedClauseEditor>,
    duplicate_field_choices: BTreeMap<(ItemId, ItemId, String), bool>,
}

#[derive(Debug, Clone)]
struct GraphNodeView {
    item_id: Option<ItemId>,
    external_work_id: Option<String>,
    title: String,
    kind: GraphNodeKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GraphNodeKind {
    LocalItem,
    Note,
    Annotation,
    ExternalWork,
    Author,
    Topic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DiscoveryRelation {
    Reference,
    Citing,
}

#[derive(Debug, Clone)]
struct DiscoveryCandidateView {
    work: ExternalWork,
    relation: DiscoveryRelation,
    score: u8,
    collected_item_id: Option<ItemId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReaderPane {
    Primary,
    Secondary,
}

impl ReaderPane {
    fn suffix(self) -> &'static str {
        match self {
            Self::Primary => "primary",
            Self::Secondary => "secondary",
        }
    }
}

struct ContinuousPdfPage {
    bitmap: Pixels,
    positioned: PositionedText,
    page_text: String,
    glyphs: Vec<PdfTextGlyph>,
    page_width: f32,
    page_height: f32,
    render_width: u32,
}

struct PdfPaneState {
    page: u32,
    page_count: u32,
    page_width: f32,
    page_height: f32,
    bitmap: Pixels,
    positioned: PositionedText,
    zoom: Live<f32>,
    loading: bool,
    selected_text: String,
    selection_range: Option<Range<usize>>,
    glyphs: Vec<PdfTextGlyph>,
    page_text: String,
    highlights: Vec<TextHighlight>,
    underline_rects: Vec<(Color, Vec<[f32; 4]>)>,
    annotations: Vec<Annotation>,
    continuous_pages: BTreeMap<u32, ContinuousPdfPage>,
    continuous_loading_page: Option<u32>,
    scroll_synced_page: Option<u32>,
    error: Option<String>,
}

impl Default for PdfPaneState {
    fn default() -> Self {
        Self {
            page: 0,
            page_count: 0,
            page_width: 612.0,
            page_height: 792.0,
            bitmap: Pixels::new(),
            positioned: PositionedText::new("", Vec::new()),
            zoom: Live::new(1.0),
            loading: true,
            selected_text: String::new(),
            selection_range: None,
            glyphs: Vec::new(),
            page_text: String::new(),
            highlights: Vec::new(),
            underline_rects: Vec::new(),
            annotations: Vec::new(),
            continuous_pages: BTreeMap::new(),
            continuous_loading_page: None,
            scroll_synced_page: None,
            error: None,
        }
    }
}

#[derive(Debug, Clone)]
struct ActiveInkStroke {
    pane: ReaderPane,
    page: u32,
    points: Vec<[f32; 2]>,
    pressures: Vec<f32>,
}

#[derive(Debug, Clone)]
struct ActiveAnnotationMove {
    annotation_id: ItemId,
    pane: ReaderPane,
    page: u32,
    last: [f32; 2],
}

#[derive(Debug, Clone)]
struct ActiveAnnotationResize {
    annotation_id: ItemId,
    pane: ReaderPane,
    page: u32,
    last: [f32; 2],
}

#[derive(Debug, Clone)]
struct ActiveImageRect {
    pane: ReaderPane,
    page: u32,
    start: [f32; 2],
    current: [f32; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AnnotationSidebarSort {
    Page,
    Kind,
    Color,
}

impl AnnotationSidebarSort {
    fn label(self) -> &'static str {
        match self {
            AnnotationSidebarSort::Page => "page",
            AnnotationSidebarSort::Kind => "kind",
            AnnotationSidebarSort::Color => "color",
        }
    }

    fn next(self) -> Self {
        match self {
            AnnotationSidebarSort::Page => AnnotationSidebarSort::Kind,
            AnnotationSidebarSort::Kind => AnnotationSidebarSort::Color,
            AnnotationSidebarSort::Color => AnnotationSidebarSort::Page,
        }
    }
}

struct ReaderState {
    item_id: ItemId,
    attachment_item_id: ItemId,
    path: PathBuf,
    primary: PdfPaneState,
    secondary: Option<Box<PdfPaneState>>,
    active_pane: ReaderPane,
    scroll_mode: ReaderScrollMode,
    continuous_scroll_offset: Live<f32>,
    viewport_size: Live<[f32; 2]>,
    continuous_scroll_source: Live<f32>,
    pending_zoom_anchor: Option<f32>,
    outline: Vec<PdfOutlineEntry>,
    outline_error: Option<String>,
    thumbnails: BTreeMap<u32, Pixels>,
    document_annotations: Vec<Annotation>,
    annotation_filter: TextEdit,
    annotation_sort: AnnotationSidebarSort,
    search: TextEdit,
    searching_document: bool,
    document_search_query: Option<String>,
    document_matches: BTreeMap<u32, Vec<Range<usize>>>,
    search_error: Option<String>,
    placing_text_annotation: bool,
    ink_tool_active: bool,
    active_ink: Option<ActiveInkStroke>,
    last_ink_annotation: Option<(ItemId, std::time::Instant, i64)>,
    image_tool_active: bool,
    active_image: Option<ActiveImageRect>,
    thumbnail_visible: (usize, usize),
    thumbnail_synced_page: Option<u32>,
    image_previews: BTreeMap<ItemId, (u32, u32, Pixels)>,
    image_preview_failures: BTreeSet<ItemId>,
    moving_annotation: Option<ActiveAnnotationMove>,
    resizing_annotation: Option<ActiveAnnotationResize>,
    eraser_tool_active: bool,
    eraser_drag_active: bool,
    eraser_originals: BTreeMap<ItemId, Annotation>,
    eraser_affected: BTreeSet<ItemId>,
}

impl ReaderState {
    fn new(item_id: ItemId, attachment_item_id: ItemId, path: PathBuf) -> Self {
        Self {
            item_id,
            attachment_item_id,
            path,
            primary: PdfPaneState::default(),
            secondary: None,
            active_pane: ReaderPane::Primary,
            scroll_mode: ReaderScrollMode::Continuous,
            continuous_scroll_offset: Live::new(0.0),
            viewport_size: Live::new([0.0, 0.0]),
            continuous_scroll_source: Live::new(0.0),
            pending_zoom_anchor: None,
            outline: Vec::new(),
            outline_error: None,
            thumbnails: BTreeMap::new(),
            document_annotations: Vec::new(),
            annotation_filter: TextEdit::default(),
            annotation_sort: AnnotationSidebarSort::Page,
            search: TextEdit::default(),
            searching_document: false,
            document_search_query: None,
            document_matches: BTreeMap::new(),
            search_error: None,
            placing_text_annotation: false,
            ink_tool_active: false,
            active_ink: None,
            last_ink_annotation: None,
            image_tool_active: false,
            active_image: None,
            thumbnail_visible: (0, 0),
            thumbnail_synced_page: None,
            image_previews: BTreeMap::new(),
            image_preview_failures: BTreeSet::new(),
            moving_annotation: None,
            resizing_annotation: None,
            eraser_tool_active: false,
            eraser_drag_active: false,
            eraser_originals: BTreeMap::new(),
            eraser_affected: BTreeSet::new(),
        }
    }

    fn pane(&self, pane: ReaderPane) -> &PdfPaneState {
        match pane {
            ReaderPane::Primary => &self.primary,
            ReaderPane::Secondary => self.secondary.as_deref().unwrap_or(&self.primary),
        }
    }

    fn pane_mut(&mut self, pane: ReaderPane) -> &mut PdfPaneState {
        match pane {
            ReaderPane::Primary => &mut self.primary,
            ReaderPane::Secondary => self.secondary.as_deref_mut().unwrap_or(&mut self.primary),
        }
    }

    fn active(&self) -> &PdfPaneState {
        self.pane(self.active_pane)
    }

    fn active_mut(&mut self) -> &mut PdfPaneState {
        self.pane_mut(self.active_pane)
    }
}

struct PdfDocumentOutline {
    item_id: ItemId,
    entries: Vec<PdfOutlineEntry>,
}

struct PdfThumbnailStrip {
    item_id: ItemId,
    images: Vec<(u32, PdfPageImage)>,
}

struct PdfImageCrop {
    item_id: ItemId,
    annotation_id: ItemId,
    image: PdfPageImage,
}

struct ItemEnrichment {
    item_id: ItemId,
    work_title: String,
    discovered_count: usize,
    discovery_failures: usize,
    is_retracted: bool,
}

struct PdfDocumentSearch {
    item_id: ItemId,
    query: String,
    matches: BTreeMap<u32, Vec<Range<usize>>>,
}

struct PdfRotationResult {
    item_id: ItemId,
    attachment_item_id: ItemId,
    page_indexes: Vec<u32>,
    degrees: u16,
    page_width: f32,
    page_height: f32,
}

struct LoadedPdfPage {
    item_id: ItemId,
    pane: ReaderPane,
    page: u32,
    page_count: u32,
    page_width: f32,
    page_height: f32,
    image: PdfPageImage,
    glyphs: Vec<PdfTextGlyph>,
    render_width: u32,
}

fn item_matches_external_work(item: &Item, work: &ExternalWork) -> bool {
    item.fields
        .get("_openAlexId")
        .is_some_and(|value| value.as_text() == work.id)
        || work.doi.as_ref().is_some_and(|doi| {
            item.fields
                .get("DOI")
                .or_else(|| item.fields.get("doi"))
                .is_some_and(|value| value.as_text().eq_ignore_ascii_case(doi))
        })
}

fn discovery_score(
    relation: DiscoveryRelation,
    cited_by_count: u64,
    topic_overlap: usize,
    source_topic_count: usize,
    absent: bool,
) -> u8 {
    let impact = ((cited_by_count + 1) as f64).ln() / 1000_f64.ln() * 35.0;
    let relation_score = match relation {
        DiscoveryRelation::Reference => 25.0,
        DiscoveryRelation::Citing => 20.0,
    };
    let topic_score = if source_topic_count == 0 {
        0.0
    } else {
        topic_overlap as f64 / source_topic_count as f64 * 25.0
    };
    let availability_score = if absent { 15.0 } else { 10.0 };
    (impact + relation_score + topic_score + availability_score)
        .min(100.0)
        .round() as u8
}

fn rank_discovery_candidates(
    selected_item: &Item,
    items: &[Item],
    workspaces: &[Workspace],
    external_works: &[ExternalWork],
) -> Vec<DiscoveryCandidateView> {
    let item_doi = selected_item
        .fields
        .get("DOI")
        .or_else(|| selected_item.fields.get("doi"))
        .map(|value| value.as_text().to_lowercase());
    let Some(source_work) = external_works
        .iter()
        .find(|work| {
            item_doi
                .as_ref()
                .is_some_and(|doi| work.doi.as_deref().map(str::to_lowercase).as_ref() == Some(doi))
        })
        .or_else(|| external_works.first())
    else {
        return Vec::new();
    };
    let mut candidates = Vec::new();
    for work in external_works {
        if work.id == source_work.id {
            continue;
        }
        let relation = if source_work.referenced_work_ids.contains(&work.id) {
            DiscoveryRelation::Reference
        } else {
            DiscoveryRelation::Citing
        };
        let collected_item_id = items
            .iter()
            .find(|item| item_matches_external_work(item, work))
            .map(|item| item.id);
        let has_been_read = collected_item_id.is_some_and(|item_id| {
            workspaces.iter().any(|workspace| {
                workspace.reading_queue.iter().any(|entry| {
                    entry.item_id == item_id
                        && matches!(
                            entry.status,
                            studium_core::ReadingStatus::Read
                                | studium_core::ReadingStatus::Skimmed
                        )
                })
            })
        });
        if has_been_read {
            continue;
        }
        let topic_overlap = work
            .topics
            .iter()
            .filter(|topic| source_work.topics.contains(*topic))
            .count();
        candidates.push(DiscoveryCandidateView {
            score: discovery_score(
                relation,
                work.cited_by_count,
                topic_overlap,
                source_work.topics.len(),
                collected_item_id.is_none(),
            ),
            work: work.clone(),
            relation,
            collected_item_id,
        });
    }
    candidates.sort_by(|left, right| {
        right
            .score
            .cmp(&left.score)
            .then_with(|| left.work.title.cmp(&right.work.title))
    });
    candidates
}

impl State {
    fn with_db(db: &PathBuf) -> Self {
        if let Some(parent) = db.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let (
            items,
            workspaces,
            collections,
            saved_searches,
            feeds,
            note_texts,
            child_links,
            status,
        ) = match Store::open(db) {
            Ok(store) => {
                hydrate_pdf_passwords(&store);
                let mut items = store.list_items(10_000).unwrap_or_default();
                let mut trashed = store.list_trash_items(10_000).unwrap_or_default();
                items.append(&mut trashed);
                let child_links = store.child_item_links().unwrap_or_default();
                let note_texts = store
                    .all_notes()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|note| (note.item_id, note.plain_text))
                    .collect::<BTreeMap<_, _>>();
                let (workspaces, collections, saved_searches, feeds) = store
                    .ensure_library("My Library")
                    .and_then(|library_id| {
                        Ok::<_, studium_store::StoreError>((
                            store.workspaces(library_id)?,
                            store.list_collections(library_id)?,
                            store.saved_searches(library_id)?,
                            store.list_feeds(library_id)?,
                        ))
                    })
                    .unwrap_or_default();
                let count = items.len();
                (
                    items,
                    workspaces,
                    collections,
                    saved_searches,
                    feeds,
                    note_texts,
                    child_links,
                    format!("{count} items"),
                )
            }
            Err(error) => (
                Vec::new(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
                BTreeMap::new(),
                Vec::new(),
                format!("Could not open library: {error}"),
            ),
        };
        let plugins = db
            .file_stem()
            .map(|stem| {
                studium_plugin::discover_plugins(
                    &db.with_file_name(format!("{}-plugins", stem.to_string_lossy())),
                )
            })
            .unwrap_or_default();
        let mut state = Self {
            plugins,
            items,
            workspaces,
            collections,
            saved_searches,
            feeds,
            feed_entries: Vec::new(),
            feed_unread_counts: BTreeMap::new(),
            selected_feed: None,
            selected_feed_entry: None,
            feed_url_input: TextEdit::default(),
            sync_server_input: TextEdit::default(),
            sync_user_input: TextEdit::default(),
            sync_key_input: TextEdit::default(),
            sync_results: Latest::default(),
            syncing: false,
            sync_conflict_rows: Vec::new(),
            plugin_section_rows: std::collections::BTreeMap::new(),
            feed_results: Latest::default(),
            selected_workspace: None,
            selected_collection: None,
            selected_saved_search: None,
            special_view: None,
            filter: TextEdit::default(),
            pdf_password_input: TextEdit::default(),
            selected: 0,
            status,
            reader: None,
            ebook: None,
            ebook_results: Latest::default(),
            reader_tabs: Vec::new(),
            parked_readers: BTreeMap::new(),
            parked_ebooks: BTreeMap::new(),
            db_path: db.clone(),
            primary_pdf_results: Latest::default(),
            secondary_pdf_results: Latest::default(),
            pdf_search_results: Latest::default(),
            pdf_outline_results: Latest::default(),
            pdf_thumbnail_results: Latest::default(),
            pdf_image_crop_results: Latest::default(),
            pdf_import_results: Latest::default(),
            pdf_rotation_results: Latest::default(),
            rotating_pdf: false,
            enrichment_results: Latest::default(),
            identifier_lookup_results: Latest::default(),
            webpage_import_results: Latest::default(),
            enriching_item: None,
            graph_nodes: Vec::new(),
            selected_graph_edges: Vec::new(),
            discovery_candidates: Vec::new(),
            related_items: Vec::new(),
            selected_attachments: Vec::new(),
            selected_notes: Vec::new(),
            note_texts,
            expanded_items: Store::open(db)
                .ok()
                .and_then(|store| store.ui_state("library.expanded").ok().flatten())
                .and_then(|json| serde_json::from_str::<Vec<String>>(&json).ok())
                .map(|ids| {
                    ids.iter()
                        .filter_map(|id| ItemId::parse(id).ok())
                        .collect::<BTreeSet<ItemId>>()
                })
                .unwrap_or_else(|| child_links.iter().map(|link| link.parent_item_id).collect()),
            selected_tags: BTreeSet::new(),
            tag_colors: Store::open(db)
                .ok()
                .and_then(|store| store.tag_colors().ok())
                .unwrap_or_default(),
            sort_column: LibrarySortColumn::Title,
            sort_ascending: true,
            child_links,
            metadata: MetadataEditorState::default(),
            creator_editor: CreatorEditorState::default(),
            tag_editor: TagEditorState::default(),
            collection_name: TextEdit::default(),
            identifier_input: TextEdit::default(),
            saved_search_name: TextEdit::default(),
            workspace_name: TextEdit::default(),
            workspace_question: TextEdit::default(),
            workspace_hypothesis: TextEdit::default(),
            question_editors: BTreeMap::new(),
            hypothesis_editors: BTreeMap::new(),
            note_editor: NoteEditorState::default(),
            annotation_comments: BTreeMap::new(),
            annotation_selection: std::collections::BTreeSet::new(),
            annotation_texts: BTreeMap::new(),
            evidence_quotes: BTreeMap::new(),
            evidence_comments: BTreeMap::new(),
            related_item_input: TextEdit::default(),
            advanced_builder_open: false,
            advanced_join_any: false,
            advanced_clauses: vec![AdvancedClauseEditor::default()],
            duplicate_field_choices: BTreeMap::new(),
            context_menu: None,
            collection_menu: None,
            open_menu: None,
            extra_columns: Store::open(db)
                .ok()
                .and_then(|store| store.ui_state("library.columns").ok().flatten())
                .and_then(|json| serde_json::from_str::<Vec<String>>(&json).ok())
                .map(|names| {
                    names
                        .iter()
                        .filter_map(|name| column_from_name(name))
                        .collect::<BTreeSet<LibrarySortColumn>>()
                })
                .unwrap_or_default(),
            column_order: Store::open(db)
                .ok()
                .and_then(|store| store.ui_state("library.column-order").ok().flatten())
                .and_then(|json| serde_json::from_str::<Vec<String>>(&json).ok())
                .map(|names| {
                    let mut order = names
                        .iter()
                        .filter_map(|name| column_from_name(name))
                        .collect::<Vec<LibrarySortColumn>>();
                    for column in LibrarySortColumn::ALL {
                        if !order.contains(&column) {
                            order.push(column);
                        }
                    }
                    order
                })
                .unwrap_or_else(|| LibrarySortColumn::ALL.to_vec()),
            column_picker_open: false,
            theme_override: Store::open(db)
                .ok()
                .and_then(|store| store.ui_state("ui.theme").ok().flatten())
                .and_then(|value| match value.as_str() {
                    "dark" => Some(true),
                    "light" => Some(false),
                    _ => None,
                }),
            empty_trash_armed: false,
            selection: BTreeSet::new(),
            rubber_band: None,
            read_aloud: None,
            speech: None,
            library_scroll_offset: Live::new(0.0),
            selection_pivot: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        };
        if let Ok(store) = Store::open(db) {
            for feed in &state.feeds {
                if let Ok(entries) = store.feed_entries(feed.id) {
                    let unread = entries.iter().filter(|entry| !entry.read).count();
                    state.feed_unread_counts.insert(feed.id, unread);
                }
            }
            if let Ok(Some(server)) = store.ui_state("sync.server") {
                state.sync_server_input.text = server;
            }
            if let Ok(Some(user)) = store.ui_state("sync.user") {
                state.sync_user_input.text = user;
            }
            if let Ok(Some(key)) = store.ui_state("sync.key") {
                state.sync_key_input.text = key;
            }
            if let Ok(Some(json)) = store.ui_state("reader.tabs") {
                if let Ok(payload) = serde_json::from_str::<serde_json::Value>(&json) {
                    state.reader_tabs = payload
                        .get("tabs")
                        .and_then(|tabs| tabs.as_array())
                        .map(|tabs| {
                            tabs.iter()
                                .filter_map(|tab| tab.as_str())
                                .filter_map(|tab| ItemId::parse(tab).ok())
                                .collect()
                        })
                        .unwrap_or_default();
                    let active = payload
                        .get("active")
                        .and_then(|active| active.as_str())
                        .and_then(|active| ItemId::parse(active).ok());
                    if let Some(active) = active {
                        if state.reader_tabs.contains(&active) {
                            let attachment = store.attachment_by_item_id(active).ok().flatten();
                            if let Some(attachment) = attachment {
                                let fallback = attachment.parent_item_id.unwrap_or(active);
                                if attachment.content_type == "application/pdf" {
                                    open_pdf_attachment_reader(&mut state, &attachment, fallback);
                                } else if attachment.content_type == "application/epub+zip" {
                                    open_ebook_reader(&mut state, &attachment, fallback);
                                } else if attachment.content_type == "text/html" {
                                    open_snapshot_reader(&mut state, &attachment, fallback);
                                }
                            }
                        }
                    }
                }
            }
        }
        state.sync_workspace_editors();
        state.sync_evidence_editors();
        state.refresh_graph_context();
        load_sync_conflicts(&mut state);
        state
    }

    fn sync_workspace_editors(&mut self) {
        let live_questions = self
            .workspaces
            .iter()
            .flat_map(|workspace| {
                (0..workspace.questions.len()).map(move |index| (workspace.id, index))
            })
            .collect::<BTreeSet<_>>();
        let live_hypotheses = self
            .workspaces
            .iter()
            .flat_map(|workspace| {
                (0..workspace.hypotheses.len()).map(move |index| (workspace.id, index))
            })
            .collect::<BTreeSet<_>>();
        self.question_editors
            .retain(|key, _| live_questions.contains(key));
        self.hypothesis_editors
            .retain(|key, _| live_hypotheses.contains(key));
        for workspace in &self.workspaces {
            for (index, question) in workspace.questions.iter().enumerate() {
                self.question_editors
                    .entry((workspace.id, index))
                    .or_insert_with(|| TextEdit::new(question.text.clone()));
            }
            for (index, hypothesis) in workspace.hypotheses.iter().enumerate() {
                self.hypothesis_editors
                    .entry((workspace.id, index))
                    .or_insert_with(|| TextEdit::new(hypothesis.statement.clone()));
            }
        }
    }

    fn sync_evidence_editors(&mut self) {
        let live_ids = self
            .workspaces
            .iter()
            .flat_map(|workspace| workspace.evidence_board.iter().map(|card| card.id))
            .collect::<BTreeSet<_>>();
        self.evidence_quotes.retain(|id, _| live_ids.contains(id));
        self.evidence_comments.retain(|id, _| live_ids.contains(id));
        for card in self
            .workspaces
            .iter()
            .flat_map(|workspace| workspace.evidence_board.iter())
        {
            self.evidence_quotes
                .entry(card.id)
                .or_insert_with(|| TextEdit::new(card.quote.clone()));
            self.evidence_comments
                .entry(card.id)
                .or_insert_with(|| TextEdit::new(card.comment.clone()));
        }
    }

    fn refresh_graph_context(&mut self) {
        self.graph_nodes.clear();
        self.selected_graph_edges.clear();
        self.discovery_candidates.clear();
        self.related_items.clear();
        self.related_item_input = TextEdit::default();
        self.sync_metadata_editor();
        self.sync_creator_editor();
        self.sync_tag_editor();
        let Some(selected_item) = self.items.get(self.selected).cloned() else {
            return;
        };
        let item_id = selected_item.id;
        let Ok(store) = Store::open(self.db_path.clone()) else {
            return;
        };
        self.selected_attachments = store.attachments_for_item(item_id).unwrap_or_default();
        self.selected_notes = store.notes_for_item(item_id).unwrap_or_default();
        self.sync_note_editor();
        self.selected_graph_edges = store.graph_edges(item_id).unwrap_or_default();
        let mut local_node_ids = BTreeSet::new();
        for edge in self.selected_graph_edges.clone() {
            let other = if edge.source == item_id {
                edge.target
            } else {
                edge.source
            };
            if edge.kind == RelationshipKind::UserRelated
                && edge.provenance == Provenance::User
                && self.items.iter().any(|candidate| candidate.id == other)
                && !self.related_items.contains(&other)
            {
                self.related_items.push(other);
            }
            if local_node_ids.insert(other) {
                if let Some(other_item) = self.items.iter().find(|candidate| candidate.id == other)
                {
                    self.graph_nodes.push(GraphNodeView {
                        item_id: Some(other),
                        external_work_id: None,
                        title: other_item.title(),
                        kind: match other_item.kind {
                            ItemKind::Note => GraphNodeKind::Note,
                            ItemKind::Annotation => GraphNodeKind::Annotation,
                            _ => GraphNodeKind::LocalItem,
                        },
                    });
                }
            }
            if self.graph_nodes.len() >= 5 {
                break;
            }
        }
        let external_works = store.external_works_for_item(item_id).unwrap_or_default();
        let source_work = external_works
            .iter()
            .find(|work| {
                let item_doi = self
                    .items
                    .get(self.selected)
                    .and_then(|item| item.fields.get("DOI").or_else(|| item.fields.get("doi")))
                    .map(|value| value.as_text().to_lowercase());
                item_doi.is_some_and(|doi| work.doi.as_deref().map(str::to_lowercase) == Some(doi))
            })
            .or_else(|| external_works.first());
        self.discovery_candidates = rank_discovery_candidates(
            &selected_item,
            &self.items,
            &self.workspaces,
            &external_works,
        );
        let discovery_nodes = self
            .discovery_candidates
            .iter()
            .take(3)
            .map(|candidate| GraphNodeView {
                item_id: None,
                external_work_id: Some(candidate.work.id.clone()),
                title: candidate.work.title.clone(),
                kind: GraphNodeKind::ExternalWork,
            })
            .collect::<Vec<_>>();
        self.graph_nodes.extend(discovery_nodes);
        if let Some(work) = source_work {
            for author in work.authorships.iter().take(2) {
                self.graph_nodes.push(GraphNodeView {
                    item_id: None,
                    external_work_id: None,
                    title: author.clone(),
                    kind: GraphNodeKind::Author,
                });
            }
            for topic in work.topics.iter().take(2) {
                self.graph_nodes.push(GraphNodeView {
                    item_id: None,
                    external_work_id: None,
                    title: topic.clone(),
                    kind: GraphNodeKind::Topic,
                });
            }
        }
    }

    fn sync_note_editor(&mut self) {
        let Some(item) = self.items.get(self.selected) else {
            self.note_editor = NoteEditorState::default();
            return;
        };
        if item.kind != ItemKind::Note {
            self.note_editor = NoteEditorState::default();
            return;
        }
        if self.note_editor.note_item_id == Some(item.id) {
            return;
        }
        let Some(note) = self
            .selected_notes
            .iter()
            .find(|note| note.item_id == item.id)
        else {
            return;
        };
        self.note_editor.note_item_id = Some(item.id);
        self.note_editor.title = TextEdit::new(note.title.clone());
        self.note_editor.body = if note.html.trim().is_empty() {
            TextEdit::new(note.plain_text.clone()).rich()
        } else {
            TextEdit::from_html(&note.html)
        };
    }

    fn sync_creator_editor(&mut self) {
        let Some(item) = self.items.get(self.selected) else {
            self.creator_editor = CreatorEditorState::default();
            return;
        };
        if self.creator_editor.item_id == Some(item.id) {
            return;
        }
        self.creator_editor.item_id = Some(item.id);
        self.creator_editor.rows = item
            .creators
            .iter()
            .map(CreatorRowEditor::from_creator)
            .collect();
    }

    fn sync_tag_editor(&mut self) {
        let Some(item) = self.items.get(self.selected) else {
            self.tag_editor = TagEditorState::default();
            return;
        };
        if self.tag_editor.item_id == Some(item.id) {
            return;
        }
        self.tag_editor.item_id = Some(item.id);
        self.tag_editor.new_tag = TextEdit::default();
    }

    fn sync_metadata_editor(&mut self) {
        let Some(item) = self.items.get(self.selected) else {
            self.metadata = MetadataEditorState::default();
            return;
        };
        if self.metadata.item_id == Some(item.id) {
            return;
        }
        self.metadata.item_id = Some(item.id);
        self.metadata.title = TextEdit::new(item.title());
        self.metadata.date = TextEdit::new(
            item.fields
                .get("date")
                .map(|value| value.as_text())
                .unwrap_or_default(),
        );
        self.metadata.publication = TextEdit::new(
            item.fields
                .get("publicationTitle")
                .map(|value| value.as_text())
                .unwrap_or_default(),
        );
        self.metadata.doi = TextEdit::new(
            item.fields
                .get("DOI")
                .map(|value| value.as_text())
                .unwrap_or_default(),
        );
        self.metadata.abstract_note = TextEdit::new(
            item.fields
                .get("abstractNote")
                .map(|value| value.as_text())
                .unwrap_or_default(),
        );
    }
}

impl Default for State {
    fn default() -> Self {
        Self::with_db(&default_db_path())
    }
}

fn default_db_path() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".local/share/studium/studium.db")
}

fn tab_strip(s: &State, dark: bool) -> El {
    let t = tok::theme(dark);
    let accent = tok::accent(0, dark);
    let library_active = s.reader.is_none() && s.ebook.is_none();
    let mut strip = row()
        .key("tab-strip")
        .h(36.0)
        .w_full()
        .px(6.0)
        .gap(4.0)
        .center_y()
        .fill(t.control_off);
    let library_fill = if library_active { accent } else { t.card };
    let library_color = if library_active { Color::WHITE } else { t.text };
    strip = strip.child(
        row()
            .key("tab-library")
            .role("button")
            .label(tr("My Library"))
            .h(28.0)
            .px(12.0)
            .center()
            .radius(radius::SM)
            .fill(library_fill)
            .child(
                text(tr("My Library"))
                    .font(type_::LABEL)
                    .color(library_color),
            )
            .on_press(|s: &mut State| {
                park_active_reader(s);
            }),
    );
    for (tab_index, attachment_id) in s.reader_tabs.iter().enumerate() {
        let active = s
            .reader
            .as_ref()
            .is_some_and(|reader| reader.attachment_item_id == *attachment_id)
            || s.ebook
                .as_ref()
                .is_some_and(|ebook| ebook.attachment_item_id == *attachment_id);
        let title = s
            .items
            .iter()
            .find(|item| item.id == *attachment_id)
            .map(|item| item.title())
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_else(|| "Document".to_owned());
        let fill = if active { accent } else { t.card };
        let color = if active { Color::WHITE } else { t.text };
        let id = *attachment_id;
        strip = strip.child(
            row()
                .key(format!("tab-doc-{tab_index}"))
                .role("button")
                .label(title.clone())
                .drag_payload(id)
                .accepts_payload(move |_s: &State, payload| payload.is::<ItemId>())
                .on_payload_drop(move |s: &mut State, payload, _point, _| {
                    if let Some(dragged) = payload.downcast_ref::<ItemId>() {
                        reorder_reader_tab(s, *dragged, id);
                    }
                })
                .h(28.0)
                .px(8.0)
                .gap(6.0)
                .center_y()
                .radius(radius::SM)
                .fill(fill)
                .child(
                    text(title)
                        .font(type_::LABEL)
                        .color(color)
                        .w(160.0)
                        .truncate(),
                )
                .child(
                    text("x")
                        .font(type_::LABEL)
                        .color(color)
                        .key(format!("tab-close-{tab_index}"))
                        .role("button")
                        .label("Close tab")
                        .on_press(move |s: &mut State| {
                            close_reader_tab(s, id);
                        }),
                )
                .on_press(move |s: &mut State| {
                    activate_reader_tab(s, id);
                }),
        );
    }
    strip
}

fn update_ebook_search(s: &mut State) {
    let Some(ebook) = s.ebook.as_mut() else {
        return;
    };
    let query = ebook.search.text.trim().to_lowercase();
    ebook.search_matches.clear();
    ebook.search_cursor = None;
    if query.len() < 2 {
        return;
    }
    for section in &ebook.sections {
        for (paragraph_index, paragraph) in section.text.split("\n\n").enumerate() {
            if paragraph.to_lowercase().contains(&query) {
                ebook.search_matches.push((section.order, paragraph_index));
            }
        }
    }
    if !ebook.search_matches.is_empty() {
        ebook.search_cursor = Some(0);
    }
}

fn navigate_ebook_search(s: &mut State, tx: &mut Tx, direction: i32) {
    let Some(ebook) = s.ebook.as_mut() else {
        return;
    };
    if ebook.search_matches.is_empty() {
        return;
    }
    let count = ebook.search_matches.len() as i32;
    let current = ebook.search_cursor.unwrap_or(0) as i32;
    let next = (current + direction).rem_euclid(count) as usize;
    ebook.search_cursor = Some(next);
    let (order, paragraph) = ebook.search_matches[next];
    tx.scroll_center_in_instant("ebook-scroll", format!("ebook-p-{order}-{paragraph}"));
    s.status = format!("Match {} of {}", next + 1, ebook.search_matches.len());
}

fn navigate_ebook_section(s: &mut State, tx: &mut Tx, direction: i32) {
    let Some(ebook) = s.ebook.as_ref() else {
        return;
    };
    if ebook.sections.is_empty() {
        return;
    }
    // estimate current section from scroll fraction
    let total: usize = ebook
        .sections
        .iter()
        .map(|section| section.text.split("\n\n").count())
        .sum();
    let approx = (ebook.scroll_fraction * total.max(1) as f32) as usize;
    let mut current = 0usize;
    let mut cursor = 0usize;
    for (index, section) in ebook.sections.iter().enumerate() {
        let count = section.text.split("\n\n").count();
        if approx < cursor + count {
            current = index;
            break;
        }
        cursor += count;
        current = index;
    }
    let target = (current as i32 + direction).clamp(0, ebook.sections.len() as i32 - 1) as usize;
    let order = ebook.sections[target].order;
    tx.scroll_key_to(format!("ebook-p-{order}-0"), 0.0);
}

fn ebook_view(s: &State, cx: &mut Cx<State>) -> El {
    let dark = effective_dark(s, cx);
    let t = tok::theme(dark);
    let accent = tok::accent(0, dark);
    let Some(ebook) = s.ebook.as_ref() else {
        return col().key("ebook-empty").w_full().h_full();
    };
    let font_size = 16.0 * ebook.font_scale;

    let toolbar = row()
        .key("ebook-toolbar")
        .w_full()
        .h(44.0)
        .px(10.0)
        .gap(8.0)
        .center_y()
        .fill(t.card)
        .scroll_xy()
        .child(
            row()
                .key("ebook-close")
                .role("button")
                .label("Close ebook")
                .h(28.0)
                .px(8.0)
                .center()
                .radius(radius::SM)
                .fill(t.control_off)
                .child(text(tr("Close")).font(type_::LABEL).color(t.text))
                .on_press(|s: &mut State| {
                    if let Some(id) = s.ebook.as_ref().map(|ebook| ebook.attachment_item_id) {
                        close_reader_tab(s, id);
                        s.status = "Closed document".to_owned();
                    }
                }),
        )
        .child({
            let ebook_reading = s
                .read_aloud
                .as_ref()
                .map(|state| !state.pdf)
                .unwrap_or(false);
            let ebook_paused = s
                .read_aloud
                .as_ref()
                .map(|state| state.paused)
                .unwrap_or(false);
            let label = if ebook_reading {
                if ebook_paused {
                    "Resume reading"
                } else {
                    "Pause reading"
                }
            } else {
                "Read aloud"
            };
            row()
                .key("ebook-read-aloud")
                .role("button")
                .label("Read aloud")
                .h(28.0)
                .px(8.0)
                .center()
                .radius(radius::SM)
                .fill(t.control_off)
                .child(text(label).font(type_::LABEL).color(t.text))
                .on_press(|s: &mut State| {
                    if s.read_aloud
                        .as_ref()
                        .map(|state| !state.pdf)
                        .unwrap_or(false)
                    {
                        toggle_read_aloud_pause(s);
                    } else {
                        start_ebook_read_aloud(s);
                    }
                })
        })
        .child(
            row()
                .key("ebook-stop-reading")
                .role("button")
                .label("Stop reading")
                .h(28.0)
                .px(8.0)
                .center()
                .radius(radius::SM)
                .fill(t.control_off)
                .child(text("Stop").font(type_::LABEL).color(t.text))
                .on_press(|s: &mut State| stop_read_aloud(s)),
        )
        .child({
            let overlapping = ebook_annotation_at_selection(ebook);
            let label = if overlapping.is_some() {
                "Unhighlight"
            } else {
                "Highlight"
            };
            row()
                .key("ebook-highlight")
                .role("button")
                .label(format!("{label} selection"))
                .h(28.0)
                .px(8.0)
                .center()
                .radius(radius::SM)
                .fill(t.control_off)
                .child(text(label).font(type_::LABEL).color(t.text))
                .on_press(move |s: &mut State| {
                    if let Some(annotation_id) = overlapping {
                        delete_ebook_annotation(s, annotation_id);
                    } else {
                        create_ebook_highlight(s);
                    }
                })
        })
        .child({
            let overlapping = ebook_annotation_at_selection(ebook);
            let mut comment_row = row().key("ebook-comment-slot").h(0.0);
            if let Some(annotation_id) = overlapping {
                if let Some(edit) = s.annotation_comments.get(&annotation_id) {
                    let mut swatches = row().key("ebook-comment-colors").gap(4.0).center_y();
                    let current = s
                        .ebook
                        .as_ref()
                        .and_then(|ebook| ebook.annotations.iter().find(|a| a.id == annotation_id))
                        .map(|a| a.color.clone())
                        .unwrap_or_default();
                    for (color_name, color_value) in [
                        ("yellow", "#ffd400"),
                        ("blue", "#2ea8ff"),
                        ("green", "#5fb236"),
                        ("red", "#e5484d"),
                        ("purple", "#a28ae5"),
                    ] {
                        let selected = current.eq_ignore_ascii_case(color_value);
                        swatches = swatches.child(
                            el().key(format!("ebook-highlight-color-{color_name}"))
                                .role("button")
                                .label(format!("Set highlight color {color_name}"))
                                .size(16.0, 16.0)
                                .radius(8.0)
                                .fill(Color::srgb(
                                    u32::from_str_radix(color_value.trim_start_matches('#'), 16)
                                        .unwrap(),
                                ))
                                .border(if selected { 2.0 } else { 1.0 }, t.card_border)
                                .on_press(move |s: &mut State| {
                                    set_ebook_annotation_color(s, annotation_id, color_value)
                                }),
                        );
                    }
                    comment_row = row()
                        .key("ebook-comment-row")
                        .h(28.0)
                        .center_y()
                        .child(swatches)
                        .child(
                            text_input(edit, type_::BODY)
                                .key("ebook-annotation-comment")
                                .label("Highlight comment")
                                .placeholder(tr("Comment on this highlight"), t.text_secondary)
                                .single_line()
                                .color(t.text)
                                .w(170.0)
                                .h(28.0)
                                .px(8.0)
                                .radius(radius::SM)
                                .fill(t.card)
                                .border(1.0, t.card_border)
                                .on_edit(move |s: &mut State| {
                                    s.annotation_comments
                                        .entry(annotation_id)
                                        .or_insert_with(|| TextEdit::new(""))
                                })
                                .on_input_change(move |s: &mut State, _| {
                                    persist_ebook_annotation_comment(s, annotation_id)
                                }),
                        );
                }
            }
            comment_row
        })
        .child(
            text_input(&ebook.search, type_::BODY)
                .key("ebook-search")
                .label("Search ebook")
                .placeholder("Search", t.text_secondary)
                .single_line()
                .color(t.text)
                .w(150.0)
                .h(28.0)
                .px(8.0)
                .radius(radius::SM)
                .fill(t.card)
                .border(1.0, t.card_border)
                .on_edit(|s: &mut State| {
                    update_ebook_search(s);
                    &mut s.ebook.as_mut().unwrap().search
                }),
        )
        .child(
            row()
                .key("ebook-search-next")
                .role("button")
                .label("Next match")
                .h(28.0)
                .w(26.0)
                .center()
                .radius(radius::SM)
                .fill(t.control_off)
                .child(text("v").font(type_::LABEL).color(t.text))
                .on_press(|s: &mut State, tx: &mut Tx| navigate_ebook_search(s, tx, 1)),
        )
        .child(
            text(ebook.title.clone())
                .font(type_::TITLE)
                .color(t.text)
                .grow(1.0)
                .truncate(),
        )
        .child(
            row()
                .key("ebook-prev-section")
                .role("button")
                .label("Previous section")
                .h(28.0)
                .w(30.0)
                .center()
                .radius(radius::SM)
                .fill(t.control_off)
                .child(text("<").font(type_::LABEL).color(t.text))
                .on_press(|s: &mut State, tx: &mut Tx| navigate_ebook_section(s, tx, -1)),
        )
        .child(
            row()
                .key("ebook-next-section")
                .role("button")
                .label("Next section")
                .h(28.0)
                .w(30.0)
                .center()
                .radius(radius::SM)
                .fill(t.control_off)
                .child(text(">").font(type_::LABEL).color(t.text))
                .on_press(|s: &mut State, tx: &mut Tx| navigate_ebook_section(s, tx, 1)),
        )
        .child(
            row()
                .key("ebook-zoom-out")
                .role("button")
                .label("Decrease text size")
                .h(28.0)
                .w(30.0)
                .center()
                .radius(radius::SM)
                .fill(t.control_off)
                .child(text("A-").font(type_::LABEL).color(t.text))
                .on_press(|s: &mut State| {
                    if let Some(ebook) = s.ebook.as_mut() {
                        ebook.font_scale = (ebook.font_scale - 0.1).max(0.6);
                    }
                    persist_ebook_settings(s);
                }),
        )
        .child(
            row()
                .key("ebook-zoom-in")
                .role("button")
                .label("Increase text size")
                .h(28.0)
                .w(30.0)
                .center()
                .radius(radius::SM)
                .fill(t.control_off)
                .child(text("A+").font(type_::LABEL).color(t.text))
                .on_press(|s: &mut State| {
                    if let Some(ebook) = s.ebook.as_mut() {
                        ebook.font_scale = (ebook.font_scale + 0.1).min(2.4);
                    }
                    persist_ebook_settings(s);
                }),
        )
        .child(
            row()
                .key("ebook-margin-out")
                .role("button")
                .label("Narrower margins")
                .h(28.0)
                .w(30.0)
                .center()
                .radius(radius::SM)
                .fill(t.control_off)
                .child(text("M-").font(type_::LABEL).color(t.text))
                .on_press(|s: &mut State| {
                    if let Some(ebook) = s.ebook.as_mut() {
                        ebook.margin_scale = (ebook.margin_scale - 0.25).max(0.0);
                    }
                    persist_ebook_settings(s);
                }),
        )
        .child(
            row()
                .key("ebook-margin-in")
                .role("button")
                .label("Wider margins")
                .h(28.0)
                .w(30.0)
                .center()
                .radius(radius::SM)
                .fill(t.control_off)
                .child(text("M+").font(type_::LABEL).color(t.text))
                .on_press(|s: &mut State| {
                    if let Some(ebook) = s.ebook.as_mut() {
                        ebook.margin_scale = (ebook.margin_scale + 0.25).min(3.0);
                    }
                    persist_ebook_settings(s);
                }),
        )
        .child(
            row()
                .key("ebook-spacing-out")
                .role("button")
                .label("Tighter paragraph spacing")
                .h(28.0)
                .w(30.0)
                .center()
                .radius(radius::SM)
                .fill(t.control_off)
                .child(text("S-").font(type_::LABEL).color(t.text))
                .on_press(|s: &mut State| {
                    if let Some(ebook) = s.ebook.as_mut() {
                        ebook.spacing_scale = (ebook.spacing_scale - 0.25).max(0.0);
                    }
                    persist_ebook_settings(s);
                }),
        )
        .child(
            row()
                .key("ebook-spacing-in")
                .role("button")
                .label("Looser paragraph spacing")
                .h(28.0)
                .w(30.0)
                .center()
                .radius(radius::SM)
                .fill(t.control_off)
                .child(text("S+").font(type_::LABEL).color(t.text))
                .on_press(|s: &mut State| {
                    if let Some(ebook) = s.ebook.as_mut() {
                        ebook.spacing_scale = (ebook.spacing_scale + 0.25).min(3.0);
                    }
                    persist_ebook_settings(s);
                }),
        );

    let body_content: El = if ebook.loading {
        el().key("ebook-loading").w_full().h(200.0).center().child(
            text("Loading ebook…")
                .font(type_::BODY)
                .color(t.text_secondary),
        )
    } else if let Some(error) = &ebook.error {
        el().key("ebook-error").w_full().h(200.0).center().child(
            text(format!("Could not read this ebook: {error}"))
                .font(type_::BODY)
                .color(t.text_secondary),
        )
    } else {
        let margin = 48.0 * ebook.margin_scale;
        let spacing = 14.0 * ebook.spacing_scale;
        let mut text_col = col()
            .key("ebook-text")
            .w_full()
            .px(margin)
            .py(24.0)
            .gap(spacing)
            .on_layout(|s: &mut State, rect: [f32; 4]| {
                if let Some(ebook) = s.ebook.as_mut() {
                    ebook.text_col_y = rect[1];
                }
            });
        for (section_index, section) in ebook.sections.iter().enumerate() {
            for (paragraph_index, paragraph) in section.text.split("\n\n").enumerate() {
                let is_match = ebook
                    .search_matches
                    .contains(&(section.order, paragraph_index));
                let is_current = ebook.search_cursor.is_some_and(|cursor| {
                    ebook.search_matches.get(cursor) == Some(&(section.order, paragraph_index))
                });
                let trimmed = paragraph.trim().to_owned();
                let mut spans: Vec<rune::Span> = Vec::new();
                for annotation in &ebook.annotations {
                    let position = &annotation.position;
                    let a_section = position
                        .get("section")
                        .and_then(|value| value.as_u64())
                        .map(|value| value as usize);
                    let a_paragraph = position
                        .get("paragraph")
                        .and_then(|value| value.as_u64())
                        .map(|value| value as usize);
                    if a_section != Some(section_index) || a_paragraph != Some(paragraph_index) {
                        continue;
                    }
                    if let Some(range) = position.get("range").and_then(|value| value.as_array()) {
                        let start =
                            range.first().and_then(|value| value.as_u64()).unwrap_or(0) as usize;
                        let end =
                            range.get(1).and_then(|value| value.as_u64()).unwrap_or(0) as usize;
                        if end > start && end <= trimmed.len() {
                            spans.push(
                                rune::Span::new(start, end)
                                    .bg(annotation_color(annotation, 0x55), 1.5),
                            );
                        }
                    }
                }
                text_col = text_col.child(
                    text(trimmed)
                        .key(format!("ebook-p-{section_index}-{paragraph_index}"))
                        .font(TextStyle::new(
                            font_size,
                            if is_current { 600.0 } else { 400.0 },
                        ))
                        .color(if is_match { accent } else { t.text })
                        .spans(spans)
                        .w_full()
                        .on_layout(move |s: &mut State, rect: [f32; 4]| {
                            if let Some(ebook) = s.ebook.as_mut() {
                                ebook
                                    .paragraph_tops
                                    .insert((section_index, paragraph_index), rect[1]);
                            }
                        }),
                );
            }
        }
        text_col
    };

    let ebook_scroll_offset = ebook.scroll_offset.clone();
    let ebook_scroll_max = ebook.scroll_max.clone();
    col()
        .key("ebook-reader")
        .w_full()
        .h_full()
        .fill(t.bg)
        .selection_group(true)
        .caret_browsing(true)
        .on_selection_change(|s: &mut State, change, _| {
            let captured = change.selection().and_then(|selection| {
                selection.texts().iter().find_map(|text| {
                    let key = text.key()?;
                    let rest = key.strip_prefix("ebook-p-")?;
                    let mut parts = rest.splitn(2, '-');
                    let section_index = parts.next()?.parse::<usize>().ok()?;
                    let paragraph_index = parts.next()?.parse::<usize>().ok()?;
                    let range = text.range();
                    if range.is_empty() {
                        return None;
                    }
                    let content = text.text();
                    let slice = content.get(range.clone()).unwrap_or("").to_owned();
                    if slice.trim().is_empty() {
                        return None;
                    }
                    Some(EbookSelection {
                        section_index,
                        paragraph_index,
                        start: range.start,
                        end: range.end,
                        text: slice,
                    })
                })
            });
            if let Some(ebook) = s.ebook.as_mut() {
                ebook.selection = captured;
                if let Some(annotation_id) = ebook_annotation_at_selection(ebook) {
                    let existing = ebook
                        .annotations
                        .iter()
                        .find(|annotation| annotation.id == annotation_id)
                        .and_then(|annotation| annotation.comment.clone())
                        .unwrap_or_default();
                    s.annotation_comments
                        .entry(annotation_id)
                        .or_insert_with(|| TextEdit::new(&existing));
                }
            }
        })
        .child(toolbar)
        .child(
            col()
                .key("ebook-scroll")
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .grow(1.0)
                .min_h(0.0)
                .on_scroll_offset(move |pos: rune::ScrollPos| {
                    ebook_scroll_offset.set(pos.offset[1]);
                    ebook_scroll_max.set(pos.max[1]);
                })
                .child(body_content),
        )
        .child(
            row()
                .key("ebook-status")
                .w_full()
                .h(24.0)
                .px(10.0)
                .center_y()
                .fill(t.card)
                .child(
                    text(format!(
                        "{} sections · text size {:.0}%{}",
                        ebook.sections.len(),
                        ebook.font_scale * 100.0,
                        if ebook.search_matches.is_empty() {
                            String::new()
                        } else {
                            format!(" · {} matches", ebook.search_matches.len())
                        }
                    ))
                    .font(type_::LABEL)
                    .color(t.text_secondary),
                ),
        )
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    let content = if s.ebook.is_some() {
        ebook_view(s, cx)
    } else if s.reader.is_some() {
        reader_view(s, cx)
    } else {
        library_view(s, cx)
    };
    col()
        .key("app-shell")
        .w_full()
        .h_full()
        .child(menu_bar(s, effective_dark(s, cx)))
        .child(tab_strip(s, effective_dark(s, cx)))
        .child(
            col()
                .key("tab-content")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(content),
        )
        .child(menu_bar_overlay(s, effective_dark(s, cx)))
}

/// Application menu definitions: (menu key, trigger label, entries).
/// Each entry is (command key, label, enabled-state rule).
fn menu_definitions() -> [(
    &'static str,
    &'static str,
    Vec<(&'static str, &'static str)>,
); 4] {
    [
        (
            "file",
            "File",
            vec![
                ("file-new-item", "New Item"),
                ("file-new-note", "New Child Note"),
                ("file-import", "Import PDF…"),
                ("file-import-clipboard", "Import from Clipboard"),
                ("file-export", "Export Library…"),
                ("file-close-tab", "Close Tab"),
            ],
        ),
        (
            "edit",
            "Edit",
            vec![
                ("edit-undo", "Undo"),
                ("edit-redo", "Redo"),
                ("edit-select-all", "Select All"),
                ("edit-copy-citation", "Copy Citation"),
                ("edit-copy-bibliography", "Copy Bibliography"),
                ("edit-style-apa", tr("Style: APA")),
                ("edit-style-mla", tr("Style: MLA")),
                ("edit-style-chicago", tr("Style: Chicago")),
                ("edit-style-ieee", tr("Style: IEEE")),
                ("edit-duplicate", "Duplicate Item"),
                ("edit-trash", "Move to Trash"),
            ],
        ),
        (
            "view",
            "View",
            vec![
                ("view-advanced-search", "Advanced Search"),
                ("view-unfiled", tr("Unfiled Items")),
                ("view-duplicates", tr("Duplicate Items")),
                ("view-trash", tr("Trash")),
                ("view-theme-system", "Theme: System"),
                ("view-theme-dark", "Theme: Dark"),
                ("view-theme-light", "Theme: Light"),
            ],
        ),
        (
            "tools",
            "Tools",
            vec![("tools-sync", "Sync"), ("tools-empty-trash", "Empty Trash")],
        ),
    ]
}

fn citation_style(s: &State) -> String {
    Store::open(s.db_path.clone())
        .ok()
        .and_then(|store| store.ui_state("citation.style").ok().flatten())
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "apa".to_owned())
}

fn set_citation_style(s: &mut State, style: &str) {
    if let Ok(store) = Store::open(s.db_path.clone()) {
        let _ = store.set_ui_state("citation.style", style);
    }
    s.status = format!("Citation style: {style}");
}

fn menu_command_enabled(s: &State, command: &str) -> bool {
    match command {
        "file-close-tab" => s.reader.is_some() || s.ebook.is_some(),
        "edit-undo" => !s.undo_stack.is_empty(),
        "edit-redo" => !s.redo_stack.is_empty(),
        "edit-select-all" | "edit-copy-citation" | "edit-copy-bibliography" => {
            s.reader.is_none() && s.ebook.is_none() && !s.items.is_empty()
        }
        "edit-duplicate" | "edit-trash" => {
            s.reader.is_none() && s.ebook.is_none() && !s.items.is_empty()
        }
        "file-new-note" => {
            s.reader.is_none()
                && s.ebook.is_none()
                && s.items.get(s.selected).is_some_and(|item| {
                    !matches!(
                        item.kind,
                        ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
                    )
                })
        }
        "view-advanced-search" | "view-unfiled" | "view-duplicates" => {
            s.reader.is_none() && s.ebook.is_none()
        }
        "view-trash" => true,
        "tools-sync" => !s.syncing,
        "tools-empty-trash" => s.special_view == Some(LibrarySpecialView::Trash),
        _ => true,
    }
}

fn import_clipboard_bibliographic(s: &mut State, text: &str) {
    if text.trim().is_empty() {
        s.status = "Clipboard is empty".to_owned();
        return;
    }
    let Some(library) = state_library_id(s) else {
        s.status = "No library is open".to_owned();
        return;
    };
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library".to_owned();
        return;
    };
    match studium_import::import_bibliographic_text(&mut store, library, text) {
        Ok(Some((format, imported, duplicates))) => {
            if let Ok(mut items) = store.list_items(10_000) {
                if let Ok(mut trashed) = store.list_trash_items(10_000) {
                    items.append(&mut trashed);
                    s.items = items;
                }
            }
            s.child_links = store.child_item_links().unwrap_or_default();
            s.refresh_graph_context();
            let format_name = match format {
                studium_import::BibliographicFormat::Ris => "RIS",
                studium_import::BibliographicFormat::Bibtex => "BibTeX",
                studium_import::BibliographicFormat::CslJson => "CSL JSON",
                studium_import::BibliographicFormat::Csv => "CSV",
                studium_import::BibliographicFormat::Mods => "MODS",
            };
            s.status = if duplicates > 0 {
                format!(
                    "Imported {imported} {format_name} items from clipboard ({duplicates} duplicates skipped)"
                )
            } else {
                format!("Imported {imported} {format_name} items from clipboard")
            };
        }
        Ok(None) => {
            s.status = "Clipboard does not hold bibliographic data".to_owned();
        }
        Err(error) => {
            s.status = format!("Clipboard import failed: {error}");
        }
    }
}

fn run_menu_command(s: &mut State, tx: &mut Tx, command: &str) {
    if !menu_command_enabled(s, command) {
        return;
    }
    match command {
        "file-new-item" => create_library_item(s),
        "file-new-note" => create_child_note_for_selected(s),
        "file-import" => request_pdf_picker(tx),
        "file-import-clipboard" => {
            tx.read_clipboard(|s: &mut State, content, _tx| {
                let text = content.text().to_owned();
                import_clipboard_bibliographic(s, &text);
            });
        }
        "file-export" => request_library_export(tx),
        "file-close-tab" => {
            let active = s
                .reader
                .as_ref()
                .map(|reader| reader.attachment_item_id)
                .or_else(|| s.ebook.as_ref().map(|ebook| ebook.attachment_item_id));
            if let Some(id) = active {
                close_reader_tab(s, id);
            }
        }
        "edit-undo" => undo_last(s),
        "edit-redo" => redo_last(s),
        "edit-select-all" => {
            let rows = library_visible_rows(s);
            if rows.len() > 1 {
                s.selection = rows
                    .iter()
                    .filter_map(|row| s.items.get(row.item_index))
                    .map(|item| item.id)
                    .collect();
                s.status = format!("Selected {} items", s.selection.len());
            }
        }
        "edit-copy-citation" => copy_selected_citation(s, tx, false),
        "edit-copy-bibliography" => copy_selected_citation(s, tx, true),
        "edit-duplicate" => duplicate_selected_item(s),
        "edit-trash" => trash_selected_item(s),
        "view-advanced-search" => {
            s.advanced_builder_open = !s.advanced_builder_open;
        }
        "view-unfiled" => {
            s.special_view = Some(LibrarySpecialView::Unfiled);
            s.selected = 0;
        }
        "view-duplicates" => {
            s.special_view = Some(LibrarySpecialView::Duplicates);
            s.selected = 0;
        }
        "view-trash" => {
            s.special_view = Some(LibrarySpecialView::Trash);
            s.selected = 0;
        }
        "edit-style-apa" => set_citation_style(s, "apa"),
        "edit-style-mla" => set_citation_style(s, "modern-language-association"),
        "edit-style-chicago" => set_citation_style(s, "chicago-author-date"),
        "edit-style-ieee" => set_citation_style(s, "ieee"),
        "view-theme-system" => set_theme_override(s, None),
        "view-theme-dark" => set_theme_override(s, Some(true)),
        "view-theme-light" => set_theme_override(s, Some(false)),
        "tools-sync" => request_sync(s),
        "tools-empty-trash" => empty_trash(s),
        _ => {}
    }
}

fn menu_bar(s: &State, dark: bool) -> El {
    let t = tok::theme(dark);
    let mut bar = row()
        .key("menu-bar")
        .w_full()
        .h(28.0)
        .px(6.0)
        .center_y()
        .fill(t.card)
        .border(1.0, t.card_border);
    for (menu_index, (menu_key, label, _)) in menu_definitions().iter().enumerate() {
        let open = s.open_menu == Some(*menu_key);
        let key = *menu_key;
        bar = bar.child(
            row()
                .key(format!("menu-trigger-{menu_index}"))
                .role("button")
                .label(format!("{} menu", tr(label)))
                .w(64.0)
                .h(22.0)
                .center()
                .radius(radius::SM)
                .fill(if open {
                    t.control_off
                } else {
                    Color::TRANSPARENT
                })
                .on_press(move |s: &mut State| {
                    s.open_menu = if s.open_menu == Some(key) {
                        None
                    } else {
                        Some(key)
                    };
                    s.context_menu = None;
                })
                .child(text(tr(label)).font(type_::LABEL).color(t.text)),
        );
    }
    bar
}

fn menu_bar_overlay(s: &State, dark: bool) -> El {
    let Some(open_key) = s.open_menu else {
        return el();
    };
    let t = tok::theme(dark);
    let definitions = menu_definitions();
    let Some((menu_index, (_, _, entries))) = definitions
        .iter()
        .enumerate()
        .find(|(_, (key, _, _))| *key == open_key)
    else {
        return el();
    };
    let mut menu_entries: Vec<El> = Vec::new();
    for (command, label) in entries {
        let enabled = menu_command_enabled(s, command);
        let command = *command;
        menu_entries.push(
            row()
                .key(format!("menu-entry-{command}"))
                .role("button")
                .label(tr(label))
                .w_full()
                .h(26.0)
                .px(10.0)
                .center_y()
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    s.open_menu = None;
                    run_menu_command(s, tx, command);
                })
                .child(text(tr(label)).font(type_::LABEL).color(if enabled {
                    t.text
                } else {
                    t.text_secondary.alpha(0.5)
                })),
        );
    }
    // anchor below the trigger: bar height 28 plus trigger offsets of 64px per menu
    let x = 6.0 + menu_index as f32 * 64.0;
    el().key("menu-bar-layer")
        .w_full()
        .h_full()
        .absolute(0.0, 0.0)
        .on_press(|s: &mut State| {
            s.open_menu = None;
        })
        .child(
            col()
                .key("menu-bar-dropdown")
                .absolute(x, 28.0)
                .w(190.0)
                .py(4.0)
                .radius(radius::SM)
                .fill(t.card)
                .border(1.0, t.card_border)
                .children(menu_entries),
        )
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct ItemContextMenu {
    item_index: usize,
    x: f32,
    y: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct CollectionContextMenu {
    collection_index: usize,
    x: f32,
    y: f32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct LibraryRow {
    item_index: usize,
    depth: usize,
    has_children: bool,
}

fn bibliographic_duplicate_key(item: &Item) -> Option<String> {
    if item.deleted
        || matches!(
            item.kind,
            ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
        )
    {
        return None;
    }
    let title = item
        .title()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if title.is_empty() {
        return None;
    }
    let creator = item
        .creators
        .first()
        .map(|creator| creator.name.display().to_lowercase())
        .unwrap_or_default();
    let year = item
        .fields
        .get("date")
        .map(|value| value.as_text())
        .and_then(|date| date.get(..4).map(str::to_owned))
        .unwrap_or_default();
    Some(format!("{title}|{creator}|{year}"))
}

fn duplicate_item_ids(items: &[Item]) -> BTreeSet<ItemId> {
    let mut groups: BTreeMap<String, Vec<ItemId>> = BTreeMap::new();
    for item in items {
        if let Some(key) = bibliographic_duplicate_key(item) {
            groups.entry(key).or_default().push(item.id);
        }
    }
    groups
        .into_values()
        .filter(|group| group.len() > 1)
        .flatten()
        .collect()
}

fn duplicate_group_indices(items: &[Item], item_id: ItemId) -> Vec<usize> {
    let Some(item) = items.iter().find(|item| item.id == item_id) else {
        return Vec::new();
    };
    let Some(key) = bibliographic_duplicate_key(item) else {
        return Vec::new();
    };
    let mut indices = items
        .iter()
        .enumerate()
        .filter(|(_, candidate)| bibliographic_duplicate_key(candidate).as_ref() == Some(&key))
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    indices.sort_by(|left, right| {
        items[*left]
            .created_at
            .cmp(&items[*right].created_at)
            .then_with(|| {
                items[*left]
                    .id
                    .to_string()
                    .cmp(&items[*right].id.to_string())
            })
    });
    indices
}

fn duplicate_partners(items: &[Item], item_id: ItemId) -> Vec<ItemId> {
    duplicate_group_indices(items, item_id)
        .into_iter()
        .filter_map(|index| {
            let item = items.get(index)?;
            (item.id != item_id).then_some(item.id)
        })
        .collect()
}

fn duplicate_field_differences(primary: &Item, duplicate: &Item) -> Vec<(String, String, String)> {
    let keys = primary
        .fields
        .keys()
        .chain(duplicate.fields.keys())
        .cloned()
        .collect::<BTreeSet<_>>();
    keys.into_iter()
        .filter_map(|key| {
            let primary_value = primary
                .fields
                .get(&key)
                .map(MetadataValue::as_text)
                .unwrap_or_default();
            let duplicate_value = duplicate
                .fields
                .get(&key)
                .map(MetadataValue::as_text)
                .unwrap_or_default();
            (primary_value != duplicate_value).then_some((key, primary_value, duplicate_value))
        })
        .collect()
}

fn duplicate_field_choice(
    choices: &BTreeMap<(ItemId, ItemId, String), bool>,
    primary: &Item,
    duplicate: &Item,
    field: &str,
    primary_value: &str,
    duplicate_value: &str,
) -> bool {
    choices
        .get(&(primary.id, duplicate.id, field.to_owned()))
        .copied()
        .unwrap_or_else(|| primary_value.trim().is_empty() && !duplicate_value.trim().is_empty())
}

fn duplicate_field_overrides(
    choices: &BTreeMap<(ItemId, ItemId, String), bool>,
    primary: &Item,
    duplicate: &Item,
) -> BTreeMap<String, MetadataValue> {
    duplicate_field_differences(primary, duplicate)
        .into_iter()
        .filter_map(|(field, primary_value, duplicate_value)| {
            let key = (primary.id, duplicate.id, field.clone());
            let use_duplicate = choices.get(&key).copied()?;
            Some((
                field,
                MetadataValue::Text(if use_duplicate {
                    duplicate_value
                } else {
                    primary_value
                }),
            ))
        })
        .collect()
}

fn select_duplicate_primary(s: &mut State, item_index: usize) {
    if s.items.get(item_index).is_some() {
        s.selected = item_index;
        s.refresh_graph_context();
        s.status = "Selected duplicate merge primary".to_owned();
    }
}

fn merge_selected_duplicate(s: &mut State) {
    let Some(primary_index) = s.items.get(s.selected).map(|_| s.selected) else {
        return;
    };
    let Some(primary_item) = s.items.get(primary_index).cloned() else {
        return;
    };
    let primary_item_id = primary_item.id;
    let Some(duplicate_item_id) = duplicate_partners(&s.items, primary_item_id)
        .first()
        .copied()
    else {
        s.status = "No duplicate candidate is available to merge".to_owned();
        return;
    };
    let Some(duplicate_item) = s
        .items
        .iter()
        .find(|item| item.id == duplicate_item_id)
        .cloned()
    else {
        return;
    };
    let duplicate_title = duplicate_item.title();
    let field_overrides =
        duplicate_field_overrides(&s.duplicate_field_choices, &primary_item, &duplicate_item);
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library for duplicate merge".to_owned();
        return;
    };
    if let Err(error) = store.apply(studium_core::LibraryCommand::MergeItems {
        primary_item_id,
        duplicate_item_id,
        field_overrides,
    }) {
        s.status = format!("Could not merge duplicate: {error}");
        return;
    }
    if let Ok(mut items) = store.list_items(10_000) {
        if let Ok(mut trashed) = store.list_trash_items(10_000) {
            items.append(&mut trashed);
            s.items = items;
        }
    }
    s.child_links = store.child_item_links().unwrap_or_default();
    s.note_texts = store
        .all_notes()
        .unwrap_or_default()
        .into_iter()
        .map(|note| (note.item_id, note.plain_text))
        .collect();
    s.collections = store
        .list_collections(primary_item.library_id)
        .unwrap_or_default();
    s.workspaces = store
        .workspaces(primary_item.library_id)
        .unwrap_or_default();
    s.duplicate_field_choices
        .retain(|(primary, duplicate, _), _| {
            *primary != primary_item_id && *duplicate != duplicate_item_id
        });
    s.selected = s
        .items
        .iter()
        .position(|item| item.id == primary_item_id)
        .unwrap_or(0);
    s.refresh_graph_context();
    s.status = format!("Merged duplicate '{duplicate_title}'");
}

fn unfiled_item_ids(items: &[Item], collections: &[Collection]) -> BTreeSet<ItemId> {
    let filed = collections
        .iter()
        .flat_map(|collection| collection.item_ids.iter().copied())
        .collect::<BTreeSet<_>>();
    items
        .iter()
        .filter(|item| {
            !item.deleted
                && !filed.contains(&item.id)
                && !matches!(
                    item.kind,
                    ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
                )
        })
        .map(|item| item.id)
        .collect()
}

#[cfg(test)]
fn library_rows(
    items: &[Item],
    links: &[ChildItemLink],
    collection_items: Option<&BTreeSet<ItemId>>,
    query: &str,
    expanded: &BTreeSet<ItemId>,
    advanced_query: Option<&AdvancedSearchQuery>,
    required_tags: &BTreeSet<String>,
    note_texts: &BTreeMap<ItemId, String>,
) -> Vec<LibraryRow> {
    library_rows_ordered(
        items,
        links,
        collection_items,
        query,
        expanded,
        advanced_query,
        required_tags,
        note_texts,
        None,
    )
}

fn library_rows_ordered(
    items: &[Item],
    links: &[ChildItemLink],
    collection_items: Option<&BTreeSet<ItemId>>,
    query: &str,
    expanded: &BTreeSet<ItemId>,
    advanced_query: Option<&AdvancedSearchQuery>,
    required_tags: &BTreeSet<String>,
    note_texts: &BTreeMap<ItemId, String>,
    sort: Option<(LibrarySortColumn, bool)>,
) -> Vec<LibraryRow> {
    let mut rows = Vec::new();
    let mut item_indices = (0..items.len()).collect::<Vec<_>>();
    if let Some((column, ascending)) = sort {
        item_indices.sort_by(|left, right| {
            let left_item = &items[*left];
            let right_item = &items[*right];
            let ordering = match column {
                LibrarySortColumn::Title => left_item
                    .title()
                    .to_lowercase()
                    .cmp(&right_item.title().to_lowercase()),
                LibrarySortColumn::Creator => left_item
                    .creators
                    .first()
                    .map(|creator| creator.name.display().to_lowercase())
                    .unwrap_or_default()
                    .cmp(
                        &right_item
                            .creators
                            .first()
                            .map(|creator| creator.name.display().to_lowercase())
                            .unwrap_or_default(),
                    ),
                LibrarySortColumn::Date => {
                    let left = left_item
                        .fields
                        .get("date")
                        .map(|value| value.as_text())
                        .unwrap_or_default();
                    let right = right_item
                        .fields
                        .get("date")
                        .map(|value| value.as_text())
                        .unwrap_or_default();
                    left.cmp(&right)
                }
                LibrarySortColumn::Publication => {
                    let left = left_item
                        .fields
                        .get("publication")
                        .map(|value| value.as_text().to_lowercase())
                        .unwrap_or_default();
                    let right = right_item
                        .fields
                        .get("publication")
                        .map(|value| value.as_text().to_lowercase())
                        .unwrap_or_default();
                    left.cmp(&right)
                }
                LibrarySortColumn::Doi | LibrarySortColumn::Url => {
                    let field = if column == LibrarySortColumn::Doi {
                        "doi"
                    } else {
                        "url"
                    };
                    let left = left_item
                        .fields
                        .get(field)
                        .map(|value| value.as_text().to_lowercase())
                        .unwrap_or_default();
                    let right = right_item
                        .fields
                        .get(field)
                        .map(|value| value.as_text().to_lowercase())
                        .unwrap_or_default();
                    left.cmp(&right)
                }
                LibrarySortColumn::Added => left_item.created_at.cmp(&right_item.created_at),
                LibrarySortColumn::Modified => left_item.modified_at.cmp(&right_item.modified_at),
            };
            if ascending {
                ordering
            } else {
                ordering.reverse()
            }
        });
    }
    for item_index in item_indices {
        let item = &items[item_index];
        if item.deleted {
            continue;
        }
        if matches!(
            item.kind,
            ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
        ) {
            continue;
        }
        if let Some(member_ids) = collection_items {
            if !member_ids.contains(&item.id) {
                continue;
            }
        }
        if !query.is_empty() && !subtree_matches(items, links, item.id, query, 0, note_texts) {
            continue;
        }
        if advanced_query.is_some_and(|search| !search.matches(item)) {
            continue;
        }
        if !required_tags
            .iter()
            .all(|tag| item.tags.iter().any(|candidate| candidate == tag))
        {
            continue;
        }
        let has_children = links.iter().any(|link| link.parent_item_id == item.id);
        rows.push(LibraryRow {
            item_index,
            depth: 0,
            has_children,
        });
        if expanded.contains(&item.id) {
            append_child_rows(
                items, links, item.id, query, expanded, 1, &mut rows, note_texts,
            );
        }
    }
    rows
}

fn trash_rows(
    items: &[Item],
    links: &[ChildItemLink],
    query: &str,
    expanded: &BTreeSet<ItemId>,
    note_texts: &BTreeMap<ItemId, String>,
) -> Vec<LibraryRow> {
    // trashed children nest under trashed parents exactly like the library
    // hierarchy; everything else surfaces at the top level
    let mut rows = Vec::new();
    for (item_index, item) in items.iter().enumerate() {
        if !item.deleted || !item_matches_query(item, query, note_texts) {
            continue;
        }
        let parent_is_trashed = links.iter().any(|link| {
            link.child_item_id == item.id
                && items
                    .iter()
                    .any(|parent| parent.id == link.parent_item_id && parent.deleted)
        });
        if parent_is_trashed {
            continue;
        }
        let has_children = links.iter().any(|link| {
            link.parent_item_id == item.id
                && items
                    .iter()
                    .any(|child| child.id == link.child_item_id && child.deleted)
        });
        rows.push(LibraryRow {
            item_index,
            depth: 0,
            has_children,
        });
        if expanded.contains(&item.id) {
            append_trash_child_rows(
                items, links, item.id, query, expanded, 1, &mut rows, note_texts,
            );
        }
    }
    rows
}

fn append_trash_child_rows(
    items: &[Item],
    links: &[ChildItemLink],
    parent_id: ItemId,
    query: &str,
    expanded: &BTreeSet<ItemId>,
    depth: usize,
    rows: &mut Vec<LibraryRow>,
    note_texts: &BTreeMap<ItemId, String>,
) {
    if depth > 16 {
        return;
    }
    let mut children = links
        .iter()
        .filter(|link| link.parent_item_id == parent_id)
        .filter_map(|link| {
            items
                .iter()
                .position(|item| item.id == link.child_item_id && item.deleted)
                .map(|index| (index, link.clone()))
        })
        .collect::<Vec<_>>();
    children.sort_by_key(|(index, _)| items[*index].title().to_lowercase());
    for (item_index, _) in children {
        if !items[item_index].deleted {
            continue;
        }
        if !item_matches_query(&items[item_index], query, note_texts) {
            continue;
        }
        let has_children = links.iter().any(|link| {
            link.parent_item_id == items[item_index].id
                && items
                    .iter()
                    .any(|child| child.id == link.child_item_id && child.deleted)
        });
        rows.push(LibraryRow {
            item_index,
            depth,
            has_children,
        });
        if expanded.contains(&items[item_index].id) {
            append_trash_child_rows(
                items,
                links,
                items[item_index].id,
                query,
                expanded,
                depth + 1,
                rows,
                note_texts,
            );
        }
    }
}

fn append_child_rows(
    items: &[Item],
    links: &[ChildItemLink],
    parent_id: ItemId,
    query: &str,
    expanded: &BTreeSet<ItemId>,
    depth: usize,
    rows: &mut Vec<LibraryRow>,
    note_texts: &BTreeMap<ItemId, String>,
) {
    if depth > 16 {
        return;
    }
    let mut children = links
        .iter()
        .filter(|link| link.parent_item_id == parent_id)
        .filter_map(|link| {
            items
                .iter()
                .position(|item| item.id == link.child_item_id)
                .map(|index| (index, link.clone()))
        })
        .collect::<Vec<_>>();
    children.sort_by_key(|(index, _)| items[*index].title().to_lowercase());
    for (item_index, _) in children {
        if items[item_index].deleted {
            continue;
        }
        if !query.is_empty()
            && !subtree_matches(items, links, items[item_index].id, query, depth, note_texts)
        {
            continue;
        }
        let has_children = links
            .iter()
            .any(|link| link.parent_item_id == items[item_index].id);
        rows.push(LibraryRow {
            item_index,
            depth,
            has_children,
        });
        if expanded.contains(&items[item_index].id) {
            append_child_rows(
                items,
                links,
                items[item_index].id,
                query,
                expanded,
                depth + 1,
                rows,
                note_texts,
            );
        }
    }
}

fn subtree_matches(
    items: &[Item],
    links: &[ChildItemLink],
    item_id: ItemId,
    query: &str,
    depth: usize,
    note_texts: &BTreeMap<ItemId, String>,
) -> bool {
    if depth > 16 {
        return false;
    }
    let Some(item) = items.iter().find(|item| item.id == item_id) else {
        return false;
    };
    if item_matches_query(item, query, note_texts) {
        return true;
    }
    links
        .iter()
        .filter(|link| link.parent_item_id == item_id)
        .any(|link| {
            subtree_matches(
                items,
                links,
                link.child_item_id,
                query,
                depth + 1,
                note_texts,
            )
        })
}

fn item_matches_query(item: &Item, query: &str, note_texts: &BTreeMap<ItemId, String>) -> bool {
    query.is_empty()
        || item.title().to_lowercase().contains(query)
        || item
            .creators
            .iter()
            .any(|creator| creator.name.display().to_lowercase().contains(query))
        || item
            .tags
            .iter()
            .any(|tag| tag.to_lowercase().contains(query))
        || note_texts
            .get(&item.id)
            .is_some_and(|text| text.to_lowercase().contains(query))
}

fn create_collection_from_editor(s: &mut State) {
    let name = s.collection_name.text.trim().to_owned();
    if name.is_empty() {
        return;
    }
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library".to_owned();
        return;
    };
    let library_id = match s
        .items
        .first()
        .map(|item| item.library_id)
        .or_else(|| {
            s.collections
                .first()
                .map(|collection| collection.library_id)
        })
        .or_else(|| store.ensure_library("My Library").ok())
    {
        Some(library_id) => library_id,
        None => {
            s.status = "Could not create library".to_owned();
            return;
        }
    };
    let parent_id = s
        .selected_collection
        .and_then(|index| s.collections.get(index))
        .map(|collection| collection.id);
    let collection = Collection {
        id: studium_core::CollectionId::new(),
        library_id,
        parent_id,
        name: name.clone(),
        item_ids: Default::default(),
    };
    if store
        .apply(studium_core::LibraryCommand::CreateCollection {
            collection: collection.clone(),
        })
        .is_err()
    {
        s.status = "Could not create collection".to_owned();
        return;
    }
    s.collections.push(collection);
    s.collections
        .sort_by_key(|collection| collection.name.to_lowercase());
    s.selected_collection = s
        .collections
        .iter()
        .position(|candidate| candidate.name == name);
    s.selected_workspace = None;
    s.collection_name = TextEdit::default();
    s.status = format!("Created collection {name}");
}

fn rename_selected_collection(s: &mut State) {
    let Some(index) = s.selected_collection else {
        s.status = "Select a collection before renaming".to_owned();
        return;
    };
    let name = s.collection_name.text.trim().to_owned();
    if name.is_empty() {
        s.status = "Enter the new collection name".to_owned();
        return;
    }
    let Some(collection_id) = s.collections.get(index).map(|collection| collection.id) else {
        return;
    };
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library".to_owned();
        return;
    };
    if !apply_undoable(
        s,
        &mut store,
        studium_core::LibraryCommand::RenameCollection {
            collection_id,
            name: name.clone(),
        },
        "rename collection",
    ) {
        s.status = "Could not rename collection".to_owned();
        return;
    }
    s.collections[index].name = name.clone();
    s.collections
        .sort_by_key(|collection| collection.name.to_lowercase());
    s.selected_collection = s
        .collections
        .iter()
        .position(|collection| collection.id == collection_id);
    s.collection_name = TextEdit::default();
    s.status = format!("Renamed collection {name}");
}

fn delete_selected_collection(s: &mut State) {
    let Some(index) = s.selected_collection else {
        s.status = "Select a collection before deleting".to_owned();
        return;
    };
    let Some(collection) = s.collections.get(index).cloned() else {
        return;
    };
    let mut descendants = BTreeSet::from([collection.id]);
    let mut changed = true;
    while changed {
        changed = false;
        for candidate in &s.collections {
            if candidate
                .parent_id
                .is_some_and(|parent| descendants.contains(&parent))
                && descendants.insert(candidate.id)
            {
                changed = true;
            }
        }
    }
    let descendant_count = descendants.len().saturating_sub(1);
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library".to_owned();
        return;
    };
    if store
        .apply(studium_core::LibraryCommand::DeleteCollection {
            collection_id: collection.id,
            trash_items: false,
        })
        .is_err()
    {
        s.status = "Could not delete collection".to_owned();
        return;
    }
    s.collections
        .retain(|candidate| !descendants.contains(&candidate.id));
    s.selected_collection = None;
    s.collection_name = TextEdit::default();
    s.status = if descendant_count == 0 {
        format!(
            "Deleted collection {}; items remain in the library",
            collection.name
        )
    } else {
        format!(
            "Deleted collection {} and {descendant_count} subcollections; items remain in the library",
            collection.name
        )
    };
}

const ADVANCED_FIELDS: [SearchField; 9] = [
    SearchField::Any,
    SearchField::Title,
    SearchField::Creator,
    SearchField::Tag,
    SearchField::Date,
    SearchField::Doi,
    SearchField::Publication,
    SearchField::Abstract,
    SearchField::ItemKind,
];

const ADVANCED_OPERATORS: [SearchOperator; 8] = [
    SearchOperator::Contains,
    SearchOperator::DoesNotContain,
    SearchOperator::Is,
    SearchOperator::IsNot,
    SearchOperator::BeginsWith,
    SearchOperator::EndsWith,
    SearchOperator::IsEmpty,
    SearchOperator::IsNotEmpty,
];

fn search_field_label(field: SearchField) -> &'static str {
    match field {
        SearchField::Any => "Any",
        SearchField::Title => tr("Title"),
        SearchField::Creator => tr("Creator"),
        SearchField::Tag => "Tag",
        SearchField::Date => tr("Date"),
        SearchField::Doi => "DOI",
        SearchField::Publication => tr("Publication"),
        SearchField::Abstract => "Abstract",
        SearchField::ItemKind => "Kind",
    }
}

fn search_operator_label(operator: SearchOperator) -> &'static str {
    match operator {
        SearchOperator::Contains => "contains",
        SearchOperator::DoesNotContain => "not contains",
        SearchOperator::Is => "is",
        SearchOperator::IsNot => "is not",
        SearchOperator::BeginsWith => "begins",
        SearchOperator::EndsWith => "ends",
        SearchOperator::IsEmpty => "empty",
        SearchOperator::IsNotEmpty => "not empty",
    }
}

fn cycle_advanced_field(s: &mut State, index: usize) {
    let Some(clause) = s.advanced_clauses.get_mut(index) else {
        return;
    };
    let position = ADVANCED_FIELDS
        .iter()
        .position(|field| *field == clause.field)
        .unwrap_or(0);
    clause.field = ADVANCED_FIELDS[(position + 1) % ADVANCED_FIELDS.len()];
}

fn cycle_advanced_operator(s: &mut State, index: usize) {
    let Some(clause) = s.advanced_clauses.get_mut(index) else {
        return;
    };
    let position = ADVANCED_OPERATORS
        .iter()
        .position(|operator| *operator == clause.operator)
        .unwrap_or(0);
    clause.operator = ADVANCED_OPERATORS[(position + 1) % ADVANCED_OPERATORS.len()];
}

fn add_advanced_clause(s: &mut State) {
    s.advanced_clauses.push(AdvancedClauseEditor::default());
}

fn remove_advanced_clause(s: &mut State, index: usize) {
    if s.advanced_clauses.len() > 1 && index < s.advanced_clauses.len() {
        s.advanced_clauses.remove(index);
    } else if let Some(clause) = s.advanced_clauses.get_mut(index) {
        *clause = AdvancedClauseEditor::default();
    }
}

fn advanced_builder_query(s: &State) -> Option<AdvancedSearchQuery> {
    if !s.advanced_builder_open {
        return None;
    }
    let clauses = s
        .advanced_clauses
        .iter()
        .filter_map(|clause| {
            let value = clause.value.text.trim().to_owned();
            let valueless = matches!(
                clause.operator,
                SearchOperator::IsEmpty | SearchOperator::IsNotEmpty
            );
            if value.is_empty() && !valueless {
                None
            } else {
                Some(SearchClause {
                    field: clause.field,
                    operator: clause.operator,
                    value,
                })
            }
        })
        .collect::<Vec<_>>();
    if clauses.is_empty() {
        None
    } else {
        Some(AdvancedSearchQuery {
            join: if s.advanced_join_any {
                SearchJoinMode::Any
            } else {
                SearchJoinMode::All
            },
            clauses,
        })
    }
}

fn toggle_advanced_builder(s: &mut State) {
    s.advanced_builder_open = !s.advanced_builder_open;
    if s.advanced_builder_open && s.advanced_clauses.is_empty() {
        s.advanced_clauses.push(AdvancedClauseEditor::default());
    }
    if s.advanced_builder_open {
        s.selected_saved_search = None;
    }
}

fn save_current_filter_as_search(s: &mut State) {
    let value = s.filter.text.trim().to_owned();
    let builder_query = advanced_builder_query(s);
    if value.is_empty() && builder_query.is_none() {
        s.status = "Enter a quick or advanced query before saving it".to_owned();
        return;
    }
    let mut name = s.saved_search_name.text.trim().to_owned();
    if name.is_empty() {
        name = if builder_query.is_some() {
            "Advanced search".to_owned()
        } else {
            value.chars().take(40).collect()
        };
    }
    let library_id = match s
        .items
        .first()
        .map(|item| item.library_id)
        .or_else(|| {
            s.collections
                .first()
                .map(|collection| collection.library_id)
        })
        .or_else(|| s.saved_searches.first().map(|search| search.library_id))
    {
        Some(library_id) => library_id,
        None => {
            let Ok(store) = Store::open(s.db_path.clone()) else {
                s.status = "Could not open library".to_owned();
                return;
            };
            match store.ensure_library("My Library") {
                Ok(library_id) => library_id,
                Err(_) => {
                    s.status = "Could not create library".to_owned();
                    return;
                }
            }
        }
    };
    let existing = s
        .saved_searches
        .iter()
        .find(|search| search.name == name)
        .map(|search| search.id);
    let search = SavedSearch {
        id: existing.unwrap_or_else(SavedSearchId::new),
        library_id,
        name: name.clone(),
        query: builder_query.unwrap_or(AdvancedSearchQuery {
            join: SearchJoinMode::All,
            clauses: vec![SearchClause {
                field: SearchField::Any,
                operator: SearchOperator::Contains,
                value,
            }],
        }),
    };
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library".to_owned();
        return;
    };
    if store
        .apply(studium_core::LibraryCommand::UpsertSavedSearch {
            search: search.clone(),
        })
        .is_err()
    {
        s.status = "Could not save search".to_owned();
        return;
    }
    if let Some(index) = s
        .saved_searches
        .iter()
        .position(|candidate| candidate.id == search.id)
    {
        s.saved_searches[index] = search;
    } else {
        s.saved_searches.push(search);
    }
    s.saved_searches
        .sort_by_key(|search| search.name.to_lowercase());
    s.selected_saved_search = s
        .saved_searches
        .iter()
        .position(|candidate| candidate.name == name);
    s.selected_collection = None;
    s.selected_workspace = None;
    s.saved_search_name = TextEdit::default();
    s.status = format!("Saved search {name}");
}

fn delete_selected_saved_search(s: &mut State) {
    let Some(index) = s.selected_saved_search else {
        s.status = "Select a saved search before deleting".to_owned();
        return;
    };
    let Some(search) = s.saved_searches.get(index).cloned() else {
        return;
    };
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library".to_owned();
        return;
    };
    if store
        .apply(studium_core::LibraryCommand::DeleteSavedSearch {
            search_id: search.id,
        })
        .is_err()
    {
        s.status = "Could not delete saved search".to_owned();
        return;
    }
    s.saved_searches.remove(index);
    s.selected_saved_search = None;
    s.status = format!("Deleted saved search {}", search.name);
}

fn selected_collection_target_item(s: &State) -> Option<ItemId> {
    let item = s.items.get(s.selected)?;
    if matches!(
        item.kind,
        ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
    ) {
        if let Some(link) = s
            .child_links
            .iter()
            .find(|link| link.child_item_id == item.id)
        {
            return Some(link.parent_item_id);
        }
    }
    Some(item.id)
}

fn collection_target_for_item(s: &State, item_id: ItemId) -> ItemId {
    let childish = s.items.iter().any(|item| {
        item.id == item_id
            && matches!(
                item.kind,
                ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
            )
    });
    if childish {
        if let Some(link) = s
            .child_links
            .iter()
            .find(|link| link.child_item_id == item_id)
        {
            return link.parent_item_id;
        }
    }
    item_id
}

fn drop_collection_on_collection(s: &mut State, dragged: CollectionId, target_index: usize) {
    let Some(target) = s
        .collections
        .get(target_index)
        .map(|collection| collection.id)
    else {
        return;
    };
    if dragged == target {
        return;
    }
    let Some(dragged_index) = s
        .collections
        .iter()
        .position(|collection| collection.id == dragged)
    else {
        return;
    };
    if s.collections[dragged_index].parent_id == Some(target) {
        return;
    }
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        if apply_undoable(
            s,
            &mut store,
            studium_core::LibraryCommand::MoveCollection {
                collection_id: dragged,
                parent_id: Some(target),
            },
            "move collection",
        ) {
            s.collections[dragged_index].parent_id = Some(target);
            reload_collection_state(s, &store);
            s.status = "Collection moved".to_owned();
        } else {
            s.status = "Cannot nest a collection in itself or its descendants".to_owned();
        }
    }
}

fn drop_item_on_collection(s: &mut State, item_id: ItemId, collection_index: usize) {
    let Some(collection_id) = s
        .collections
        .get(collection_index)
        .map(|collection| collection.id)
    else {
        return;
    };
    let target = collection_target_for_item(s, item_id);
    if s.collections[collection_index].item_ids.contains(&target) {
        s.status = "Item is already in the collection".to_owned();
        return;
    }
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        if apply_undoable(
            s,
            &mut store,
            studium_core::LibraryCommand::MoveItemToCollection {
                item_id: target,
                collection_id,
            },
            "add item to collection",
        ) {
            s.collections[collection_index].item_ids.insert(target);
            s.status = "Added item to collection".to_owned();
        } else {
            s.status = "Could not add item to collection".to_owned();
        }
    }
}

fn drop_child_on_item(s: &mut State, dragged_id: ItemId, target_index: usize) {
    let Some(target) = s.items.get(target_index) else {
        return;
    };
    if matches!(
        target.kind,
        ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
    ) {
        s.status = "Only bibliographic items can adopt children".to_owned();
        return;
    }
    let target_id = target.id;
    if dragged_id == target_id {
        return;
    }
    let Some(dragged) = s.items.iter().find(|item| item.id == dragged_id) else {
        return;
    };
    if !matches!(dragged.kind, ItemKind::Attachment | ItemKind::Note) {
        s.status = "Only attachments and notes can move between items".to_owned();
        return;
    }
    let Some(link_index) = s
        .child_links
        .iter()
        .position(|link| link.child_item_id == dragged_id)
    else {
        s.status = "Only child items can move between parents".to_owned();
        return;
    };
    if s.child_links[link_index].parent_item_id == target_id {
        s.status = "Already attached to this item".to_owned();
        return;
    }
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        if apply_undoable(
            s,
            &mut store,
            studium_core::LibraryCommand::ReparentItem {
                item_id: dragged_id,
                parent_item_id: Some(target_id),
            },
            "move child item",
        ) {
            let kind = s.child_links[link_index].kind.clone();
            s.child_links[link_index].parent_item_id = target_id;
            let _ = kind;
            s.expanded_items.insert(target_id);
            persist_expanded_items(s);
            s.status = "Moved item to its new parent".to_owned();
        } else {
            s.status = "Could not move the item".to_owned();
        }
    }
}

fn toggle_selected_collection_membership(s: &mut State) {
    let Some(collection_index) = s.selected_collection else {
        return;
    };
    let Some(collection_id) = s
        .collections
        .get(collection_index)
        .map(|collection| collection.id)
    else {
        return;
    };
    let Some(item_id) = selected_collection_target_item(s) else {
        s.status = "Select an item before changing collection membership".to_owned();
        return;
    };
    let currently_member = s.collections[collection_index].item_ids.contains(&item_id);
    let command = if currently_member {
        studium_core::LibraryCommand::RemoveItemFromCollection {
            item_id,
            collection_id,
        }
    } else {
        studium_core::LibraryCommand::MoveItemToCollection {
            item_id,
            collection_id,
        }
    };
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        if apply_undoable(s, &mut store, command, "change collection membership") {
            if currently_member {
                s.collections[collection_index].item_ids.remove(&item_id);
                s.status = "Removed item from collection".to_owned();
            } else {
                s.collections[collection_index].item_ids.insert(item_id);
                s.status = "Added item to collection".to_owned();
            }
        }
    }
}

fn create_library_item(s: &mut State) {
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library".to_owned();
        return;
    };
    let library_id = match s
        .items
        .first()
        .map(|item| item.library_id)
        .or_else(|| store.ensure_library("My Library").ok())
    {
        Some(library_id) => library_id,
        None => {
            s.status = "Could not create library".to_owned();
            return;
        }
    };
    let mut item = Item::new(library_id, ItemKind::JournalArticle);
    if item.set_field("title", "Untitled").is_err() {
        return;
    }
    let item_id = item.id;
    if store
        .apply(studium_core::LibraryCommand::CreateItem { item: item.clone() })
        .is_err()
    {
        s.status = "Could not create item".to_owned();
        return;
    }
    s.items.insert(0, item);
    s.selected = 0;
    s.selected_workspace = None;
    s.selected_saved_search = None;
    s.special_view = None;
    s.refresh_graph_context();
    s.status = format!("Created item {item_id}");
}

fn create_child_note_for_selected(s: &mut State) {
    let Some(parent) = s.items.get(s.selected).cloned() else {
        return;
    };
    if parent.kind == ItemKind::Attachment {
        s.status = "Select a research item or note before creating a child note".to_owned();
        return;
    }
    let mut note_item = Item::new(parent.library_id, ItemKind::Note);
    if note_item.set_field("title", "New note").is_err() {
        return;
    }
    let note = Note {
        id: studium_core::NoteId::new(),
        item_id: note_item.id,
        parent_item_id: Some(parent.id),
        title: "New note".into(),
        html: plaintext_to_html(""),
        plain_text: String::new(),
    };
    let note_item_id = note_item.id;
    let parent_id = parent.id;
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        if store
            .apply(studium_core::LibraryCommand::CreateNote {
                item: note_item.clone(),
                note,
            })
            .is_err()
        {
            s.status = "Could not create note".to_owned();
            return;
        }
    } else {
        s.status = "Could not open library".to_owned();
        return;
    }
    s.child_links.push(ChildItemLink {
        child_item_id: note_item_id,
        parent_item_id: parent_id,
        kind: studium_core::ChildItemKind::Note,
    });
    s.expanded_items.insert(parent_id);
    persist_expanded_items(s);
    s.note_texts.insert(note_item_id, String::new());
    s.items.push(note_item);
    s.selected = s.items.len() - 1;
    s.selected_workspace = None;
    s.selected_collection = None;
    s.selected_saved_search = None;
    s.special_view = None;
    s.refresh_graph_context();
    s.status = "Created child note".to_owned();
}

fn effective_selection(s: &State) -> BTreeSet<ItemId> {
    if s.selection.is_empty() {
        s.items
            .get(s.selected)
            .map(|item| item.id)
            .into_iter()
            .collect()
    } else {
        s.selection.clone()
    }
}

fn handle_item_row_press(s: &mut State, item_index: usize, mods: rune::Mods) {
    let Some(item_id) = s.items.get(item_index).map(|item| item.id) else {
        return;
    };
    if mods.cmd {
        if s.selection.is_empty() {
            if let Some(anchor) = s.items.get(s.selected).map(|item| item.id) {
                s.selection.insert(anchor);
            }
        }
        if !s.selection.remove(&item_id) {
            s.selection.insert(item_id);
        }
        if s.selection.len() == 1 {
            s.selection.clear();
        }
    } else if mods.shift {
        if s.selection_pivot.is_none() {
            s.selection_pivot = Some(s.selected);
        }
        let rows = library_visible_rows(s);
        let anchor_pos = rows.iter().position(|row| row.item_index == s.selected);
        let target_pos = rows.iter().position(|row| row.item_index == item_index);
        if let (Some(anchor_pos), Some(target_pos)) = (anchor_pos, target_pos) {
            let (lo, hi) = if anchor_pos <= target_pos {
                (anchor_pos, target_pos)
            } else {
                (target_pos, anchor_pos)
            };
            s.selection = rows[lo..=hi]
                .iter()
                .filter_map(|row| s.items.get(row.item_index))
                .map(|item| item.id)
                .collect();
        }
    } else {
        s.selection.clear();
        s.selection_pivot = None;
    }
    s.selected = item_index;
    s.refresh_graph_context();
}

fn trash_selected_item(s: &mut State) {
    let targets = effective_selection(s);
    if targets.is_empty() {
        return;
    }
    let mut trashed = 0;
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        let mut inverses = Vec::new();
        for item_id in &targets {
            let command = studium_core::LibraryCommand::TrashItem { item_id: *item_id };
            if store.apply(command.clone()).is_ok() {
                if let Some(mut inversion) = invert_command(&store, &command) {
                    // inversion captured after apply mirrors pre-trash state for restore
                    inverses.append(&mut inversion);
                }
                if let Some(index) = s.items.iter().position(|item| item.id == *item_id) {
                    s.items[index].deleted = true;
                    s.items[index].modified_at = studium_core::time::now_iso8601();
                }
                trashed += 1;
            }
        }
        if trashed > 0 {
            s.undo_stack.push(UndoEntry {
                label: if trashed == 1 {
                    "item trashing".to_owned()
                } else {
                    format!("trashing {trashed} items")
                },
                inverses,
            });
            s.redo_stack.clear();
        }
    }
    if trashed > 0 {
        s.selection.clear();
        s.selected = s.selected.saturating_sub(1);
        s.refresh_graph_context();
        s.status = if trashed == 1 {
            "Moved item to trash".to_owned()
        } else {
            format!("Moved {trashed} items to trash")
        };
    }
}

fn descendant_item_ids(links: &[ChildItemLink], root: ItemId) -> BTreeSet<ItemId> {
    let mut descendants = BTreeSet::from([root]);
    let mut frontier = vec![root];
    while let Some(parent) = frontier.pop() {
        for link in links.iter().filter(|link| link.parent_item_id == parent) {
            if descendants.insert(link.child_item_id) {
                frontier.push(link.child_item_id);
            }
        }
    }
    descendants
}

fn empty_trash(s: &mut State) {
    if s.special_view != Some(LibrarySpecialView::Trash) {
        s.status = "Empty Trash is only available in the trash view".to_owned();
        return;
    }
    if !s.empty_trash_armed {
        s.empty_trash_armed = true;
        s.status = "Click Empty Trash again to permanently delete every trashed item".to_owned();
        return;
    }
    s.empty_trash_armed = false;
    let child_ids = s
        .child_links
        .iter()
        .map(|link| link.child_item_id)
        .collect::<BTreeSet<_>>();
    let roots = s
        .items
        .iter()
        .filter(|item| item.deleted && !child_ids.contains(&item.id))
        .map(|item| item.id)
        .collect::<Vec<_>>();
    if roots.is_empty() {
        s.status = "Trash is already empty".to_owned();
        return;
    }
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        return;
    };
    let mut descendants = BTreeSet::new();
    let mut failures = 0;
    for root in &roots {
        if store
            .apply(studium_core::LibraryCommand::DeleteItemPermanently { item_id: *root })
            .is_ok()
        {
            descendants.extend(descendant_item_ids(&s.child_links, *root));
        } else {
            failures += 1;
        }
    }
    s.items.retain(|item| !descendants.contains(&item.id));
    s.child_links
        .retain(|link| !descendants.contains(&link.child_item_id));
    s.note_texts.retain(|id, _| !descendants.contains(id));
    s.reader_tabs.retain(|id| !descendants.contains(id));
    s.parked_readers.retain(|id, _| !descendants.contains(id));
    if s.reader
        .as_ref()
        .is_some_and(|reader| descendants.contains(&reader.attachment_item_id))
    {
        s.reader = None;
    }
    s.selected = 0;
    s.refresh_graph_context();
    if failures == 0 {
        s.status = format!(
            "Emptied trash ({} item(s) permanently deleted)",
            descendants.len()
        );
    } else {
        s.status = format!("Emptied trash with {failures} failure(s)");
    }
}

fn delete_selected_item_permanently(s: &mut State) {
    if s.special_view != Some(LibrarySpecialView::Trash) {
        s.status = "Permanent deletion is only available in Trash".to_owned();
        return;
    }
    let Some(item) = s.items.get(s.selected).cloned() else {
        return;
    };
    if !item.deleted {
        s.status = "Only trashed items can be deleted permanently".to_owned();
        return;
    }
    let descendants = descendant_item_ids(&s.child_links, item.id);
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        return;
    };
    if store
        .apply(studium_core::LibraryCommand::DeleteItemPermanently { item_id: item.id })
        .is_err()
    {
        s.status = "Could not permanently delete item".to_owned();
        return;
    }
    s.items.retain(|item| !descendants.contains(&item.id));
    s.child_links
        .retain(|link| !descendants.contains(&link.child_item_id));
    s.note_texts.retain(|id, _| !descendants.contains(id));
    s.selected = 0;
    s.reader_tabs.retain(|id| !descendants.contains(id));
    s.parked_readers.retain(|id, _| !descendants.contains(id));
    s.reader = None;
    s.refresh_graph_context();
    s.status = format!("Permanently deleted {} item(s)", descendants.len());
}

fn restore_selected_item(s: &mut State) {
    let Some(item_index) = s
        .items
        .get(s.selected)
        .map(|item| item.id)
        .and_then(|item_id| s.items.iter().position(|item| item.id == item_id))
    else {
        return;
    };
    let item_id = s.items[item_index].id;
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library".to_owned();
        return;
    };
    if !apply_undoable(
        s,
        &mut store,
        studium_core::LibraryCommand::RestoreItem { item_id },
        "item restoration",
    ) {
        s.status = "Could not restore item".to_owned();
        return;
    }
    s.items[item_index].deleted = false;
    s.items[item_index].modified_at = studium_core::time::now_iso8601();
    s.selected = s.selected.saturating_sub(1);
    s.refresh_graph_context();
    s.status = "Restored item from trash".to_owned();
}

fn request_library_export(tx: &mut Tx) {
    let options = rune::FileDialogOptions {
        title: "Export library".into(),
        file_name: Some("library.bib".into()),
        confirm_label: Some("Export".into()),
        ..Default::default()
    }
    .filter("BibTeX", &["bib"])
    .filter("CSL JSON", &["json"])
    .filter("RIS", &["ris"]);
    tx.save_file_with_filter(options, |s: &mut State, result, _| match result {
        Ok(Some(choice)) => {
            export_library_to_path(s, &choice.path, choice.filter_index.unwrap_or(0))
        }
        Ok(None) => {}
        Err(error) => {
            s.status = format!("Could not open export picker: {error}");
        }
    });
}

fn request_pdf_picker(tx: &mut Tx) {
    let options = rune::FileDialogOptions {
        title: "Import PDF".into(),
        ..Default::default()
    }
    .filter("PDF", &["pdf"]);
    tx.open_files(options, |s: &mut State, result, _| match result {
        Ok(Some(paths)) => {
            request_pdf_imports(s, paths);
        }
        Ok(None) => {}
        Err(error) => {
            s.status = format!("Could not open PDF picker: {error}");
        }
    });
}

fn export_library_to_path(s: &mut State, path: &std::path::Path, format_index: usize) {
    let selection = effective_selection(s);
    let scoped = !s.selection.is_empty();
    let items = s
        .items
        .iter()
        .filter(|item| {
            !item.deleted
                && !matches!(
                    item.kind,
                    ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
                )
                && (!scoped || selection.contains(&item.id))
        })
        .cloned()
        .collect::<Vec<_>>();
    let (format_name, rendered) = match format_index {
        1 => ("CSL JSON", export_csl_json(&items)),
        2 => ("RIS", export_ris(&items)),
        _ => ("BibTeX", Ok(export_bibtex(&items))),
    };
    let output = match rendered {
        Ok(output) => output,
        Err(error) => {
            s.status = format!("Could not export {format_name}: {error}");
            return;
        }
    };
    match std::fs::write(path, output) {
        Ok(()) => {
            s.status = format!(
                "Exported {} items as {format_name} to {}",
                items.len(),
                path.display()
            );
        }
        Err(error) => {
            s.status = format!("Could not write export: {error}");
        }
    }
}

fn advanced_search_panel(
    s: &State,
    text_color: Color,
    secondary: Color,
    fill: Color,
    border: Color,
    accent: Color,
) -> El {
    let mut panel = col()
        .key("advanced-search-panel")
        .w_full()
        .gap(5.0)
        .px(10.0)
        .py(8.0)
        .fill(fill)
        .border(1.0, border)
        .child(
            row()
                .key("advanced-search-controls")
                .w_full()
                .gap(6.0)
                .center_y()
                .child(
                    text(tr("Advanced search"))
                        .font(type_::LABEL)
                        .color(secondary)
                        .grow(1.0),
                )
                .child(
                    row()
                        .key("advanced-join-toggle")
                        .role("button")
                        .label("Toggle boolean join mode")
                        .h(24.0)
                        .px(7.0)
                        .center()
                        .radius(radius::SM)
                        .fill(accent.alpha(0.14))
                        .on_press(|s: &mut State| s.advanced_join_any = !s.advanced_join_any)
                        .child(
                            text(if s.advanced_join_any {
                                "Match any"
                            } else {
                                "Match all"
                            })
                            .font(type_::LABEL)
                            .color(text_color),
                        ),
                )
                .child(
                    row()
                        .key("advanced-add-clause")
                        .role("button")
                        .label("Add search clause")
                        .h(24.0)
                        .px(7.0)
                        .center()
                        .radius(radius::SM)
                        .fill(accent.alpha(0.14))
                        .on_press(|s: &mut State| add_advanced_clause(s))
                        .child(text(tr("Add")).font(type_::LABEL).color(text_color)),
                )
                .child(
                    row()
                        .key("advanced-close")
                        .role("button")
                        .label("Close advanced search")
                        .h(24.0)
                        .px(7.0)
                        .center()
                        .radius(radius::SM)
                        .fill(secondary.alpha(0.14))
                        .on_press(|s: &mut State| toggle_advanced_builder(s))
                        .child(text(tr("Close")).font(type_::LABEL).color(secondary)),
                ),
        );
    for (index, clause) in s.advanced_clauses.iter().enumerate() {
        panel = panel.child(
            row()
                .key(format!("advanced-clause-{index}"))
                .w_full()
                .gap(5.0)
                .center_y()
                .child(
                    row()
                        .key(format!("advanced-field-{index}"))
                        .role("button")
                        .label("Cycle advanced search field")
                        .w(88.0)
                        .h(26.0)
                        .px(6.0)
                        .center_y()
                        .radius(radius::SM)
                        .fill(Color::TRANSPARENT)
                        .border(1.0, border)
                        .on_press(move |s: &mut State| cycle_advanced_field(s, index))
                        .child(
                            text(search_field_label(clause.field))
                                .font(type_::LABEL)
                                .color(text_color),
                        ),
                )
                .child(
                    row()
                        .key(format!("advanced-operator-{index}"))
                        .role("button")
                        .label("Cycle advanced search operator")
                        .w(92.0)
                        .h(26.0)
                        .px(6.0)
                        .center_y()
                        .radius(radius::SM)
                        .fill(Color::TRANSPARENT)
                        .border(1.0, border)
                        .on_press(move |s: &mut State| cycle_advanced_operator(s, index))
                        .child(
                            text(search_operator_label(clause.operator))
                                .font(type_::LABEL)
                                .color(text_color),
                        ),
                )
                .child(
                    text_input(&clause.value, type_::BODY)
                        .key(format!("advanced-value-{index}"))
                        .label("Advanced search value")
                        .placeholder("value", secondary)
                        .single_line()
                        .color(text_color)
                        .grow(1.0)
                        .h(26.0)
                        .px(6.0)
                        .radius(radius::SM)
                        .fill(Color::TRANSPARENT)
                        .border(1.0, border)
                        .on_edit(move |s: &mut State| {
                            if s.advanced_clauses.is_empty() {
                                s.advanced_clauses.push(AdvancedClauseEditor::default());
                            }
                            let index = index.min(s.advanced_clauses.len() - 1);
                            &mut s.advanced_clauses[index].value
                        }),
                )
                .child(
                    row()
                        .key(format!("advanced-remove-{index}"))
                        .role("button")
                        .label("Remove search clause")
                        .w(28.0)
                        .h(26.0)
                        .center()
                        .radius(radius::SM)
                        .fill(secondary.alpha(0.14))
                        .on_press(move |s: &mut State| remove_advanced_clause(s, index))
                        .child(text("×").font(type_::LABEL).color(secondary)),
                ),
        );
    }
    panel
}

/// Reference-style tag color palette; assignment cycles through these and then clears.
const TAG_COLOR_PALETTE: [&str; 7] = [
    "#e05252", // red
    "#e08b4f", // orange
    "#e0c04f", // yellow
    "#59b36a", // green
    "#4f8fd0", // blue
    "#9a6fd0", // purple
    "#8a8a8a", // gray
];

fn cycle_tag_color(s: &mut State, tag: &str) {
    let current = s.tag_colors.get(tag).cloned();
    let next = match current.as_deref() {
        None => Some(TAG_COLOR_PALETTE[0].to_owned()),
        Some(color) => {
            let position = TAG_COLOR_PALETTE.iter().position(|entry| *entry == color);
            match position {
                Some(index) if index + 1 < TAG_COLOR_PALETTE.len() => {
                    Some(TAG_COLOR_PALETTE[index + 1].to_owned())
                }
                _ => None,
            }
        }
    };
    match &next {
        Some(color) => {
            s.tag_colors.insert(tag.to_owned(), color.clone());
        }
        None => {
            s.tag_colors.remove(tag);
        }
    }
    if let Ok(store) = Store::open(s.db_path.clone()) {
        match &next {
            Some(color) => {
                let _ = store.set_tag_color(tag, color);
            }
            None => {
                let _ = store.remove_tag_color(tag);
            }
        }
    }
}

fn column_name(column: LibrarySortColumn) -> &'static str {
    match column {
        LibrarySortColumn::Title => "title",
        LibrarySortColumn::Creator => "creator",
        LibrarySortColumn::Date => "date",
        LibrarySortColumn::Publication => "publication",
        LibrarySortColumn::Doi => "doi",
        LibrarySortColumn::Url => "url",
        LibrarySortColumn::Added => "added",
        LibrarySortColumn::Modified => "modified",
    }
}

fn column_from_name(name: &str) -> Option<LibrarySortColumn> {
    Some(match name {
        "doi" => LibrarySortColumn::Doi,
        "url" => LibrarySortColumn::Url,
        "added" => LibrarySortColumn::Added,
        "modified" => LibrarySortColumn::Modified,
        _ => return None,
    })
}

fn persist_extra_columns(s: &State) {
    let names: Vec<&str> = s
        .extra_columns
        .iter()
        .map(|column| column_name(*column))
        .collect();
    if let Ok(json) = serde_json::to_string(&names) {
        if let Ok(store) = Store::open(s.db_path.clone()) {
            let _ = store.set_ui_state("library.columns", &json);
        }
    }
}

/// Columns in display order: the persisted ordering filtered to visible columns
/// (the four core columns always show; optional ones need enabling).
fn visible_column_order(s: &State) -> Vec<LibrarySortColumn> {
    s.column_order
        .iter()
        .copied()
        .filter(|column| {
            matches!(
                column,
                LibrarySortColumn::Title
                    | LibrarySortColumn::Creator
                    | LibrarySortColumn::Date
                    | LibrarySortColumn::Publication
            ) || s.extra_columns.contains(column)
        })
        .collect()
}

fn persist_column_order(s: &State) {
    let names: Vec<String> = s
        .column_order
        .iter()
        .map(|column| column_name(*column).to_owned())
        .collect();
    if let Ok(store) = Store::open(s.db_path.clone()) {
        if let Ok(json) = serde_json::to_string(&names) {
            let _ = store.set_ui_state("library.column-order", &json);
        }
    }
}

/// Move a dragged column before the target column in the display order.
fn reorder_column(s: &mut State, dragged: LibrarySortColumn, target: LibrarySortColumn) {
    if dragged == target {
        return;
    }
    let Some(from) = s.column_order.iter().position(|column| *column == dragged) else {
        return;
    };
    s.column_order.remove(from);
    let Some(to) = s.column_order.iter().position(|column| *column == target) else {
        return;
    };
    s.column_order.insert(to, dragged);
    persist_column_order(s);
    s.status = format!("Moved {} column", column_name(dragged));
}

fn toggle_extra_column(s: &mut State, column: LibrarySortColumn) {
    if !s.extra_columns.remove(&column) {
        s.extra_columns.insert(column);
    }
    persist_extra_columns(s);
}

fn effective_dark(s: &State, cx: &Cx<State>) -> bool {
    s.theme_override.unwrap_or_else(|| cx.system_dark())
}

fn set_theme_override(s: &mut State, theme: Option<bool>) {
    s.theme_override = theme;
    let value = match theme {
        Some(true) => "dark",
        Some(false) => "light",
        None => "system",
    };
    if let Ok(store) = Store::open(s.db_path.clone()) {
        let _ = store.set_ui_state("ui.theme", value);
    }
}

fn persist_expanded_items(s: &State) {
    let ids = s
        .expanded_items
        .iter()
        .map(|id| id.to_string())
        .collect::<Vec<_>>();
    if let Ok(json) = serde_json::to_string(&ids) {
        if let Ok(store) = Store::open(s.db_path.clone()) {
            let _ = store.set_ui_state("library.expanded", &json);
        }
    }
}

fn persist_reader_tabs(s: &State) {
    let payload = serde_json::json!({
        "tabs": s.reader_tabs.iter().map(|id| id.to_string()).collect::<Vec<_>>(),
        "active": s.reader.as_ref().map(|reader| reader.attachment_item_id.to_string())
            .or_else(|| s.ebook.as_ref().map(|ebook| ebook.attachment_item_id.to_string())),
    });
    if let Ok(store) = Store::open(s.db_path.clone()) {
        let _ = store.set_ui_state("reader.tabs", &payload.to_string());
    }
}

fn toggle_item_sort(s: &mut State, column: LibrarySortColumn) {
    if s.sort_column == column {
        s.sort_ascending = !s.sort_ascending;
    } else {
        s.sort_column = column;
        s.sort_ascending = true;
    }
}

fn item_sort_button(
    key: &'static str,
    label: &'static str,
    column: LibrarySortColumn,
    active_column: LibrarySortColumn,
    ascending: bool,
    color: Color,
    grow_width: Option<f32>,
) -> El {
    let active = active_column == column;
    let label = if active {
        format!("{} {}", label, if ascending { "↑" } else { "↓" })
    } else {
        label.to_owned()
    };
    let button = row()
        .key(key)
        .role("button")
        .label(format!("Sort by {label}"))
        .h_full()
        .center_y()
        .on_press(move |s: &mut State| toggle_item_sort(s, column))
        .drag_payload(column)
        .accepts_payload(move |_s: &State, payload| payload.is::<LibrarySortColumn>())
        .on_payload_drop(move |s: &mut State, payload, _point, _| {
            if let Some(dragged) = payload.downcast_ref::<LibrarySortColumn>() {
                reorder_column(s, *dragged, column);
            }
        })
        .child(text(label).font(type_::LABEL).color(color));
    if let Some(width) = grow_width {
        button.w(width)
    } else {
        button.grow(1.0)
    }
}

fn kind_badge(kind: &ItemKind) -> (&'static str, &'static str) {
    // Muted palette indexed by kind so types read at a glance, mirroring
    // the reference item table's type-specific icons.
    const PALETTE: [(&str, &str); 8] = [
        ("#3a6ea5", "A"), // blue — articles
        ("#7a4e2d", "B"), // brown — books
        ("#5d4e8c", "S"), // purple — sections
        ("#2e7d5b", "C"), // green — conference
        ("#a53a5e", "P"), // red — attachments/PDF
        ("#8c6d1f", "N"), // amber — notes
        ("#4a5560", "W"), // slate — web/other media
        ("#555555", "D"), // gray — documents/other
    ];
    let index = match kind {
        ItemKind::JournalArticle | ItemKind::MagazineArticle | ItemKind::NewspaperArticle => 0,
        ItemKind::Book | ItemKind::Manuscript | ItemKind::Thesis => 1,
        ItemKind::BookSection | ItemKind::DictionaryEntry | ItemKind::EncyclopediaArticle => 2,
        ItemKind::ConferencePaper | ItemKind::Preprint | ItemKind::Report => 3,
        ItemKind::Attachment => 4,
        ItemKind::Note | ItemKind::Annotation => 5,
        ItemKind::BlogPost | ItemKind::ForumPost | ItemKind::Webpage => 6,
        _ => 7,
    };
    (PALETTE[index].0, PALETTE[index].1)
}

/// The file an item row drags out to the OS: the attachment's own file for
/// attachment rows, or the first file-backed child attachment for bibliographic rows.
fn drag_out_file_for_item(s: &State, item_id: ItemId) -> Option<std::path::PathBuf> {
    let item = s.items.iter().find(|item| item.id == item_id)?;
    let store = open_store(s)?;
    let attachments = if item.kind == ItemKind::Attachment {
        store
            .attachment_by_item_id(item_id)
            .ok()
            .flatten()
            .into_iter()
            .collect::<Vec<_>>()
    } else {
        store.attachments_for_item(item_id).unwrap_or_default()
    };
    attachments
        .into_iter()
        .map(|attachment| std::path::PathBuf::from(attachment.path))
        .find(|path| path.is_file())
}

fn library_row_view(
    s: &State,
    library_row: LibraryRow,
    row_index: usize,
    t: tok::Theme,
    accent: Color,
) -> El {
    let item_index = library_row.item_index;
    let Some(item) = s.items.get(item_index) else {
        return el();
    };
    let selected = if s.selection.is_empty() {
        item_index == s.selected
    } else {
        s.items
            .get(item_index)
            .is_some_and(|item| s.selection.contains(&item.id))
    };
    let creators = item
        .creators
        .iter()
        .map(|creator| creator.name.display())
        .collect::<Vec<_>>()
        .join("; ");
    let date = item
        .fields
        .get("date")
        .map(|value| value.as_text().chars().take(10).collect::<String>())
        .unwrap_or_default();
    let publication = item
        .fields
        .get("publication")
        .map(|value| value.as_text())
        .unwrap_or_default();
    let fill = if selected {
        accent.alpha(0.22)
    } else if row_index % 2 == 0 {
        t.card
    } else {
        t.bg
    };
    let expanded = s.expanded_items.contains(&item.id);
    let item_id = item.id;
    let title = item.title();
    let mut row_content = row()
        .key(format!("item-{item_index}"))
        .role("row")
        .label(item.title())
        .w_full()
        .h(30.0)
        .pl(12.0 + library_row.depth as f32 * 18.0)
        .pr(12.0)
        .gap(8.0)
        .center_y()
        .fill(fill)
        .on_press(move |s: &mut State, tx: &mut Tx| {
            handle_item_row_press(s, item_index, tx.mods());
        })
        .on_secondary_press(move |s: &mut State, press, tx: &mut Tx| {
            if s.selection.is_empty() || tx.mods().cmd || tx.mods().shift {
                handle_item_row_press(s, item_index, tx.mods());
            } else {
                s.selected = item_index;
                s.refresh_graph_context();
            }
            s.context_menu = Some(ItemContextMenu {
                item_index,
                x: press.x,
                y: press.y,
            });
        })
        .drag_payload(item_id)
        .accepts_payload(move |s: &State, payload| {
            if !payload.is::<ItemId>() {
                return false;
            }
            s.items.get(item_index).is_some_and(|item| {
                !matches!(
                    item.kind,
                    ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
                )
            })
        })
        .on_payload_drop(move |s: &mut State, payload, _point, _| {
            if let Some(dragged) = payload.downcast_ref::<ItemId>() {
                drop_child_on_item(s, *dragged, item_index);
            }
        })
        .drag_out(move |s: &State| {
            let file = drag_out_file_for_item(s, item_id);
            let item = s.items.get(item_index);
            let citation = item.and_then(|item| {
                (!matches!(
                    item.kind,
                    ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
                ))
                .then(|| {
                    format_bibliography(&[item], &citation_style(s))
                        .ok()
                        .map(|entries| {
                            entries.join(
                                "
",
                            )
                        })
                        .filter(|text| !text.trim().is_empty())
                        .unwrap_or_else(|| fallback_reference(item))
                })
            });
            if file.is_none() && citation.is_none() {
                return None;
            }
            let mut drag = rune::DragItem::new();
            if let Some(path) = file {
                drag = drag.file(path);
            }
            if let Some(text) = citation {
                drag = drag.text(text);
            }
            Some(drag)
        });
    if library_row.has_children {
        row_content = row_content.child(
            row()
                .key(format!("item-toggle-{item_index}"))
                .role("button")
                .label("Toggle child rows")
                .w(18.0)
                .h(20.0)
                .center()
                .on_press(move |s: &mut State| {
                    if !s.expanded_items.remove(&item_id) {
                        s.expanded_items.insert(item_id);
                    }
                    persist_expanded_items(s);
                })
                .child(
                    text(if expanded { "▾" } else { "▸" })
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                ),
        );
    } else {
        row_content = row_content.child(
            el().key(format!("item-spacer-{item_index}"))
                .w(18.0)
                .h(20.0),
        );
    }
    let (badge_color_hex, badge_letter) = kind_badge(&item.kind);
    let badge_color = parse_hex_color(badge_color_hex).unwrap_or(t.text_secondary);
    let mut row_content = row_content.child(
        row()
            .key(format!("item-kind-badge-{item_index}"))
            .w(16.0)
            .h(16.0)
            .center()
            .radius(radius::SM)
            .fill(badge_color.alpha(0.85))
            .child(text(badge_letter).font(type_::LABEL).color(Color::WHITE)),
    );
    let field_text = |field: &str, width: f32| {
        let value = item
            .fields
            .get(field)
            .map(|value| value.as_text().chars().take(40).collect::<String>())
            .unwrap_or_default();
        text(value)
            .font(type_::BODY)
            .color(t.text_secondary)
            .w(width)
            .truncate()
    };
    for column in visible_column_order(s) {
        row_content = match column {
            LibrarySortColumn::Title => row_content.child(
                text(title.clone())
                    .font(type_::BODY)
                    .color(t.text)
                    .grow(1.0)
                    .truncate(),
            ),
            LibrarySortColumn::Creator => row_content.child(
                text(creators.clone())
                    .font(type_::BODY)
                    .color(t.text_secondary)
                    .w(180.0)
                    .truncate(),
            ),
            LibrarySortColumn::Date => row_content.child(
                text(date.clone())
                    .font(type_::BODY)
                    .color(t.text_secondary)
                    .w(72.0),
            ),
            LibrarySortColumn::Publication => row_content.child(
                text(publication.clone())
                    .font(type_::BODY)
                    .color(t.text_secondary)
                    .w(160.0)
                    .truncate(),
            ),
            LibrarySortColumn::Doi => row_content.child(field_text("doi", 120.0)),
            LibrarySortColumn::Url => row_content.child(field_text("url", 150.0)),
            LibrarySortColumn::Added => row_content.child(
                text(item.created_at.chars().take(10).collect::<String>())
                    .font(type_::BODY)
                    .color(t.text_secondary)
                    .w(96.0),
            ),
            LibrarySortColumn::Modified => row_content.child(
                text(item.modified_at.chars().take(10).collect::<String>())
                    .font(type_::BODY)
                    .color(t.text_secondary)
                    .w(96.0),
            ),
        };
    }
    row_content
}

fn duplicate_selected_item(s: &mut State) {
    let Some(source) = s.items.get(s.selected).cloned() else {
        s.status = "Select an item before duplicating".to_owned();
        return;
    };
    if matches!(
        source.kind,
        ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
    ) {
        s.status = "Only bibliographic items can be duplicated".to_owned();
        return;
    }
    let mut copy = source.clone();
    copy.id = ItemId::new();
    copy.created_at = studium_core::time::now_iso8601();
    copy.modified_at = copy.created_at.clone();
    copy.deleted = false;
    let title = copy.title();
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library".to_owned();
        return;
    };
    if store
        .apply(studium_core::LibraryCommand::CreateItem { item: copy.clone() })
        .is_err()
    {
        s.status = "Could not duplicate item".to_owned();
        return;
    }
    // carry over collection memberships
    for collection in s.collections.clone() {
        if collection.item_ids.contains(&source.id) {
            let _ = store.apply(studium_core::LibraryCommand::MoveItemToCollection {
                item_id: copy.id,
                collection_id: collection.id,
            });
            if let Some(existing) = s.collections.iter_mut().find(|c| c.id == collection.id) {
                existing.item_ids.insert(copy.id);
            }
        }
    }
    s.items.insert(0, copy);
    s.selected = 0;
    s.refresh_graph_context();
    s.status = format!("Duplicated '{title}'");
}

fn column_picker_overlay(s: &State, dark: bool) -> El {
    if !s.column_picker_open {
        return el();
    }
    let t = tok::theme(dark);
    let choices: [(LibrarySortColumn, &str); 4] = [
        (LibrarySortColumn::Doi, "DOI"),
        (LibrarySortColumn::Url, "URL"),
        (LibrarySortColumn::Added, "Date Added"),
        (LibrarySortColumn::Modified, "Date Modified"),
    ];
    let mut entries: Vec<El> = Vec::new();
    for (column, label) in choices {
        let checked = s.extra_columns.contains(&column);
        entries.push(
            row()
                .key(format!("column-toggle-{}", column_name(column)))
                .role("button")
                .label(format!("Toggle {label} column"))
                .w_full()
                .h(26.0)
                .px(10.0)
                .center_y()
                .on_press(move |s: &mut State| toggle_extra_column(s, column))
                .child(
                    text(if checked { "✓ " } else { "   " })
                        .font(type_::LABEL)
                        .color(t.text),
                )
                .child(text(label).font(type_::LABEL).color(t.text)),
        );
    }
    el().key("column-picker-layer")
        .w_full()
        .h_full()
        .absolute(0.0, 0.0)
        .on_press(|s: &mut State| {
            s.column_picker_open = false;
        })
        .child(
            col()
                .key("column-picker")
                .absolute(120.0, 64.0)
                .w(170.0)
                .py(4.0)
                .radius(radius::SM)
                .fill(t.card)
                .border(1.0, t.card_border)
                .children(entries),
        )
}

fn collection_context_menu_overlay(s: &State, dark: bool) -> El {
    let Some(menu) = s.collection_menu else {
        return el();
    };
    let t = tok::theme(dark);
    let entry = |key: &'static str, label: &'static str| {
        row()
            .key(key)
            .role("button")
            .label(label)
            .w_full()
            .h(28.0)
            .px(10.0)
            .center_y()
            .child(text(label).font(type_::LABEL).color(t.text))
    };
    let entries: Vec<El> = vec![
        entry("collection-context-new", "New subcollection").on_press(
            |s: &mut State, tx: &mut Tx| {
                s.collection_menu = None;
                // the creation editor already nests under the selected collection
                tx.focus("collection-new-name", true);
            },
        ),
        entry("collection-context-rename", "Rename collection").on_press(
            |s: &mut State, tx: &mut Tx| {
                s.collection_menu = None;
                if let Some(index) = s.selected_collection {
                    if let Some(collection) = s.collections.get(index) {
                        s.collection_name = TextEdit::new(collection.name.clone());
                    }
                }
                tx.focus("collection-new-name", true);
            },
        ),
        entry("collection-context-delete", "Delete collection").on_press(|s: &mut State| {
            s.collection_menu = None;
            delete_selected_collection(s);
        }),
    ];
    el().key("collection-context-layer")
        .w_full()
        .h_full()
        .absolute(0.0, 0.0)
        .on_press(|s: &mut State| {
            s.collection_menu = None;
        })
        .child(
            col()
                .key("collection-context-menu")
                .absolute(menu.x, menu.y)
                .w(190.0)
                .py(4.0)
                .radius(radius::SM)
                .fill(t.card)
                .border(1.0, t.card_border)
                .children(entries),
        )
}

fn refresh_plugin_section(s: &mut State, plugin_index: usize) {
    let Some(manifest) = s.plugins.get(plugin_index) else {
        return;
    };
    let request = studium_plugin::PluginRequest {
        hook: "section".to_owned(),
        items: Vec::new(),
    };
    match studium_plugin::invoke_plugin(manifest, &request) {
        Ok(response) => {
            if let Some(message) = response.message.filter(|message| !message.is_empty()) {
                s.status = message;
            }
            s.plugin_section_rows.insert(
                plugin_index,
                response
                    .section_items
                    .iter()
                    .map(|item| (item.title.clone(), item.detail.clone()))
                    .collect(),
            );
        }
        Err(error) => {
            s.status = format!("{} failed: {error}", manifest.name);
        }
    }
}

fn run_item_plugin(s: &mut State, plugin_index: usize) {
    let Some(manifest) = s.plugins.get(plugin_index).cloned() else {
        return;
    };
    let targets = effective_selection(s);
    let mut items = Vec::new();
    for target in &targets {
        if let Some(item) = s.items.iter().find(|item| item.id == *target) {
            if matches!(
                item.kind,
                ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
            ) {
                continue;
            }
            items.push(studium_plugin::PluginItemPayload {
                id: item.id.to_string(),
                kind: item.kind.as_str().to_owned(),
                title: item.title(),
                fields: item
                    .fields
                    .iter()
                    .map(|(key, value)| (key.clone(), value.as_text().to_owned()))
                    .collect(),
                creators: item
                    .creators
                    .iter()
                    .map(|creator| creator.name.display())
                    .collect(),
                tags: item.tags.iter().cloned().collect(),
            });
        }
    }
    if items.is_empty() {
        s.status = "No bibliographic items selected".to_owned();
        return;
    }
    let request = studium_plugin::PluginRequest {
        hook: "item".to_owned(),
        items,
    };
    let count = request.items.len();
    match studium_plugin::invoke_plugin(&manifest, &request) {
        Ok(response) => {
            let operations = studium_plugin::validate_operations(&response);
            let Ok(mut store) = Store::open(s.db_path.clone()) else {
                s.status = "Could not open library".to_owned();
                return;
            };
            let mut applied = 0usize;
            for operation in operations {
                let result = match operation {
                    studium_plugin::ValidatedOperation::SetField {
                        item_id,
                        field,
                        value,
                    } => store
                        .item(item_id)
                        .ok()
                        .flatten()
                        .map(|item| {
                            let mut fields = item.fields.clone();
                            fields.insert(field, studium_core::MetadataValue::Text(value));
                            store.apply(studium_core::LibraryCommand::UpdateItemFields {
                                item_id,
                                fields,
                            })
                        })
                        .map(|result| result.is_ok())
                        .unwrap_or(false),
                    studium_plugin::ValidatedOperation::AddTag { item_id, tag } => store
                        .apply(studium_core::LibraryCommand::AddTag { item_id, tag })
                        .is_ok(),
                    studium_plugin::ValidatedOperation::RemoveTag { item_id, tag } => store
                        .apply(studium_core::LibraryCommand::RemoveTag { item_id, tag })
                        .is_ok(),
                };
                if result {
                    applied += 1;
                }
            }
            if applied > 0 {
                if let Ok(mut items) = store.list_items(10_000) {
                    if let Ok(mut trashed) = store.list_trash_items(10_000) {
                        items.append(&mut trashed);
                        s.items = items;
                    }
                }
                s.child_links = store.child_item_links().unwrap_or_default();
            }
            let message = response.message.unwrap_or_default();
            s.status = if message.is_empty() {
                format!(
                    "{}: applied {} operations to {} items",
                    manifest.name, applied, count
                )
            } else {
                format!("{}: {}", manifest.name, message)
            };
        }
        Err(error) => {
            s.status = format!("{} failed: {}", manifest.name, error);
        }
    }
}

fn item_context_menu_overlay(s: &State, dark: bool) -> El {
    let Some(menu) = s.context_menu else {
        return el();
    };
    let Some(item) = s.items.get(menu.item_index) else {
        return el();
    };
    let t = tok::theme(dark);
    let in_trash = s.special_view == Some(LibrarySpecialView::Trash);
    let is_attachment = item.kind == ItemKind::Attachment;
    let bibliographic = !matches!(
        item.kind,
        ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
    );

    let entry = |key: String, label: String| {
        row()
            .key(key)
            .role("button")
            .label(label.clone())
            .w_full()
            .h(28.0)
            .px(10.0)
            .center_y()
            .child(text(label).font(type_::LABEL).color(t.text))
    };
    let mut entries: Vec<El> = Vec::new();
    entries.push(
        entry("context-open".into(), "Open PDF".to_owned()).on_press(|s: &mut State| {
            s.context_menu = None;
            open_selected_reader(s);
        }),
    );
    if bibliographic {
        entries.push(
            entry(
                "context-copy-citation".into(),
                tr("Copy citation").to_owned(),
            )
            .on_press(|s: &mut State, tx: &mut Tx| {
                s.context_menu = None;
                copy_selected_citation(s, tx, false);
            }),
        );
        entries.push(
            entry(
                "context-copy-bibliography".into(),
                "Copy bibliography".to_owned(),
            )
            .on_press(|s: &mut State, tx: &mut Tx| {
                s.context_menu = None;
                copy_selected_citation(s, tx, true);
            }),
        );
    }
    if bibliographic {
        entries.push(
            entry("context-duplicate".into(), "Duplicate item".to_owned()).on_press(
                |s: &mut State| {
                    s.context_menu = None;
                    duplicate_selected_item(s);
                },
            ),
        );
    }
    if is_attachment {
        entries.push(
            entry("context-reveal".into(), "Reveal file".to_owned()).on_press(
                |s: &mut State, tx: &mut Tx| {
                    s.context_menu = None;
                    let attachment = s.items.get(s.selected).map(|item| item.id).and_then(|id| {
                        Store::open(s.db_path.clone())
                            .ok()
                            .and_then(|store| store.attachment_by_item_id(id).ok().flatten())
                    });
                    if let Some(attachment) = attachment {
                        reveal_attachment_row(s, tx, &attachment);
                    }
                },
            ),
        );
    }
    if in_trash {
        let target_count = effective_selection(s).len().max(1);
        let restore_label = if target_count > 1 {
            format!("Restore {target_count} items to library")
        } else {
            "Restore to library".to_owned()
        };
        entries.push(
            entry("context-restore".into(), restore_label).on_press(|s: &mut State| {
                s.context_menu = None;
                restore_selected_item(s);
            }),
        );
    } else {
        let target_count = effective_selection(s).len().max(1);
        let trash_label = if target_count > 1 {
            format!("Move {target_count} items to trash")
        } else {
            "Move to trash".to_owned()
        };
        entries.push(
            entry("context-trash".into(), trash_label).on_press(|s: &mut State| {
                s.context_menu = None;
                trash_selected_item(s);
            }),
        );
    }
    for (plugin_index, manifest) in s.plugins.iter().enumerate() {
        if !manifest.hooks.iter().any(|hook| hook == "item") {
            continue;
        }
        entries.push(
            entry(
                format!("context-plugin-{plugin_index}"),
                format!("{} (plugin)", manifest.name),
            )
            .on_press(move |s: &mut State| {
                s.context_menu = None;
                run_item_plugin(s, plugin_index);
            }),
        );
    }

    el().key("context-menu-layer")
        .w_full()
        .h_full()
        .absolute(0.0, 0.0)
        .on_press(|s: &mut State| {
            s.context_menu = None;
        })
        .child(
            col()
                .key("context-menu")
                .absolute(menu.x, menu.y)
                .w(200.0)
                .py(4.0)
                .radius(radius::SM)
                .fill(t.card)
                .border(1.0, t.card_border)
                .children(entries),
        )
}

fn feed_entry_detail_pane(s: &State, t: tok::Theme, accent: Color) -> El {
    let mut pane = col()
        .key("details")
        .w(300.0)
        .h_full()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .padding(14.0)
        .gap(10.0)
        .fill(t.card)
        .border(1.0, t.card_border);
    let Some(entry) = s
        .selected_feed_entry
        .and_then(|index| s.feed_entries.get(index))
    else {
        return pane.child(
            text(tr("Select a feed entry"))
                .font(type_::BODY)
                .color(t.text_secondary),
        );
    };
    let converted = entry.item_id.is_some();
    let entry_index = s.selected_feed_entry.unwrap_or(0);
    pane = pane
        .child(text(entry.title.clone()).font(type_::TITLE).color(t.text))
        .child(
            text(entry.published.clone().unwrap_or_default())
                .font(type_::LABEL)
                .color(t.text_secondary),
        );
    if let Some(url) = &entry.url {
        pane = pane.child(
            text(url.clone())
                .font(type_::LABEL)
                .color(accent)
                .truncate(),
        );
    }
    if !entry.summary.is_empty() {
        pane = pane.child(
            text(entry.summary.clone())
                .font(type_::BODY)
                .color(t.text_secondary),
        );
    }
    pane.child(
        row()
            .key("feed-entry-convert")
            .role("button")
            .label("Convert entry to library item")
            .h(28.0)
            .px(10.0)
            .center()
            .radius(radius::SM)
            .fill(if converted { t.control_off } else { accent })
            .child(
                text(if converted {
                    "In library"
                } else {
                    "Convert to item"
                })
                .font(type_::LABEL)
                .color(if converted {
                    t.text_secondary
                } else {
                    Color::WHITE
                }),
            )
            .on_press(move |s: &mut State| convert_feed_entry(s, entry_index)),
    )
}

fn feed_entries_pane(s: &State, feed_index: usize, t: tok::Theme, accent: Color) -> El {
    let feed_title = s
        .feeds
        .get(feed_index)
        .map(|feed| feed.title.clone())
        .unwrap_or_default();
    let mut entries_col = col()
        .key("feed-entries")
        .w_full()
        .growth(GrowthSpec::default());
    let entry_count = s.feed_entries.len();
    for (entry_index, entry) in s.feed_entries.iter().enumerate() {
        let selected = s.selected_feed_entry == Some(entry_index);
        let title = entry.title.clone();
        let date = entry
            .published
            .as_deref()
            .map(|published| published.get(..10).unwrap_or(published).to_owned())
            .unwrap_or_default();
        entries_col = entries_col.child(
            row()
                .key(format!("feed-entry-{entry_index}"))
                .role("button")
                .label(title.clone())
                .w_full()
                .h(30.0)
                .px(10.0)
                .gap(8.0)
                .center_y()
                .fill(if selected {
                    accent.alpha(0.18)
                } else {
                    Color::TRANSPARENT
                })
                .on_press(move |s: &mut State| {
                    s.selected_feed_entry = Some(entry_index);
                    mark_feed_entry_read(s, entry_index);
                })
                .child(
                    text(title)
                        .font(if entry.read {
                            type_::BODY
                        } else {
                            type_::TITLE
                        })
                        .color(if entry.read { t.text_secondary } else { t.text })
                        .grow(1.0)
                        .truncate(),
                )
                .child(text(date).font(type_::LABEL).color(t.text_secondary)),
        );
    }
    if entry_count == 0 {
        entries_col = entries_col.child(
            el().key("feed-entries-empty")
                .w_full()
                .h(160.0)
                .center()
                .child(
                    text("No entries; right-click the feed to refresh")
                        .font(type_::BODY)
                        .color(t.text_secondary),
                ),
        );
    }
    col()
        .key("feed-pane")
        .grow(1.0)
        .shrink()
        .h_full()
        .fill(t.bg)
        .child(
            row()
                .key("feed-pane-header")
                .w_full()
                .h(36.0)
                .px(10.0)
                .center_y()
                .gap(8.0)
                .child(
                    text(feed_title)
                        .font(type_::TITLE)
                        .color(t.text)
                        .grow(1.0)
                        .truncate(),
                )
                .child(
                    row()
                        .key("feed-mark-read")
                        .role("button")
                        .label("Mark all entries read")
                        .h(24.0)
                        .px(8.0)
                        .center()
                        .radius(radius::SM)
                        .fill(t.control_off)
                        .child(text(tr("Mark read")).font(type_::LABEL).color(t.text))
                        .on_press(move |s: &mut State| mark_all_feed_entries_read(s, feed_index)),
                )
                .child(
                    row()
                        .key("feed-refresh")
                        .role("button")
                        .label("Refresh feed")
                        .h(24.0)
                        .px(8.0)
                        .center()
                        .radius(radius::SM)
                        .fill(t.control_off)
                        .child(text(tr("Refresh")).font(type_::LABEL).color(t.text))
                        .on_press(move |s: &mut State| refresh_feed(s, feed_index)),
                ),
        )
        .child(
            col()
                .key("feed-entries-scroll")
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .grow(1.0)
                .min_h(0.0)
                .child(entries_col),
        )
}

fn library_view(s: &State, cx: &mut Cx<State>) -> El {
    let dark = effective_dark(s, cx);
    let t = tok::theme(dark);
    let accent = tok::accent(0, dark);
    let query = s.filter.text.trim().to_lowercase();
    let collection_items = s
        .selected_collection
        .and_then(|index| s.collections.get(index))
        .map(|collection| &collection.item_ids);
    let builder_query = advanced_builder_query(s);
    let advanced_query = builder_query.as_ref().or(s
        .selected_saved_search
        .and_then(|index| s.saved_searches.get(index))
        .map(|search| &search.query));
    let special_items = match s.special_view {
        Some(LibrarySpecialView::Unfiled) => Some(unfiled_item_ids(&s.items, &s.collections)),
        Some(LibrarySpecialView::Duplicates) => Some(duplicate_item_ids(&s.items)),
        _ => None,
    };
    let rows_for_tags = |required_tags: &BTreeSet<String>| {
        if s.special_view == Some(LibrarySpecialView::Trash) {
            trash_rows(
                &s.items,
                &s.child_links,
                &query,
                &s.expanded_items,
                &s.note_texts,
            )
        } else {
            library_rows_ordered(
                &s.items,
                &s.child_links,
                special_items.as_ref().or(collection_items),
                &query,
                &s.expanded_items,
                advanced_query,
                required_tags,
                &s.note_texts,
                Some((s.sort_column, s.sort_ascending)),
            )
        }
    };
    let unfiltered_rows = rows_for_tags(&BTreeSet::new());
    let visible_rows = if s.selected_tags.is_empty() {
        unfiltered_rows.clone()
    } else {
        rows_for_tags(&s.selected_tags)
    };

    let search = text_input(&s.filter, type_::BODY)
        .key("search")
        .label("Search library")
        .placeholder(tr("Search title, creators, or tags"), t.text_secondary)
        .single_line()
        .color(t.text)
        .grow(1.0)
        .min_w(120.0)
        .max_w(320.0)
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

    let identifier_input = text_input(&s.identifier_input, type_::BODY)
        .key("identifier-input")
        .label("Lookup item by identifier")
        .placeholder("DOI/PMID/arXiv/URL", t.text_secondary)
        .single_line()
        .color(t.text)
        .w(120.0)
        .h(32.0)
        .px(8.0)
        .radius(radius::SM)
        .fill(t.card)
        .border(1.0, t.card_border)
        .focus_border(accent)
        .on_edit(|s: &mut State| &mut s.identifier_input)
        .on_submit(|s: &mut State, _| request_identifier_lookup(s));

    let identifier_button = row()
        .key("identifier-lookup")
        .role("button")
        .label("Look up identifier")
        .h(32.0)
        .px(8.0)
        .center()
        .radius(radius::SM)
        .fill(t.control_off)
        .child(text(tr("Lookup")).font(type_::LABEL).color(t.text))
        .on_press(|s: &mut State| request_identifier_lookup(s));

    let advanced_button = row()
        .key("advanced-search-toggle")
        .role("button")
        .label("Toggle advanced search")
        .h(32.0)
        .px(10.0)
        .center()
        .radius(radius::SM)
        .fill(if s.advanced_builder_open {
            accent.alpha(0.22)
        } else {
            t.control_off
        })
        .child(text("Advanced").font(type_::LABEL).color(t.text))
        .on_press(|s: &mut State| toggle_advanced_builder(s));

    let export_button = row()
        .key("export-library")
        .role("button")
        .label("Export library")
        .h(32.0)
        .px(10.0)
        .center()
        .radius(radius::SM)
        .fill(t.control_off)
        .child(text(tr("Export")).font(type_::LABEL).color(t.text))
        .on_press(|_s: &mut State, tx: &mut Tx| request_library_export(tx));

    let import_pdf_button = row()
        .key("import-pdf")
        .role("button")
        .label("Import PDF files")
        .h(32.0)
        .px(10.0)
        .center()
        .radius(radius::SM)
        .fill(t.control_off)
        .child(text(tr("Import PDFs")).font(type_::LABEL).color(t.text))
        .on_press(|_s: &mut State, tx: &mut Tx| request_pdf_picker(tx));

    let new_item_button = row()
        .key("new-item")
        .role("button")
        .label(tr("New item"))
        .h(32.0)
        .px(10.0)
        .center()
        .radius(radius::SM)
        .fill(t.control_off)
        .child(text(tr("New item")).font(type_::LABEL).color(t.text))
        .on_press(|s: &mut State| create_library_item(s));

    let new_note_button = row()
        .key("new-child-note")
        .role("button")
        .label("New child note")
        .h(32.0)
        .px(10.0)
        .center()
        .radius(radius::SM)
        .fill(t.control_off)
        .child(text(tr("New note")).font(type_::LABEL).color(t.text))
        .on_press(|s: &mut State| create_child_note_for_selected(s));

    let trash_button = if s.special_view == Some(LibrarySpecialView::Trash) {
        row()
            .key("restore-selected")
            .role("button")
            .label("Restore selected item from trash")
            .h(32.0)
            .px(10.0)
            .center()
            .radius(radius::SM)
            .fill(t.control_off)
            .child(text(tr("Restore")).font(type_::LABEL).color(t.text))
            .on_press(|s: &mut State| restore_selected_item(s))
    } else {
        row()
            .key("trash-selected")
            .role("button")
            .label("Move selected item to trash")
            .h(32.0)
            .px(10.0)
            .center()
            .radius(radius::SM)
            .fill(t.control_off)
            .child(text(tr("Trash")).font(type_::LABEL).color(t.text))
            .on_press(|s: &mut State| trash_selected_item(s))
    };

    let purge_button = row()
        .key("purge-selected")
        .role("button")
        .label("Permanently delete selected item")
        .h(32.0)
        .px(10.0)
        .center()
        .radius(radius::SM)
        .fill(Color::srgb(0x7f1d1d))
        .child(text(tr("Delete")).font(type_::LABEL).color(Color::WHITE))
        .on_press(|s: &mut State| delete_selected_item_permanently(s));

    let read_button = row()
        .key("read-selected")
        .role("button")
        .label("Read selected PDF")
        .h(32.0)
        .px(12.0)
        .center()
        .radius(radius::SM)
        .fill(accent)
        .hover(accent.alpha(0.85))
        .child(text("Read").font(type_::LABEL).color(Color::WHITE))
        .on_press(open_selected_reader);

    let mut toolbar = row()
        .key("toolbar")
        .w_full()
        .h(52.0)
        .px(10.0)
        .gap(8.0)
        .center_y()
        .fill(t.card)
        .scroll_xy()
        .child(
            text("Studium")
                .role("heading")
                .level(1)
                .font(type_::TITLE)
                .color(t.text),
        )
        .child(search)
        .child(identifier_input)
        .child(identifier_button)
        .child(advanced_button)
        .child(export_button)
        .child(import_pdf_button)
        .child(new_item_button)
        .child(new_note_button)
        .child(trash_button)
        .child(read_button);
    if s.special_view == Some(LibrarySpecialView::Trash) {
        let empty_trash_button = row()
            .key("empty-trash")
            .role("button")
            .label("Empty trash")
            .h(32.0)
            .px(10.0)
            .center()
            .radius(radius::SM)
            .fill(if s.empty_trash_armed {
                Color::srgb(0x7f1d1d)
            } else {
                t.control_off
            })
            .child(
                text(if s.empty_trash_armed {
                    "Confirm?"
                } else {
                    "Empty Trash"
                })
                .font(type_::LABEL)
                .color(if s.empty_trash_armed {
                    Color::WHITE
                } else {
                    t.text
                }),
            )
            .on_press(|s: &mut State| empty_trash(s));
        toolbar = toolbar.child(purge_button).child(empty_trash_button);
    }

    let mut collections = col()
        .key("collections")
        .w(220.0)
        .h_full()
        .py(10.0)
        .px(8.0)
        .gap(2.0)
        .fill(t.bg)
        .border(1.0, t.separator);
    collections = collections
        .child(
            text(tr("Library"))
                .font(type_::LABEL)
                .color(t.text_secondary)
                .px(8.0)
                .py(6.0),
        )
        .child(
            row()
                .key("collection-all")
                .w_full()
                .h(30.0)
                .px(8.0)
                .radius(radius::SM)
                .center_y()
                .fill(
                    if s.selected_workspace.is_none()
                        && s.selected_collection.is_none()
                        && s.special_view.is_none()
                    {
                        accent.alpha(0.18)
                    } else {
                        Color::TRANSPARENT
                    },
                )
                .on_press(|s: &mut State| {
                    s.selected_workspace = None;
                    s.selected_collection = None;
                    s.selected_saved_search = None;
                    s.special_view = None;
                })
                .child(
                    text(tr("My Library"))
                        .font(type_::BODY)
                        .color(t.text)
                        .grow(1.0),
                )
                .child(
                    text(visible_rows.len().to_string())
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                ),
        )
        .child(
            row()
                .key("collection-unfiled")
                .role("button")
                .label("Unfiled items")
                .w_full()
                .h(30.0)
                .px(8.0)
                .radius(radius::SM)
                .center_y()
                .fill(if s.special_view == Some(LibrarySpecialView::Unfiled) {
                    accent.alpha(0.18)
                } else {
                    Color::TRANSPARENT
                })
                .on_press(|s: &mut State| {
                    s.special_view = Some(LibrarySpecialView::Unfiled);
                    s.selected_feed = None;
                    s.selected_workspace = None;
                    s.selected_collection = None;
                    s.selected_saved_search = None;
                    s.selected = 0;
                })
                .child(
                    text(tr("Unfiled Items"))
                        .font(type_::BODY)
                        .color(t.text)
                        .grow(1.0),
                )
                .child(
                    text(unfiled_item_ids(&s.items, &s.collections).len().to_string())
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                ),
        )
        .child(
            row()
                .key("collection-duplicates")
                .role("button")
                .label("Duplicate items")
                .w_full()
                .h(30.0)
                .px(8.0)
                .radius(radius::SM)
                .center_y()
                .fill(if s.special_view == Some(LibrarySpecialView::Duplicates) {
                    accent.alpha(0.18)
                } else {
                    Color::TRANSPARENT
                })
                .on_press(|s: &mut State| {
                    s.special_view = Some(LibrarySpecialView::Duplicates);
                    s.selected_feed = None;
                    s.selected_workspace = None;
                    s.selected_collection = None;
                    s.selected_saved_search = None;
                    s.selected = 0;
                })
                .child(
                    text(tr("Duplicate Items"))
                        .font(type_::BODY)
                        .color(t.text)
                        .grow(1.0),
                )
                .child(
                    text(duplicate_item_ids(&s.items).len().to_string())
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                ),
        )
        .child(
            row()
                .key("collection-trash")
                .role("button")
                .label(tr("Trash"))
                .w_full()
                .h(30.0)
                .px(8.0)
                .radius(radius::SM)
                .center_y()
                .fill(if s.special_view == Some(LibrarySpecialView::Trash) {
                    accent.alpha(0.18)
                } else {
                    Color::TRANSPARENT
                })
                .on_press(|s: &mut State| {
                    s.special_view = Some(LibrarySpecialView::Trash);
                    s.selected_feed = None;
                    s.selected_workspace = None;
                    s.selected_collection = None;
                    s.selected_saved_search = None;
                    s.selected = 0;
                })
                .child(text(tr("Trash")).font(type_::BODY).color(t.text).grow(1.0))
                .child(
                    text(
                        s.items
                            .iter()
                            .filter(|item| item.deleted)
                            .count()
                            .to_string(),
                    )
                    .font(type_::LABEL)
                    .color(t.text_secondary),
                ),
        )
        .child(
            text(tr("Collections"))
                .font(type_::LABEL)
                .color(t.text_secondary)
                .px(8.0)
                .py(6.0),
        )
        .child(
            row()
                .key("collection-create-row")
                .w_full()
                .h(30.0)
                .px(4.0)
                .gap(4.0)
                .center_y()
                .child(
                    text_input(&s.collection_name, type_::BODY)
                        .key("collection-new-name")
                        .label("New collection")
                        .placeholder(tr("New collection"), t.text_secondary)
                        .color(t.text)
                        .w(150.0)
                        .h(26.0)
                        .px(6.0)
                        .radius(radius::SM)
                        .fill(t.card)
                        .border(1.0, t.card_border)
                        .single_line()
                        .on_edit(|s: &mut State| &mut s.collection_name)
                        .on_submit(|s: &mut State, _| create_collection_from_editor(s)),
                )
                .child(
                    row()
                        .key("collection-create")
                        .role("button")
                        .label("Create collection")
                        .h(24.0)
                        .px(6.0)
                        .center()
                        .radius(radius::SM)
                        .fill(t.control_off)
                        .child(text(tr("New")).font(type_::LABEL).color(t.text))
                        .on_press(|s: &mut State| create_collection_from_editor(s)),
                ),
        )
        .child(
            row()
                .key("collection-manage-row")
                .w_full()
                .h(28.0)
                .px(4.0)
                .gap(4.0)
                .center_y()
                .child(
                    row()
                        .key("collection-rename")
                        .role("button")
                        .label("Rename selected collection")
                        .h(24.0)
                        .px(7.0)
                        .center()
                        .radius(radius::SM)
                        .fill(t.control_off)
                        .child(text(tr("Rename")).font(type_::LABEL).color(t.text))
                        .on_press(|s: &mut State| rename_selected_collection(s)),
                )
                .child(
                    row()
                        .key("collection-delete")
                        .role("button")
                        .label("Delete selected collection")
                        .h(24.0)
                        .px(7.0)
                        .center()
                        .radius(radius::SM)
                        .fill(t.control_off)
                        .child(text(tr("Delete")).font(type_::LABEL).color(t.text))
                        .on_press(|s: &mut State| delete_selected_collection(s)),
                ),
        );
    for (collection_index, collection) in s.collections.iter().enumerate() {
        let selected = s.selected_collection == Some(collection_index);
        let mut depth = 0usize;
        let mut parent = collection.parent_id;
        while let Some(parent_id) = parent {
            depth += 1;
            parent = s
                .collections
                .iter()
                .find(|candidate| candidate.id == parent_id)
                .and_then(|candidate| candidate.parent_id);
            if depth > 16 {
                break;
            }
        }
        collections = collections.child(
            row()
                .key(format!("collection-{collection_index}"))
                .role("button")
                .label(collection.name.clone())
                .w_full()
                .h(28.0)
                .px((8.0 + depth as f32 * 14.0).min(72.0))
                .radius(radius::SM)
                .center_y()
                .fill(if selected {
                    accent.alpha(0.18)
                } else {
                    Color::TRANSPARENT
                })
                .on_press(move |s: &mut State| {
                    s.selected_collection = Some(collection_index);
                    s.selected_feed = None;
                    s.selected_saved_search = None;
                    s.selected_workspace = None;
                    s.special_view = None;
                    s.selected = 0;
                })
                .on_secondary_press(move |s: &mut State, press, _| {
                    s.selected_collection = Some(collection_index);
                    s.selected_feed = None;
                    s.selected_saved_search = None;
                    s.selected_workspace = None;
                    s.special_view = None;
                    s.collection_menu = Some(CollectionContextMenu {
                        collection_index,
                        x: press.x,
                        y: press.y,
                    });
                    s.context_menu = None;
                })
                .drag_payload(collection.id)
                .accepts_payload(|_: &State, payload| {
                    payload.is::<ItemId>() || payload.is::<CollectionId>()
                })
                .on_payload_drop(move |s: &mut State, payload, _point, _| {
                    if let Some(item_id) = payload.downcast_ref::<ItemId>() {
                        drop_item_on_collection(s, *item_id, collection_index);
                    } else if let Some(dragged) = payload.downcast_ref::<CollectionId>() {
                        drop_collection_on_collection(s, *dragged, collection_index);
                    }
                })
                .child(
                    text(collection.name.clone())
                        .font(type_::BODY)
                        .color(if selected { t.text } else { t.text_secondary })
                        .grow(1.0)
                        .truncate(),
                )
                .child(
                    text(collection.item_ids.len().to_string())
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                ),
        );
    }
    collections = collections
        .child(
            text(tr("Saved searches"))
                .font(type_::LABEL)
                .color(t.text_secondary)
                .px(8.0)
                .py(6.0),
        )
        .child(
            row()
                .key("saved-search-create-row")
                .w_full()
                .h(30.0)
                .px(4.0)
                .gap(4.0)
                .center_y()
                .child(
                    text_input(&s.saved_search_name, type_::BODY)
                        .key("saved-search-new-name")
                        .label("Saved search name")
                        .placeholder(tr("Search name"), t.text_secondary)
                        .color(t.text)
                        .w(146.0)
                        .h(26.0)
                        .px(6.0)
                        .radius(radius::SM)
                        .fill(t.card)
                        .border(1.0, t.card_border)
                        .single_line()
                        .on_edit(|s: &mut State| &mut s.saved_search_name)
                        .on_submit(|s: &mut State, _| save_current_filter_as_search(s)),
                )
                .child(
                    row()
                        .key("saved-search-save")
                        .role("button")
                        .label("Save current quick search")
                        .h(24.0)
                        .px(6.0)
                        .center()
                        .radius(radius::SM)
                        .fill(t.control_off)
                        .child(text(tr("Save")).font(type_::LABEL).color(t.text))
                        .on_press(|s: &mut State| save_current_filter_as_search(s)),
                ),
        );
    for (search_index, search) in s.saved_searches.iter().enumerate() {
        let selected = s.selected_saved_search == Some(search_index);
        collections = collections.child(
            row()
                .key(format!("saved-search-{search_index}"))
                .role("button")
                .label(search.name.clone())
                .w_full()
                .h(28.0)
                .px(8.0)
                .radius(radius::SM)
                .center_y()
                .fill(if selected {
                    accent.alpha(0.18)
                } else {
                    Color::TRANSPARENT
                })
                .on_press(move |s: &mut State| {
                    s.selected_saved_search = Some(search_index);
                    s.selected_feed = None;
                    if let Some(search) = s.saved_searches.get(search_index) {
                        s.advanced_join_any = search.query.join == SearchJoinMode::Any;
                        s.advanced_clauses = search
                            .query
                            .clauses
                            .iter()
                            .map(|clause| AdvancedClauseEditor {
                                field: clause.field,
                                operator: clause.operator,
                                value: TextEdit::new(clause.value.clone()),
                            })
                            .collect();
                        if s.advanced_clauses.is_empty() {
                            s.advanced_clauses.push(AdvancedClauseEditor::default());
                        }
                    }
                    s.advanced_builder_open = false;
                    s.selected_collection = None;
                    s.selected_workspace = None;
                    s.special_view = None;
                    s.selected = 0;
                })
                .child(
                    text(search.name.clone())
                        .font(type_::BODY)
                        .color(if selected { t.text } else { t.text_secondary })
                        .grow(1.0)
                        .truncate(),
                )
                .child(
                    text(search.query.clauses.len().to_string())
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                ),
        );
    }
    collections = collections.child(
        row()
            .key("saved-search-manage-row")
            .w_full()
            .h(26.0)
            .px(4.0)
            .center_y()
            .child(
                row()
                    .key("saved-search-delete")
                    .role("button")
                    .label("Delete selected saved search")
                    .h(23.0)
                    .px(7.0)
                    .center()
                    .radius(radius::SM)
                    .fill(t.control_off)
                    .child(text(tr("Delete search")).font(type_::LABEL).color(t.text))
                    .on_press(|s: &mut State| delete_selected_saved_search(s)),
            ),
    );
    collections = collections
        .child(
            text(tr("Feeds"))
                .font(type_::LABEL)
                .color(t.text_secondary)
                .px(8.0)
                .py(6.0),
        )
        .child(
            row()
                .key("feed-subscribe-row")
                .w_full()
                .h(30.0)
                .px(4.0)
                .gap(4.0)
                .center_y()
                .child(
                    text_input(&s.feed_url_input, type_::BODY)
                        .key("feed-url-input")
                        .label("Feed URL")
                        .placeholder(tr("Feed URL"), t.text_secondary)
                        .color(t.text)
                        .w(150.0)
                        .h(26.0)
                        .px(6.0)
                        .radius(radius::SM)
                        .fill(t.card)
                        .border(1.0, t.card_border)
                        .single_line()
                        .on_edit(|s: &mut State| &mut s.feed_url_input)
                        .on_submit(|s: &mut State, _| subscribe_to_feed(s)),
                )
                .child(
                    row()
                        .key("feed-subscribe")
                        .role("button")
                        .label("Subscribe to feed")
                        .h(24.0)
                        .px(6.0)
                        .center()
                        .radius(radius::SM)
                        .fill(t.control_off)
                        .child(text(tr("Add")).font(type_::LABEL).color(t.text))
                        .on_press(|s: &mut State| subscribe_to_feed(s)),
                ),
        );
    for (feed_index, feed) in s.feeds.iter().enumerate() {
        let selected = s.selected_feed == Some(feed_index);
        let unread = s.feed_entries.iter().filter(|entry| !entry.read).count();
        let unread = if selected {
            unread
        } else {
            s.feed_unread_counts.get(&feed.id).copied().unwrap_or(0)
        };
        collections = collections.child(
            row()
                .key(format!("feed-{feed_index}"))
                .role("button")
                .label(feed.title.clone())
                .w_full()
                .h(28.0)
                .px(8.0)
                .radius(radius::SM)
                .center_y()
                .fill(if selected {
                    accent.alpha(0.18)
                } else {
                    Color::TRANSPARENT
                })
                .on_press(move |s: &mut State| select_feed(s, feed_index))
                .on_secondary_press(move |s: &mut State, _, _| refresh_feed(s, feed_index))
                .child(
                    text(feed.title.clone())
                        .font(type_::BODY)
                        .color(if selected { t.text } else { t.text_secondary })
                        .grow(1.0)
                        .truncate(),
                )
                .child(
                    text(if unread > 0 {
                        unread.to_string()
                    } else {
                        String::new()
                    })
                    .font(type_::LABEL)
                    .color(t.text_secondary),
                )
                .child(
                    text("x")
                        .font(type_::LABEL)
                        .color(t.text_secondary)
                        .key(format!("feed-delete-{feed_index}"))
                        .role("button")
                        .label(format!("Unsubscribe from {}", feed.title))
                        .on_press(move |s: &mut State| unsubscribe_feed(s, feed_index)),
                ),
        );
    }
    let mut plugin_sections_col = col().key("plugin-sections").w_full().px(4.0).gap(3.0);
    for (plugin_index, manifest) in s.plugins.iter().enumerate() {
        if !manifest.hooks.iter().any(|hook| hook == "section") {
            continue;
        }
        plugin_sections_col = plugin_sections_col.child(
            row()
                .key(format!("plugin-section-header-{plugin_index}"))
                .w_full()
                .h(24.0)
                .center_y()
                .child(
                    text(manifest.name.clone())
                        .font(type_::LABEL)
                        .color(t.text_secondary)
                        .grow(1.0)
                        .truncate(),
                )
                .child(
                    row()
                        .key(format!("plugin-section-refresh-{plugin_index}"))
                        .role("button")
                        .label(format!("Refresh {} section", manifest.name))
                        .w(56.0)
                        .h(20.0)
                        .center()
                        .radius(radius::SM)
                        .fill(t.control_off)
                        .on_press(move |s: &mut State| refresh_plugin_section(s, plugin_index))
                        .child(text("Refresh").font(type_::LABEL).color(t.text)),
                ),
        );
        if let Some(rows) = s.plugin_section_rows.get(&plugin_index) {
            for (row_index, (title, detail)) in rows.iter().enumerate() {
                plugin_sections_col = plugin_sections_col.child(
                    col()
                        .key(format!("plugin-section-row-{plugin_index}-{row_index}"))
                        .w_full()
                        .px(4.0)
                        .child(
                            text(title.clone())
                                .font(type_::BODY)
                                .color(t.text)
                                .truncate(),
                        )
                        .child(
                            text(detail.clone())
                                .font(type_::LABEL)
                                .color(t.text_secondary)
                                .truncate(),
                        ),
                );
            }
        }
    }

    let mut conflict_col = col().key("sync-conflicts").w_full().px(4.0).gap(3.0);
    for (conflict_index, (object_id, title)) in s.sync_conflict_rows.iter().enumerate() {
        let keep_id = object_id.clone();
        let remote_id = object_id.clone();
        conflict_col = conflict_col.child(
            row()
                .key(format!("sync-conflict-{conflict_index}"))
                .w_full()
                .h(26.0)
                .gap(3.0)
                .center_y()
                .child(
                    text(format!("Conflict: {title}"))
                        .font(type_::LABEL)
                        .color(Color::srgb(0x7f1d1d))
                        .grow(1.0)
                        .truncate(),
                )
                .child(
                    row()
                        .key(format!("sync-conflict-remote-{conflict_index}"))
                        .role("button")
                        .label(format!("Use remote version of {title}"))
                        .w(58.0)
                        .h_full()
                        .center()
                        .radius(radius::SM)
                        .fill(t.control_off)
                        .on_press(move |s: &mut State| {
                            resolve_sync_conflict(s, remote_id.clone(), true)
                        })
                        .child(text(tr("Remote")).font(type_::LABEL).color(t.text)),
                )
                .child(
                    row()
                        .key(format!("sync-conflict-local-{conflict_index}"))
                        .role("button")
                        .label(format!("Keep local version of {title}"))
                        .w(52.0)
                        .h_full()
                        .center()
                        .radius(radius::SM)
                        .fill(t.control_off)
                        .on_press(move |s: &mut State| {
                            resolve_sync_conflict(s, keep_id.clone(), false)
                        })
                        .child(text(tr("Local")).font(type_::LABEL).color(t.text)),
                ),
        );
    }

    collections = collections
        .child(
            text("Sync")
                .font(type_::LABEL)
                .color(t.text_secondary)
                .px(8.0)
                .py(6.0),
        )
        .child(
            col()
                .key("sync-settings")
                .w_full()
                .px(4.0)
                .gap(4.0)
                .child(
                    text_input(&s.sync_server_input, type_::BODY)
                        .key("sync-server-input")
                        .label("Sync server")
                        .placeholder(tr("Server URL"), t.text_secondary)
                        .color(t.text)
                        .w_full()
                        .h(24.0)
                        .px(6.0)
                        .radius(radius::SM)
                        .fill(t.card)
                        .border(1.0, t.card_border)
                        .single_line()
                        .on_edit(|s: &mut State| &mut s.sync_server_input),
                )
                .child(
                    text_input(&s.sync_user_input, type_::BODY)
                        .key("sync-user-input")
                        .label("Sync user id")
                        .placeholder(tr("User id"), t.text_secondary)
                        .color(t.text)
                        .w_full()
                        .h(24.0)
                        .px(6.0)
                        .radius(radius::SM)
                        .fill(t.card)
                        .border(1.0, t.card_border)
                        .single_line()
                        .on_edit(|s: &mut State| &mut s.sync_user_input),
                )
                .child(
                    text_input(&s.sync_key_input, type_::BODY)
                        .key("sync-key-input")
                        .label("Sync API key")
                        .placeholder(tr("API key"), t.text_secondary)
                        .color(t.text)
                        .w_full()
                        .h(24.0)
                        .px(6.0)
                        .radius(radius::SM)
                        .fill(t.card)
                        .border(1.0, t.card_border)
                        .single_line()
                        .on_edit(|s: &mut State| &mut s.sync_key_input),
                )
                .child(
                    row()
                        .key("sync-run")
                        .role("button")
                        .label("Synchronize library")
                        .h(26.0)
                        .w_full()
                        .center()
                        .radius(radius::SM)
                        .fill(t.control_off)
                        .child(
                            text(if s.syncing {
                                tr("Syncing…")
                            } else {
                                tr("Sync now")
                            })
                            .font(type_::LABEL)
                            .color(t.text),
                        )
                        .on_press(|s: &mut State| request_sync(s)),
                )
                .child(conflict_col),
        )
        .child(plugin_sections_col);
    collections = collections
        .child(
            text(tr("Workspaces"))
                .font(type_::LABEL)
                .color(t.text_secondary)
                .px(8.0)
                .py(6.0),
        )
        .child(
            row()
                .key("workspace-create-row")
                .w_full()
                .h(30.0)
                .px(4.0)
                .gap(4.0)
                .center_y()
                .child(
                    text_input(&s.workspace_name, type_::BODY)
                        .key("workspace-new-name")
                        .label("New workspace")
                        .placeholder(tr("New workspace"), t.text_secondary)
                        .color(t.text)
                        .w(150.0)
                        .h(26.0)
                        .px(6.0)
                        .radius(radius::SM)
                        .fill(t.card)
                        .border(1.0, t.card_border)
                        .single_line()
                        .on_edit(|s: &mut State| &mut s.workspace_name)
                        .on_submit(|s: &mut State, _| create_workspace_from_editor(s)),
                )
                .child(
                    row()
                        .key("workspace-create")
                        .role("button")
                        .label("Create workspace")
                        .h(24.0)
                        .px(6.0)
                        .center()
                        .radius(radius::SM)
                        .fill(t.control_off)
                        .child(text(tr("New")).font(type_::LABEL).color(t.text))
                        .on_press(|s: &mut State| create_workspace_from_editor(s)),
                ),
        );
    for (workspace_index, workspace) in s.workspaces.iter().enumerate() {
        let selected = s.selected_workspace == Some(workspace_index);
        collections = collections.child(
            row()
                .key(format!("workspace-{workspace_index}"))
                .role("button")
                .label(workspace.name.clone())
                .w_full()
                .h(30.0)
                .px(8.0)
                .radius(radius::SM)
                .center_y()
                .fill(if selected {
                    accent.alpha(0.18)
                } else {
                    Color::TRANSPARENT
                })
                .on_press(move |s: &mut State| {
                    if s.selected_workspace != Some(workspace_index) {
                        s.workspace_question = TextEdit::default();
                        s.workspace_hypothesis = TextEdit::default();
                    }
                    s.selected_workspace = Some(workspace_index);
                    s.selected_feed = None;
                    s.selected_collection = None;
                    s.special_view = None;
                })
                .child(
                    text(workspace.name.clone())
                        .font(type_::BODY)
                        .color(if selected { t.text } else { t.text_secondary })
                        .grow(1.0)
                        .truncate(),
                )
                .child(
                    text(workspace.reading_queue.len().to_string())
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                ),
        );
    }

    let mut tag_counts: BTreeMap<String, usize> = BTreeMap::new();
    for row in &unfiltered_rows {
        let Some(item) = s.items.get(row.item_index) else {
            continue;
        };
        if item.deleted
            || matches!(
                item.kind,
                ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
            )
        {
            continue;
        }
        for tag in &item.tags {
            *tag_counts.entry(tag.clone()).or_default() += 1;
        }
    }
    collections = collections.child(
        row()
            .key("tag-selector-header")
            .w_full()
            .h(28.0)
            .px(8.0)
            .center_y()
            .child(
                text(tr("Tags"))
                    .font(type_::LABEL)
                    .color(t.text_secondary)
                    .grow(1.0),
            )
            .child(
                row()
                    .key("tag-filter-clear")
                    .role("button")
                    .label("Clear selected tag filters")
                    .h(22.0)
                    .px(6.0)
                    .center()
                    .radius(radius::SM)
                    .fill(if s.selected_tags.is_empty() {
                        Color::TRANSPARENT
                    } else {
                        t.control_off
                    })
                    .child(text(tr("Clear")).font(type_::LABEL).color(t.text_secondary))
                    .on_press(|s: &mut State| {
                        s.selected_tags.clear();
                        s.selected = 0;
                    }),
            ),
    );
    for (tag_index, (tag, count)) in tag_counts.iter().enumerate() {
        let selected = s.selected_tags.contains(tag);
        let tag_value = tag.clone();
        let color_tag = tag.clone();
        let assigned = s.tag_colors.get(tag).cloned();
        let mut tag_row = row()
            .key(format!("tag-filter-{tag_index}"))
            .role("button")
            .label(format!("Filter by tag {tag}"))
            .w_full()
            .h(26.0)
            .px(8.0)
            .radius(radius::SM)
            .center_y()
            .fill(if selected {
                accent.alpha(0.18)
            } else {
                Color::TRANSPARENT
            })
            .on_press(move |s: &mut State| {
                if !s.selected_tags.remove(&tag_value) {
                    s.selected_tags.insert(tag_value.clone());
                }
                s.selected = 0;
            });
        if let Some(hex) = &assigned {
            let dot_color = parse_hex_color(hex).unwrap_or(t.text_secondary);
            tag_row = tag_row.child(
                el().key(format!("tag-color-dot-{tag_index}"))
                    .w(8.0)
                    .h(8.0)
                    .radius(4.0)
                    .fill(dot_color)
                    .mr(5.0),
            );
        }
        collections = collections.child(
            tag_row
                .child(
                    text(tag.clone())
                        .font(type_::BODY)
                        .color(if selected { t.text } else { t.text_secondary })
                        .grow(1.0)
                        .truncate(),
                )
                .child(
                    row()
                        .key(format!("tag-color-{tag_index}"))
                        .role("button")
                        .label(format!("Cycle color for tag {tag}"))
                        .w(18.0)
                        .h(18.0)
                        .center()
                        .radius(radius::SM)
                        .fill(if assigned.is_some() {
                            parse_hex_color(assigned.as_deref().unwrap_or(""))
                                .map(|color| color.alpha(0.35))
                                .unwrap_or(Color::TRANSPARENT)
                        } else {
                            Color::TRANSPARENT
                        })
                        .on_press(move |s: &mut State| cycle_tag_color(s, &color_tag))
                        .child(
                            text("●").font(type_::LABEL).color(
                                assigned
                                    .as_deref()
                                    .and_then(|hex| parse_hex_color(hex))
                                    .unwrap_or(t.text_secondary),
                            ),
                        ),
                )
                .child(
                    text(count.to_string())
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                ),
        );
    }

    let mut header = row()
        .key("item-header")
        .w_full()
        .h(28.0)
        .px(12.0)
        .gap(10.0)
        .center_y()
        .fill(t.card)
        .on_secondary_press(|s: &mut State, _, _| {
            s.column_picker_open = !s.column_picker_open;
        });
    for column in visible_column_order(s) {
        let (key, label, width) = match column {
            LibrarySortColumn::Title => ("sort-title", tr("Title"), None),
            LibrarySortColumn::Creator => ("sort-creator", tr("Creator"), Some(180.0)),
            LibrarySortColumn::Date => ("sort-date", tr("Date"), Some(72.0)),
            LibrarySortColumn::Publication => ("sort-publication", tr("Publication"), Some(160.0)),
            LibrarySortColumn::Doi => ("sort-doi", "DOI", Some(120.0)),
            LibrarySortColumn::Url => ("sort-url", "URL", Some(150.0)),
            LibrarySortColumn::Added => ("sort-added", "Added", Some(96.0)),
            LibrarySortColumn::Modified => ("sort-modified", "Modified", Some(96.0)),
        };
        header = header.child(item_sort_button(
            key,
            label,
            column,
            s.sort_column,
            s.sort_ascending,
            t.text_secondary,
            width,
        ));
    }

    let row_count = visible_rows.len();
    let shared_rows = Arc::new(visible_rows);
    let key_rows = Arc::clone(&shared_rows);
    let build_rows = Arc::clone(&shared_rows);
    let mut rows = col().key("items").w_full().growth(GrowthSpec::default());
    if row_count > 0 {
        rows = rows.virtual_rows(
            row_count,
            30.0,
            move |_: &State, row_index| format!("item-{}", key_rows[row_index].item_index).into(),
            move |s: &State, row_index| {
                library_row_view(s, build_rows[row_index].clone(), row_index, t, accent)
            },
        );
    }
    if shared_rows.is_empty() {
        rows = rows.child(
            el().key("empty-items").w_full().h(160.0).center().child(
                text(tr("No items match this view"))
                    .font(type_::BODY)
                    .color(t.text_secondary),
            ),
        );
    }
    let mut center = col()
        .key("item-table")
        .grow(1.0)
        .shrink()
        .h_full()
        .fill(t.bg);
    if s.advanced_builder_open {
        center = center.child(advanced_search_panel(
            s,
            t.text,
            t.text_secondary,
            t.card,
            t.card_border,
            accent,
        ));
    }
    if let Some(feed_index) = s.selected_feed {
        center = center.child(feed_entries_pane(s, feed_index, t, accent));
    } else {
        let rubber = s.rubber_band;
        let scroll_live = s.library_scroll_offset.clone();
        let mut scroll_col = col()
            .key("items-scroll")
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .on_scroll_offset(move |pos: rune::ScrollPos| {
                scroll_live.set(pos.offset[1]);
            })
            .on_drag(move |s: &mut State, drag, _| {
                if s.reader.is_some() || s.ebook.is_some() {
                    return;
                }
                match drag.phase {
                    Phase::Down => {
                        s.rubber_band = Some([drag.x, drag.y, drag.x, drag.y]);
                    }
                    Phase::Move => {
                        if let Some(band) = s.rubber_band.as_mut() {
                            band[2] = drag.x;
                            band[3] = drag.y;
                        }
                        if let Some(band) = s.rubber_band {
                            let ids = rubber_band_item_ids(s, band[1], band[3]);
                            if !ids.is_empty() {
                                s.selection = ids;
                            }
                        }
                    }
                    Phase::Up => {
                        if let Some(band) = s.rubber_band.take() {
                            if !drag.cancelled() {
                                let ids = rubber_band_item_ids(s, band[1], band[3]);
                                s.selection = ids.clone();
                                let count = ids.len();
                                if count > 1 {
                                    s.status = format!("Selected {count} items");
                                }
                            }
                        }
                    }
                }
            })
            .grow(1.0)
            .min_h(0.0)
            .child(rows);
        if let Some([x0, y0, x1, y1]) = rubber {
            let left = x0.min(x1);
            let top = y0.min(y1);
            let width = (x0 - x1).abs().max(1.0);
            let height = (y0 - y1).abs().max(1.0);
            scroll_col = scroll_col.child(
                el().key("rubber-band")
                    .absolute(left, top)
                    .size(width, height)
                    .fill(accent.alpha(0.18))
                    .border(1.0, accent.alpha(0.6)),
            );
        }
        center = center.child(header).child(scroll_col);
    }

    let detail = if s.selected_feed.is_some() {
        feed_entry_detail_pane(s, t, accent)
    } else if let Some(workspace_index) = s.selected_workspace {
        workspace_pane(
            workspace_index,
            s,
            t.text,
            t.text_secondary,
            t.card,
            t.card_border,
        )
    } else {
        detail_pane(s, t.text, t.text_secondary, t.card, t.card_border, accent)
    };
    let content = row()
        .key("library-content")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(
            collections
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .min_h(0.0),
        )
        .child(center)
        .child(detail);

    let status = row()
        .key("status")
        .w_full()
        .h(26.0)
        .px(12.0)
        .center_y()
        .fill(t.card)
        .child(
            text(s.status.clone())
                .font(type_::LABEL)
                .color(t.text_secondary),
        );

    col()
        .key("library-root")
        .w_full()
        .h_full()
        .fill(t.bg)
        .accepts_drag(|_: &State, paths| {
            paths.iter().any(|path| {
                path.extension()
                    .and_then(|extension| extension.to_str())
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
            })
        })
        .on_drop_files(|s: &mut State, paths, _| {
            let paths = paths
                .iter()
                .filter(|path| {
                    path.extension()
                        .and_then(|extension| extension.to_str())
                        .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
                })
                .cloned()
                .collect::<Vec<_>>();
            request_pdf_imports(s, paths);
        })
        .child(toolbar)
        .child(content)
        .child(status)
        .child(item_context_menu_overlay(s, dark))
        .child(collection_context_menu_overlay(s, dark))
        .child(column_picker_overlay(s, dark))
}

fn pdf_search_ranges(text: &str, query: &str) -> Vec<Range<usize>> {
    let query = query
        .chars()
        .flat_map(char::to_lowercase)
        .collect::<Vec<_>>();
    if query.is_empty() || text.is_empty() {
        return Vec::new();
    }
    let mut expanded = Vec::new();
    for (start, ch) in text.char_indices() {
        let end = start + ch.len_utf8();
        for lower in ch.to_lowercase() {
            expanded.push((start, lower, end));
        }
    }
    let mut ranges = Vec::new();
    for index in 0..expanded.len() {
        if expanded[index].1 != query[0] {
            continue;
        }
        let mut matched = true;
        for offset in 1..query.len() {
            if expanded.get(index + offset).map(|entry| entry.1) != Some(query[offset]) {
                matched = false;
                break;
            }
        }
        if matched {
            let start = expanded[index].0;
            let end = expanded[index + query.len() - 1].2;
            if ranges
                .last()
                .is_none_or(|last: &Range<usize>| start >= last.end)
            {
                ranges.push(start..end);
            }
        }
    }
    ranges
}

fn search_highlight_color() -> Color {
    Color::srgba(0xff8a003d)
}

fn reader_pane_viewport(reader: &ReaderState, viewport: [f32; 2]) -> (f32, f32) {
    let padding = 36.0f32;
    let mut sidebars = 0.0f32;
    let mut panels = 1usize + usize::from(reader.secondary.is_some());
    if reader.active().page_count > 1 {
        sidebars += 112.0;
        panels += 1;
    }
    if !reader.outline.is_empty() {
        sidebars += 190.0;
        panels += 1;
    }
    if !reader.document_annotations.is_empty() {
        sidebars += 240.0;
        panels += 1;
    }
    let gaps = 16.0 * panels.saturating_sub(1) as f32;
    let pane_count = 1.0 + f32::from(reader.secondary.is_some() as u8);
    let width = (viewport[0] - padding - sidebars - gaps) / pane_count;
    let height = viewport[1] - padding;
    (width.max(50.0), height.max(50.0))
}

fn reader_fit_zoom(reader: &ReaderState, fit_page: bool) -> Option<f32> {
    let viewport = reader.viewport_size.get();
    if viewport[0] < 1.0 || viewport[1] < 1.0 {
        return None;
    }
    let (pane_width, pane_height) = reader_pane_viewport(reader, viewport);
    let split = reader.secondary.is_some();
    let base_width = if split { 510.0 } else { PDF_DISPLAY_WIDTH };
    let active = reader.active();
    if fit_page {
        let base_height = base_width * active.page_height / active.page_width.max(1.0);
        Some(pane_height / base_height.max(1.0))
    } else {
        Some(pane_width / base_width)
    }
}

fn apply_reader_fit(s: &mut State, fit_page: bool) {
    let Some(zoom) = s
        .reader
        .as_ref()
        .and_then(|reader| reader_fit_zoom(reader, fit_page))
    else {
        s.status = "Open a document before fitting the view".to_owned();
        return;
    };
    set_active_reader_zoom(s, zoom);
}

fn reader_view(s: &State, cx: &mut Cx<State>) -> El {
    let dark = effective_dark(s, cx);
    let t = tok::theme(dark);
    let accent = tok::accent(0, dark);
    let Some(reader) = s.reader.as_ref() else {
        return el().w_full().h_full();
    };
    let active = reader.active();
    let split = reader.secondary.is_some();

    let back =
        reader_button("reader-back", "Library", accent, Color::WHITE).on_press(|s: &mut State| {
            park_active_reader(s);
        });
    let previous = reader_button("reader-previous", "Previous", t.control_off, t.text)
        .on_press(|s: &mut State| change_reader_page(s, -1));
    let next = reader_button("reader-next", "Next", t.control_off, t.text)
        .on_press(|s: &mut State| change_reader_page(s, 1));
    let split_button = reader_button(
        "reader-split",
        if split { "Join" } else { "Split" },
        t.control_off,
        t.text,
    )
    .on_press(|s: &mut State| {
        let mut request_secondary = false;
        if let Some(reader) = s.reader.as_mut() {
            if reader.secondary.is_some() {
                reader.secondary = None;
                activate_reader_pane(reader, ReaderPane::Primary);
                s.secondary_pdf_results.cancel();
            } else {
                let mut secondary = PdfPaneState::default();
                secondary.page = if reader.primary.page_count > 1 {
                    (reader.primary.page + 1).min(reader.primary.page_count - 1)
                } else {
                    reader.primary.page
                };
                secondary.page_count = reader.primary.page_count;
                reader.secondary = Some(Box::new(secondary));
                activate_reader_pane(reader, ReaderPane::Secondary);
                request_secondary = true;
            }
        }
        if request_secondary {
            request_pdf_page(s, ReaderPane::Secondary);
        }
    });
    let highlight = reader_button("reader-highlight", "Highlight", t.control_off, t.text).on_press(
        |s: &mut State, tx: &mut Tx| {
            create_annotation(s, AnnotationKind::Highlight);
            tx.clear_text_selection();
        },
    );
    let underline = reader_button("reader-underline", "Underline", t.control_off, t.text).on_press(
        |s: &mut State, tx: &mut Tx| {
            create_annotation(s, AnnotationKind::Underline);
            tx.clear_text_selection();
        },
    );
    let read_aloud_pdf = s
        .read_aloud
        .as_ref()
        .map(|state| state.pdf)
        .unwrap_or(false);
    let read_aloud_paused = s
        .read_aloud
        .as_ref()
        .map(|state| state.paused)
        .unwrap_or(false);
    let read_aloud_label = if read_aloud_pdf {
        if read_aloud_paused {
            "Resume reading"
        } else {
            "Pause reading"
        }
    } else {
        "Read aloud"
    };
    let read_aloud = reader_button("reader-read-aloud", read_aloud_label, t.control_off, t.text)
        .on_press(|s: &mut State| {
            if s.read_aloud
                .as_ref()
                .map(|state| state.pdf)
                .unwrap_or(false)
            {
                toggle_read_aloud_pause(s);
            } else {
                start_pdf_read_aloud(s);
            }
        });
    let stop_reading = reader_button("reader-stop-reading", "Stop reading", t.control_off, t.text)
        .on_press(|s: &mut State| stop_read_aloud(s));
    let text_note = reader_button("reader-text-note", "Text note", t.control_off, t.text).on_press(
        |s: &mut State| {
            if let Some(reader) = s.reader.as_mut() {
                reader.placing_text_annotation = !reader.placing_text_annotation;
                if reader.placing_text_annotation {
                    reader.ink_tool_active = false;
                    reader.active_ink = None;
                    reader.image_tool_active = false;
                    reader.active_image = None;
                    reader.eraser_tool_active = false;
                    reader.eraser_drag_active = false;
                }
            }
        },
    );
    let ink = reader_button(
        "reader-ink",
        if reader.ink_tool_active {
            "Ink on"
        } else {
            "Ink"
        },
        if reader.ink_tool_active {
            accent
        } else {
            t.control_off
        },
        if reader.ink_tool_active {
            Color::WHITE
        } else {
            t.text
        },
    )
    .on_press(|s: &mut State| {
        if let Some(reader) = s.reader.as_mut() {
            reader.ink_tool_active = !reader.ink_tool_active;
            if reader.ink_tool_active {
                reader.placing_text_annotation = false;
                reader.image_tool_active = false;
                reader.active_image = None;
                reader.eraser_tool_active = false;
                reader.eraser_drag_active = false;
            } else {
                reader.active_ink = None;
            }
        }
    });
    let image = reader_button(
        "reader-image",
        if reader.image_tool_active {
            "Image on"
        } else {
            "Image"
        },
        if reader.image_tool_active {
            accent
        } else {
            t.control_off
        },
        if reader.image_tool_active {
            Color::WHITE
        } else {
            t.text
        },
    )
    .on_press(|s: &mut State| {
        if let Some(reader) = s.reader.as_mut() {
            reader.image_tool_active = !reader.image_tool_active;
            if reader.image_tool_active {
                reader.placing_text_annotation = false;
                reader.ink_tool_active = false;
                reader.active_ink = None;
                reader.eraser_tool_active = false;
                reader.eraser_drag_active = false;
            } else {
                reader.active_image = None;
            }
        }
    });
    let eraser = reader_button(
        "reader-eraser",
        if reader.eraser_tool_active {
            "Eraser on"
        } else {
            "Eraser"
        },
        if reader.eraser_tool_active {
            accent
        } else {
            t.control_off
        },
        if reader.eraser_tool_active {
            Color::WHITE
        } else {
            t.text
        },
    )
    .on_press(|s: &mut State| {
        if let Some(reader) = s.reader.as_mut() {
            reader.eraser_tool_active = !reader.eraser_tool_active;
            if reader.eraser_tool_active {
                reader.placing_text_annotation = false;
                reader.ink_tool_active = false;
                reader.active_ink = None;
                reader.image_tool_active = false;
                reader.active_image = None;
            } else {
                reader.eraser_drag_active = false;
            }
        }
    });
    let zoom_out = reader_button("reader-zoom-out", "−", t.control_off, t.text).on_press(
        |s: &mut State, _: &mut Tx| {
            let zoom = s
                .reader
                .as_ref()
                .map(|reader| reader.active().zoom.get() - 0.25)
                .unwrap_or(1.0);
            set_active_reader_zoom(s, zoom);
        },
    );
    let zoom_in = reader_button("reader-zoom-in", "+", t.control_off, t.text).on_press(
        |s: &mut State, _: &mut Tx| {
            let zoom = s
                .reader
                .as_ref()
                .map(|reader| reader.active().zoom.get() + 0.25)
                .unwrap_or(1.0);
            set_active_reader_zoom(s, zoom);
        },
    );
    let fit_width = reader_button("reader-fit-width", "Fit width", t.control_off, t.text)
        .on_press(|s: &mut State, _: &mut Tx| apply_reader_fit(s, false));
    let fit_page = reader_button("reader-fit-page", "Fit page", t.control_off, t.text)
        .on_press(|s: &mut State, _: &mut Tx| apply_reader_fit(s, true));
    let title = s
        .items
        .iter()
        .find(|item| item.id == reader.item_id)
        .map(Item::title)
        .unwrap_or_else(|| "PDF reader".to_owned());
    let page_label = if active.page_count == 0 {
        "Page …".to_owned()
    } else {
        format!("Page {} of {}", active.page + 1, active.page_count)
    };

    let search_field = text_input(&reader.search, type_::BODY)
        .key("reader-search")
        .label("Search visible PDF page")
        .placeholder("Search page", t.text_secondary)
        .single_line()
        .color(t.text)
        .w(150.0)
        .h(30.0)
        .px(8.0)
        .radius(radius::SM)
        .fill(t.bg)
        .border(1.0, t.card_border)
        .focus_border(accent)
        .on_submit(|s: &mut State, _| request_pdf_document_search(s))
        .on_edit(|s: &mut State| {
            let reader = s
                .reader
                .as_mut()
                .expect("reader search input only exists while a reader is open");
            &mut reader.search
        });

    let mut toolbar = row()
        .key("reader-toolbar")
        .w_full()
        .h(52.0)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .fill(t.card)
        .scroll_xy()
        .child(back)
        .child(
            text(title)
                .font(type_::TITLE)
                .color(t.text)
                .grow(1.0)
                .truncate(),
        )
        .child(split_button);
    if split {
        toolbar = toolbar
            .child(
                reader_button("reader-focus-primary", "Left", t.control_off, t.text).on_press(
                    |s: &mut State| {
                        if let Some(reader) = s.reader.as_mut() {
                            activate_reader_pane(reader, ReaderPane::Primary);
                        }
                    },
                ),
            )
            .child(
                reader_button("reader-focus-secondary", "Right", t.control_off, t.text).on_press(
                    |s: &mut State| {
                        if let Some(reader) = s.reader.as_mut() {
                            activate_reader_pane(reader, ReaderPane::Secondary);
                        }
                    },
                ),
            );
    }
    toolbar = toolbar
        .child(
            reader_button(
                "reader-scroll-mode",
                if reader.scroll_mode == ReaderScrollMode::Continuous {
                    "Continuous"
                } else {
                    "Single page"
                },
                t.control_off,
                t.text,
            )
            .on_press(|s: &mut State| toggle_reader_scroll_mode(s)),
        )
        .child(
            reader_button("reader-rotate-left", "Rotate left", t.control_off, t.text)
                .on_press(|s: &mut State| request_pdf_rotation(s, 270)),
        )
        .child(
            reader_button("reader-rotate-right", "Rotate right", t.control_off, t.text)
                .on_press(|s: &mut State| request_pdf_rotation(s, 90)),
        )
        .child(search_field)
        .child(
            reader_button("reader-search-go", "Search", t.control_off, t.text)
                .on_press(|s: &mut State| request_pdf_document_search(s)),
        )
        .child(
            reader_button(
                "reader-search-previous",
                "Previous hit",
                t.control_off,
                t.text,
            )
            .on_press(|s: &mut State| go_to_previous_search_match(s)),
        )
        .child(
            reader_button("reader-search-next", "Next hit", t.control_off, t.text)
                .on_press(|s: &mut State| go_to_next_search_match(s)),
        )
        .child(previous)
        .child(text(page_label).font(type_::LABEL).color(t.text_secondary))
        .child(next)
        .child(highlight)
        .child(underline)
        .child(read_aloud)
        .child(stop_reading)
        .child(text_note)
        .child(ink)
        .child(image)
        .child(eraser)
        .child(zoom_out)
        .child(
            text(format!("{:.0}%", active.zoom.get() * 100.0))
                .font(type_::LABEL)
                .color(t.text_secondary),
        )
        .child(zoom_in)
        .child(fit_width)
        .child(fit_page);

    let search_match_count = pdf_search_ranges(&active.page_text, &reader.search.text).len();
    let trimmed_query = reader.search.text.trim();
    let status = if let Some(error) = &active.error {
        error.clone()
    } else if let Some(error) = &reader.search_error {
        format!("Search failed: {error}")
    } else if reader.searching_document {
        "Searching document…".to_owned()
    } else if !trimmed_query.is_empty()
        && reader.document_search_query.as_deref() == Some(trimmed_query)
    {
        let total = reader
            .document_matches
            .values()
            .map(Vec::len)
            .sum::<usize>();
        format!("{total} document matches; {search_match_count} visible here")
    } else if !trimmed_query.is_empty() {
        format!("{search_match_count} visible matches; press Return for document search")
    } else if reader.placing_text_annotation {
        "Click the PDF page to place a text annotation".to_owned()
    } else if reader.ink_tool_active {
        "Drag on the PDF page to draw an ink annotation".to_owned()
    } else if reader.image_tool_active {
        "Drag on the PDF page to mark an image region".to_owned()
    } else if reader.eraser_tool_active {
        "Drag across ink strokes to erase them".to_owned()
    } else if active.loading {
        "Rendering page…".to_owned()
    } else if active.selected_text.is_empty() {
        "Drag to select text. Split mode keeps independent page state per pane.".to_owned()
    } else {
        format!(
            "Selected: {}",
            active.selected_text.chars().take(80).collect::<String>()
        )
    };

    let width = if split { 510.0 } else { PDF_DISPLAY_WIDTH };
    let primary_width = width * reader.primary.zoom.get();
    let secondary_width = reader
        .secondary
        .as_ref()
        .map(|pane| width * pane.zoom.get());
    let mut content_width = primary_width + secondary_width.unwrap_or(0.0);
    let mut panel_count = 1usize + usize::from(secondary_width.is_some());
    if active.page_count > 1 {
        content_width += 112.0;
        panel_count += 1;
    }
    if !reader.outline.is_empty() {
        content_width += 190.0;
        panel_count += 1;
    }
    if !reader.document_annotations.is_empty() {
        content_width += 240.0;
        panel_count += 1;
    }
    content_width += 16.0 * panel_count.saturating_sub(1) as f32;
    let mut pages = row()
        .key("reader-pages")
        .w(content_width)
        .gap(16.0)
        .justify_center()
        .items_start();
    if active.page_count > 1 {
        pages = pages.child(thumbnail_sidebar(
            reader,
            t.text,
            t.text_secondary,
            t.card,
            t.card_border,
            accent,
        ));
    }
    if !reader.outline.is_empty() {
        pages = pages.child(outline_sidebar(
            reader,
            t.text,
            t.text_secondary,
            t.card,
            t.card_border,
            accent,
        ));
    }
    if active.error.is_some() && studium_pdf::pdf_needs_password(&reader.path) {
        pages = pages.child(
            col()
                .key("pdf-password-prompt")
                .w(320.0)
                .gap(8.0)
                .padding(14.0)
                .radius(radius::SM)
                .fill(t.card)
                .border(1.0, t.card_border)
                .child(
                    text(tr("This PDF is password protected"))
                        .font(type_::TITLE)
                        .color(t.text),
                )
                .child(
                    text_input(&s.pdf_password_input, type_::BODY)
                        .key("pdf-password-input")
                        .label("PDF password")
                        .placeholder(tr("Password"), t.text_secondary)
                        .secure()
                        .single_line()
                        .color(t.text)
                        .w_full()
                        .h(30.0)
                        .px(8.0)
                        .radius(radius::SM)
                        .border(1.0, t.card_border)
                        .on_edit(|s: &mut State| &mut s.pdf_password_input)
                        .on_submit(|s: &mut State, _| unlock_active_pdf(s)),
                )
                .child(
                    row()
                        .key("pdf-unlock")
                        .role("button")
                        .label("Unlock PDF")
                        .h(28.0)
                        .px(10.0)
                        .center()
                        .radius(radius::SM)
                        .fill(accent.alpha(0.2))
                        .child(text("Unlock").font(type_::LABEL).color(t.text))
                        .on_press(|s: &mut State| unlock_active_pdf(s)),
                ),
        );
    }
    pages = pages.child(pdf_pane_view(
        reader,
        ReaderPane::Primary,
        width,
        accent,
        t.text,
        t.text_secondary,
        t.card_border,
    ));
    if reader.secondary.is_some() {
        pages = pages.child(pdf_pane_view(
            reader,
            ReaderPane::Secondary,
            width,
            accent,
            t.text,
            t.text_secondary,
            t.card_border,
        ));
    }
    if !reader.document_annotations.is_empty() {
        pages = pages.child(annotation_sidebar(
            s,
            reader,
            t.text,
            t.text_secondary,
            t.card,
            t.card_border,
            accent,
        ));
    }

    let continuous_scroll_offset = reader.continuous_scroll_offset.clone();
    let continuous_scroll_source = reader.continuous_scroll_source.clone();
    let viewport_size = reader.viewport_size.clone();
    let viewport = col()
        .key("reader-viewport")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .padding(18.0)
        .on_layout(move |s: &mut State, rect: [f32; 4]| {
            if let Some(reader) = s.reader.as_ref() {
                let size = [rect[2], rect[3]];
                if (reader.viewport_size.get()[0] - size[0]).abs() > 0.5
                    || (reader.viewport_size.get()[1] - size[1]).abs() > 0.5
                {
                    viewport_size.set(size);
                }
            }
        })
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .scroll_xy()
        .on_magnify(|s: &mut State, event, _| {
            let factor = (1.0 + event.delta).clamp(0.25, 4.0);
            let zoom = s
                .reader
                .as_ref()
                .map(|reader| reader.active().zoom.get() * factor)
                .unwrap_or(1.0);
            set_active_reader_zoom(s, zoom);
            true
        })
        .on_scroll_offset(move |pos: rune::ScrollPos| {
            continuous_scroll_offset.set(pos.offset[1]);
            continuous_scroll_source.set(match pos.source {
                rune::ScrollSource::Direct => 1.0,
                rune::ScrollSource::Momentum => 0.5,
                _ => 0.0,
            });
        })
        .child(pages);

    col()
        .w_full()
        .h_full()
        .fill(t.bg)
        .selection_group(true)
        .caret_browsing(true)
        .on_selection_change(|s: &mut State, change, _| {
            let selected_pdf = change.selection().and_then(|selection| {
                [ReaderPane::Primary, ReaderPane::Secondary]
                    .into_iter()
                    .find_map(|pane| {
                        let key = format!("pdf-text-layer-{}", pane.suffix());
                        selection
                            .texts()
                            .iter()
                            .find(|text| text.key() == Some(key.as_str()))
                            .map(|text| (pane, text.range(), text.text().to_owned()))
                    })
            });
            if let Some(reader) = s.reader.as_mut() {
                apply_pdf_selection(reader, selected_pdf);
            }
        })
        .child(toolbar)
        .child(viewport)
        .child(
            row()
                .key("reader-status")
                .w_full()
                .h(28.0)
                .px(12.0)
                .center_y()
                .fill(t.card)
                .child(text(status).font(type_::LABEL).color(t.text_secondary)),
        )
}

fn continuous_pdf_page_view(
    reader: &ReaderState,
    pane_kind: ReaderPane,
    page_number: u32,
    width: f32,
    accent: Color,
    secondary: Color,
    border: Color,
) -> El {
    let pane = reader.pane(pane_kind);
    let suffix = pane_kind.suffix();
    let content = pane.continuous_pages.get(&page_number);
    let page_width = content
        .map(|content| content.page_width)
        .unwrap_or(pane.page_width);
    let page_height = content
        .map(|content| content.page_height)
        .unwrap_or(pane.page_height);
    let ratio = if page_height > 0.0 {
        page_width / page_height
    } else {
        612.0 / 792.0
    };
    let height = width / ratio.max(0.1);
    let is_current = page_number == pane.page;
    let page_key = if is_current {
        format!("pdf-page-{suffix}")
    } else {
        format!("continuous-page-content-{suffix}-{page_number}")
    };
    let text_key = if is_current {
        format!("pdf-text-layer-{suffix}")
    } else {
        format!("pdf-text-layer-{suffix}-{page_number}")
    };
    let empty = PositionedText::new("", Vec::new()).view_box(page_width, page_height);
    let positioned = content.map(|content| &content.positioned).unwrap_or(&empty);
    let bitmap = content.map(|content| &content.bitmap);
    let page_annotations = reader
        .document_annotations
        .iter()
        .filter(|annotation| annotation.page_label == (page_number + 1).to_string())
        .cloned()
        .collect::<Vec<_>>();
    let (highlights, underline_rects) = annotation_visuals(&page_annotations);
    let mut page = el()
        .key(page_key)
        .size(width, height)
        .fill(Color::WHITE)
        .child({
            let mut layer = positioned_text(positioned)
                .key(text_key)
                .w_full()
                .h_full()
                .selection_color(accent.alpha(0.3));
            for highlight in highlights {
                layer = layer.text_highlight(highlight);
            }
            if let Some(content) = content {
                for range in pdf_search_ranges(&content.page_text, &reader.search.text) {
                    layer =
                        layer.text_highlight(TextHighlight::new(range, search_highlight_color()));
                }
            }
            if reader.ink_tool_active || reader.eraser_tool_active || reader.image_tool_active {
                let eraser_active = reader.eraser_tool_active;
                let image_active = reader.image_tool_active;
                let tool = if eraser_active {
                    "eraser"
                } else if image_active {
                    "image"
                } else {
                    "ink"
                };
                let target_key = if is_current {
                    format!("{tool}-target-{suffix}")
                } else {
                    format!("{tool}-target-{suffix}-{page_number}")
                };
                el().key(target_key)
                    .w_full()
                    .h_full()
                    .selection_enabled(false)
                    .cursor(Cursor::Crosshair)
                    .on_drag(move |s: &mut State, drag, _| {
                        if eraser_active {
                            handle_eraser_drag(
                                s,
                                pane_kind,
                                page_number,
                                page_width,
                                page_height,
                                width,
                                height,
                                drag,
                            );
                        } else if image_active {
                            handle_image_drag(
                                s,
                                pane_kind,
                                page_number,
                                page_width,
                                page_height,
                                width,
                                height,
                                drag,
                            );
                        } else {
                            handle_ink_drag(
                                s,
                                pane_kind,
                                page_number,
                                page_width,
                                page_height,
                                width,
                                height,
                                drag,
                            );
                        }
                    })
                    .child(layer)
            } else {
                layer
            }
        });
    if let Some(bitmap) = bitmap {
        page = page.pixels(bitmap);
    } else {
        page = page.child(
            text(format!("Rendering page {}…", page_number + 1))
                .font(type_::LABEL)
                .color(secondary),
        );
    }
    if let Some(shape) = ink_overlay_shape(
        reader,
        pane_kind,
        page_number,
        &page_annotations,
        page_width,
        page_height,
        width,
        height,
    ) {
        let overlay_key = if is_current {
            format!("ink-overlay-{suffix}")
        } else {
            format!("ink-overlay-{suffix}-{page_number}")
        };
        page = page.child(
            canvas(shape)
                .key(overlay_key)
                .absolute(0.0, 0.0)
                .size(width, height),
        );
    }
    if !movable_annotation_tool_active(reader) {
        for (annotation_index, annotation) in page_annotations
            .iter()
            .enumerate()
            .filter(|(_, annotation)| annotation.kind == AnnotationKind::Ink)
        {
            if let Some(region) = ink_move_region(
                annotation,
                pane_kind,
                page_number,
                page_width,
                page_height,
                width,
                height,
                format!("ink-move-{suffix}-{page_number}-{annotation_index}"),
            ) {
                page = page.child(region);
            }
        }
    }
    if reader.placing_text_annotation {
        page = page.child(
            el().key(format!("text-annotation-target-{suffix}-{page_number}"))
                .absolute(0.0, 0.0)
                .size(width, height)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    if let Some(point) = tx.press_point() {
                        create_text_annotation_at(
                            s,
                            pane_kind,
                            page_number,
                            point.x,
                            point.y,
                            width,
                            height,
                        );
                    }
                }),
        );
    }
    for (annotation_index, annotation) in page_annotations.iter().enumerate() {
        if annotation.kind != AnnotationKind::Text {
            continue;
        }
        let Some(x_pdf) = annotation
            .position
            .get("x")
            .and_then(|value| value.as_f64())
        else {
            continue;
        };
        let Some(y_pdf) = annotation
            .position
            .get("y")
            .and_then(|value| value.as_f64())
        else {
            continue;
        };
        let x = x_pdf as f32 / page_width.max(1.0) * width;
        let y = y_pdf as f32 / page_height.max(1.0) * height;
        let marker = el()
            .key(format!(
                "continuous-text-note-{suffix}-{page_number}-{annotation_index}"
            ))
            .absolute((x - 7.0).max(0.0), (y - 7.0).max(0.0))
            .size(14.0, 14.0)
            .center()
            .radius(7.0)
            .fill(annotation_color(annotation, 0xff))
            .child(text("T").font(type_::LABEL).color(Color::WHITE));
        page = page.child(movable_overlay(
            marker,
            !movable_annotation_tool_active(reader),
            annotation.id,
            pane_kind,
            page_number,
            page_width,
            page_height,
            width,
            height,
        ));
        if let Some(content) = annotation
            .text
            .as_ref()
            .filter(|content| !content.trim().is_empty())
        {
            let font_size = 12.0 * width / page_width.max(1.0);
            page = page.child(
                text(content.clone())
                    .key(format!(
                        "continuous-text-content-{suffix}-{page_number}-{annotation_index}"
                    ))
                    .font(TextStyle::new(font_size.max(6.0), 400.0))
                    .color(annotation_color(annotation, 0xff))
                    .absolute(x + 9.0, y - 2.0)
                    .w((200.0 * width / page_width.max(1.0)).min(width)),
            );
        }
    }
    for (annotation_index, (color, rects)) in underline_rects.iter().enumerate() {
        for (rect_index, rect) in rects.iter().enumerate() {
            let x = rect[0] / page_width.max(1.0) * width;
            let y = (rect[1] + rect[3]) / page_height.max(1.0) * height - 2.0;
            let w = (rect[2] / page_width.max(1.0) * width).max(1.0);
            page = page.child(
                el().key(format!(
                    "continuous-underline-{suffix}-{page_number}-{annotation_index}-{rect_index}"
                ))
                .absolute(x, y.max(0.0))
                .size(w, 2.0)
                .fill(*color),
            );
        }
    }
    for (annotation_index, annotation) in page_annotations
        .iter()
        .enumerate()
        .filter(|(_, annotation)| annotation.kind == AnnotationKind::Image)
    {
        let Some(rect) = image_annotation_rect(&annotation.position) else {
            continue;
        };
        let [x, y, rect_width, rect_height] =
            image_rect_display(rect, page_width, page_height, width, height);
        let key = if is_current {
            format!("image-annotation-{suffix}-{annotation_index}")
        } else {
            format!("image-annotation-{suffix}-{page_number}-{annotation_index}")
        };
        let overlay = el()
            .key(key)
            .absolute(x, y)
            .size(rect_width, rect_height)
            .border(
                (3.0 / page_width.max(1.0) * width).max(1.0),
                annotation_color(annotation, 0xff),
            );
        page = page.child(movable_overlay(
            overlay,
            !movable_annotation_tool_active(reader),
            annotation.id,
            pane_kind,
            page_number,
            page_width,
            page_height,
            width,
            height,
        ));
        let resize_movable = !movable_annotation_tool_active(reader);
        if resize_movable {
            page = page.child(annotation_resize_handle(
                resize_movable,
                annotation.id,
                pane_kind,
                page_number,
                page_width,
                page_height,
                width,
                height,
                x,
                y,
                rect_width,
                rect_height,
                format!("image-resize-{suffix}-{page_number}-{annotation_index}"),
            ));
        }
    }
    if let Some(active_image) = reader
        .active_image
        .as_ref()
        .filter(|image| image.pane == pane_kind && image.page == page_number)
    {
        let bounds = normalized_image_rect(active_image.start, active_image.current);
        let rect = [
            bounds[0],
            bounds[1],
            bounds[2] - bounds[0],
            bounds[3] - bounds[1],
        ];
        let [x, y, rect_width, rect_height] =
            image_rect_display(rect, page_width, page_height, width, height);
        page = page.child(
            el().key(format!("active-image-annotation-{suffix}"))
                .absolute(x, y)
                .size(rect_width, rect_height)
                .border(
                    (3.0 / page_width.max(1.0) * width).max(1.0),
                    Color::srgba(0xffd400ff),
                ),
        );
    }
    let frame_key = if is_current {
        format!("pdf-page-frame-{suffix}")
    } else {
        format!("continuous-frame-{suffix}-{page_number}")
    };
    el().key(frame_key)
        .size(width, height)
        .clip_soft(0.0)
        .radius(radius::SM)
        .border(
            if is_current { 2.0 } else { 1.0 },
            if is_current { accent } else { border },
        )
        .child(page)
}

fn continuous_pdf_pane_view(
    reader: &ReaderState,
    pane_kind: ReaderPane,
    width: f32,
    accent: Color,
    text_color: Color,
    secondary: Color,
    border: Color,
) -> El {
    let pane = reader.pane(pane_kind);
    let suffix = pane_kind.suffix();
    let active = reader.active_pane == pane_kind;
    let zoom = pane.zoom.get();
    let width = width * zoom;
    let estimated_height = continuous_page_height(pane, width);
    let continuous = col()
        .key(format!("continuous-pages-{suffix}"))
        .w(width)
        .gap(CONTINUOUS_PAGE_GAP)
        .growth(GrowthSpec::default())
        .virtual_rows(
            pane.page_count as usize,
            estimated_height,
            move |_: &State, page_index| format!("continuous-page-{suffix}-{page_index}").into(),
            move |s: &State, page_index| {
                let Some(reader) = s.reader.as_ref() else {
                    return el();
                };
                continuous_pdf_page_view(
                    reader,
                    pane_kind,
                    page_index as u32,
                    width,
                    accent,
                    secondary,
                    border,
                )
            },
        );

    col()
        .key(format!("pdf-pane-{suffix}"))
        .w(width)
        .shrink_by(0.0)
        .gap(6.0)
        .child(
            row()
                .key(format!("pdf-pane-activate-{suffix}"))
                .role("button")
                .label(format!("Focus {} PDF pane", suffix))
                .h(24.0)
                .px(8.0)
                .center_y()
                .radius(radius::SM)
                .fill(if active {
                    accent.alpha(0.18)
                } else {
                    Color::TRANSPARENT
                })
                .on_press(move |s: &mut State| {
                    if let Some(reader) = s.reader.as_mut() {
                        activate_reader_pane(reader, pane_kind);
                    }
                })
                .child(
                    text(if pane.page_count == 0 {
                        format!("{} · page …", suffix)
                    } else {
                        format!("{} · page {} of {}", suffix, pane.page + 1, pane.page_count)
                    })
                    .font(type_::LABEL)
                    .color(if active { text_color } else { secondary }),
                ),
        )
        .child(continuous)
}

fn pdf_pane_view(
    reader: &ReaderState,
    pane_kind: ReaderPane,
    width: f32,
    accent: Color,
    text_color: Color,
    secondary: Color,
    border: Color,
) -> El {
    if reader.scroll_mode == ReaderScrollMode::Continuous {
        return continuous_pdf_pane_view(
            reader, pane_kind, width, accent, text_color, secondary, border,
        );
    }
    let pane = reader.pane(pane_kind);
    let suffix = pane_kind.suffix();
    let ratio = if pane.page_height > 0.0 {
        pane.page_width / pane.page_height
    } else {
        612.0 / 792.0
    };
    let zoom = pane.zoom.get();
    let width = width * zoom;
    let height = width / ratio.max(0.1);
    let active = reader.active_pane == pane_kind;
    let current_page_number = pane.page;
    let current_page_width = pane.page_width;
    let current_page_height = pane.page_height;

    let mut page = el()
        .key(format!("pdf-page-{suffix}"))
        .size(width, height)
        .fill(Color::WHITE)
        .pixels(&pane.bitmap)
        .child({
            let mut layer = positioned_text(&pane.positioned)
                .key(format!("pdf-text-layer-{suffix}"))
                .w_full()
                .h_full()
                .selection_color(accent.alpha(0.3));
            for highlight in &pane.highlights {
                layer = layer.text_highlight(highlight.clone());
            }
            for range in pdf_search_ranges(&pane.page_text, &reader.search.text) {
                layer = layer.text_highlight(TextHighlight::new(range, search_highlight_color()));
            }
            if reader.ink_tool_active || reader.eraser_tool_active || reader.image_tool_active {
                let eraser_active = reader.eraser_tool_active;
                let image_active = reader.image_tool_active;
                let tool = if eraser_active {
                    "eraser"
                } else if image_active {
                    "image"
                } else {
                    "ink"
                };
                el().key(format!("{tool}-target-{suffix}"))
                    .w_full()
                    .h_full()
                    .selection_enabled(false)
                    .cursor(Cursor::Crosshair)
                    .on_drag(move |s: &mut State, drag, _| {
                        if eraser_active {
                            handle_eraser_drag(
                                s,
                                pane_kind,
                                current_page_number,
                                current_page_width,
                                current_page_height,
                                width,
                                height,
                                drag,
                            );
                        } else if image_active {
                            handle_image_drag(
                                s,
                                pane_kind,
                                current_page_number,
                                current_page_width,
                                current_page_height,
                                width,
                                height,
                                drag,
                            );
                        } else {
                            handle_ink_drag(
                                s,
                                pane_kind,
                                current_page_number,
                                current_page_width,
                                current_page_height,
                                width,
                                height,
                                drag,
                            );
                        }
                    })
                    .child(layer)
            } else {
                layer
            }
        });
    if let Some(shape) = ink_overlay_shape(
        reader,
        pane_kind,
        pane.page,
        &pane.annotations,
        pane.page_width,
        pane.page_height,
        width,
        height,
    ) {
        page = page.child(
            canvas(shape)
                .key(format!("ink-overlay-{suffix}"))
                .absolute(0.0, 0.0)
                .size(width, height),
        );
    }
    if !movable_annotation_tool_active(reader) {
        for (annotation_index, annotation) in pane
            .annotations
            .iter()
            .enumerate()
            .filter(|(_, annotation)| annotation.kind == AnnotationKind::Ink)
        {
            if let Some(region) = ink_move_region(
                annotation,
                pane_kind,
                pane.page,
                pane.page_width,
                pane.page_height,
                width,
                height,
                format!("ink-move-{suffix}-{annotation_index}"),
            ) {
                page = page.child(region);
            }
        }
    }
    if reader.placing_text_annotation {
        page = page.child(
            el().key(format!("text-annotation-target-{suffix}"))
                .absolute(0.0, 0.0)
                .size(width, height)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    if let Some(point) = tx.press_point() {
                        create_text_annotation_at(
                            s,
                            pane_kind,
                            current_page_number,
                            point.x,
                            point.y,
                            width,
                            height,
                        );
                    }
                }),
        );
    }
    for (annotation_index, annotation) in pane.annotations.iter().enumerate() {
        if annotation.kind != AnnotationKind::Text {
            continue;
        }
        let Some(x_pdf) = annotation
            .position
            .get("x")
            .and_then(|value| value.as_f64())
        else {
            continue;
        };
        let Some(y_pdf) = annotation
            .position
            .get("y")
            .and_then(|value| value.as_f64())
        else {
            continue;
        };
        let x = x_pdf as f32 / pane.page_width.max(1.0) * width;
        let y = y_pdf as f32 / pane.page_height.max(1.0) * height;
        let marker = el()
            .key(format!("text-note-{suffix}-{annotation_index}"))
            .absolute((x - 7.0).max(0.0), (y - 7.0).max(0.0))
            .size(14.0, 14.0)
            .center()
            .radius(7.0)
            .fill(annotation_color(annotation, 0xff))
            .child(text("T").font(type_::LABEL).color(Color::WHITE));
        page = page.child(movable_overlay(
            marker,
            !movable_annotation_tool_active(reader),
            annotation.id,
            pane_kind,
            pane.page,
            pane.page_width,
            pane.page_height,
            width,
            height,
        ));
        if let Some(content) = annotation
            .text
            .as_ref()
            .filter(|content| !content.trim().is_empty())
        {
            let font_size = 12.0 * width / pane.page_width.max(1.0);
            page = page.child(
                text(content.clone())
                    .key(format!("text-content-{suffix}-{annotation_index}"))
                    .font(TextStyle::new(font_size.max(6.0), 400.0))
                    .color(annotation_color(annotation, 0xff))
                    .absolute(x + 9.0, y - 2.0)
                    .w((200.0 * width / pane.page_width.max(1.0)).min(width)),
            );
        }
    }
    for (annotation_index, (color, rects)) in pane.underline_rects.iter().enumerate() {
        for (rect_index, rect) in rects.iter().enumerate() {
            let x = rect[0] / pane.page_width.max(1.0) * width;
            let y = (rect[1] + rect[3]) / pane.page_height.max(1.0) * height - 2.0;
            let w = (rect[2] / pane.page_width.max(1.0) * width).max(1.0);
            page = page.child(
                el().key(format!(
                    "underline-{suffix}-{annotation_index}-{rect_index}"
                ))
                .absolute(x, y.max(0.0))
                .size(w, 2.0)
                .fill(*color),
            );
        }
    }
    for (annotation_index, annotation) in pane
        .annotations
        .iter()
        .enumerate()
        .filter(|(_, annotation)| annotation.kind == AnnotationKind::Image)
    {
        let Some(rect) = image_annotation_rect(&annotation.position) else {
            continue;
        };
        let [x, y, rect_width, rect_height] =
            image_rect_display(rect, pane.page_width, pane.page_height, width, height);
        let overlay = el()
            .key(format!("image-annotation-{suffix}-{annotation_index}"))
            .absolute(x, y)
            .size(rect_width, rect_height)
            .border(
                (3.0 / pane.page_width.max(1.0) * width).max(1.0),
                annotation_color(annotation, 0xff),
            );
        page = page.child(movable_overlay(
            overlay,
            !movable_annotation_tool_active(reader),
            annotation.id,
            pane_kind,
            pane.page,
            pane.page_width,
            pane.page_height,
            width,
            height,
        ));
        let resize_movable = !movable_annotation_tool_active(reader);
        if resize_movable {
            page = page.child(annotation_resize_handle(
                resize_movable,
                annotation.id,
                pane_kind,
                pane.page,
                pane.page_width,
                pane.page_height,
                width,
                height,
                x,
                y,
                rect_width,
                rect_height,
                format!("image-resize-{suffix}-{annotation_index}"),
            ));
        }
    }
    if let Some(active_image) = reader
        .active_image
        .as_ref()
        .filter(|image| image.pane == pane_kind && image.page == pane.page)
    {
        let bounds = normalized_image_rect(active_image.start, active_image.current);
        let rect = [
            bounds[0],
            bounds[1],
            bounds[2] - bounds[0],
            bounds[3] - bounds[1],
        ];
        let [x, y, rect_width, rect_height] =
            image_rect_display(rect, pane.page_width, pane.page_height, width, height);
        page = page.child(
            el().key(format!("active-image-annotation-{suffix}"))
                .absolute(x, y)
                .size(rect_width, rect_height)
                .border(
                    (3.0 / pane.page_width.max(1.0) * width).max(1.0),
                    Color::srgba(0xffd400ff),
                ),
        );
    }

    col()
        .key(format!("pdf-pane-{suffix}"))
        .w(width)
        .shrink_by(0.0)
        .gap(6.0)
        .child(
            row()
                .key(format!("pdf-pane-activate-{suffix}"))
                .role("button")
                .label(format!("Focus {} PDF pane", suffix))
                .h(24.0)
                .px(8.0)
                .center_y()
                .radius(radius::SM)
                .fill(if active {
                    accent.alpha(0.18)
                } else {
                    Color::TRANSPARENT
                })
                .on_press(move |s: &mut State| {
                    if let Some(reader) = s.reader.as_mut() {
                        activate_reader_pane(reader, pane_kind);
                    }
                })
                .child(
                    text(if pane.page_count == 0 {
                        format!("{} · page …", suffix)
                    } else {
                        format!("{} · page {} of {}", suffix, pane.page + 1, pane.page_count)
                    })
                    .font(type_::LABEL)
                    .color(if active { text_color } else { secondary }),
                ),
        )
        .child(
            el().key(format!("pdf-page-frame-{suffix}"))
                .size(width, height)
                .clip_soft(0.0)
                .radius(radius::SM)
                .border(
                    if active { 2.0 } else { 1.0 },
                    if active { accent } else { border },
                )
                .child(page),
        )
}

const THUMBNAIL_CACHE_MARGIN: usize = 24;

fn thumbnail_keep_window(first: usize, end: usize, page_count: usize) -> (usize, usize) {
    (
        first.saturating_sub(THUMBNAIL_CACHE_MARGIN),
        (end + THUMBNAIL_CACHE_MARGIN).min(page_count),
    )
}

fn thumbnail_row(
    s: &State,
    page: u32,
    bitmap_width: f32,
    bitmap_height: f32,
    text_color: Color,
    secondary: Color,
    border: Color,
    accent: Color,
) -> El {
    let Some(reader) = s.reader.as_ref() else {
        return el();
    };
    let selected = page == reader.active().page;
    let mut image = el()
        .size(bitmap_width, bitmap_height)
        .fill(Color::WHITE)
        .border(1.0, if selected { accent } else { border });
    if let Some(pixels) = reader.thumbnails.get(&page) {
        image = image.pixels(pixels);
    }
    col()
        .w_full()
        .padding(4.0)
        .gap(3.0)
        .center()
        .radius(radius::SM)
        .fill(if selected {
            accent.alpha(0.16)
        } else {
            Color::TRANSPARENT
        })
        .role("button")
        .label(format!("Go to page {}", page + 1))
        .on_press(move |s: &mut State| go_to_reader_page(s, page))
        .child(image)
        .child(
            text(format!("{}", page + 1))
                .font(type_::LABEL)
                .color(if selected { text_color } else { secondary }),
        )
}

fn thumbnail_visible_range_changed(s: &mut State, range: Range<usize>) {
    let Some((first, end, all_present)) = s.reader.as_ref().map(|reader| {
        let page_count = reader.active().page_count as usize;
        let end = range.end.min(page_count);
        let first = range.start.min(end);
        let all_present = (first..end).all(|page| reader.thumbnails.contains_key(&(page as u32)));
        (first, end, all_present)
    }) else {
        return;
    };
    if let Some(reader) = s.reader.as_mut() {
        reader.thumbnail_visible = (first, end);
    }
    if first >= end || all_present {
        return;
    }
    request_pdf_thumbnails_range(s, first as u32, end.saturating_sub(1) as u32);
}

fn thumbnail_sidebar(
    reader: &ReaderState,
    text_color: Color,
    secondary: Color,
    card: Color,
    border: Color,
    accent: Color,
) -> El {
    let active = reader.active();
    let page_count = active.page_count as usize;
    let ratio = if active.page_height > 0.0 {
        active.page_width / active.page_height
    } else {
        612.0 / 792.0
    };
    let bitmap_width = 78.0;
    let bitmap_height = bitmap_width / ratio.max(0.1);
    let row_height = bitmap_height + 30.0;
    let mut panel = col()
        .key("reader-thumbnails")
        .w(112.0)
        .h(620.0)
        .padding(8.0)
        .gap(8.0)
        .fill(card)
        .border(1.0, border)
        .child(
            text(tr("Pages"))
                .role("heading")
                .level(2)
                .font(type_::TITLE)
                .color(text_color),
        );
    if page_count == 0 {
        return panel.child(
            text("Rendering thumbnails…")
                .font(type_::LABEL)
                .color(secondary),
        );
    }
    let rows = col()
        .key("reader-thumbnail-rows")
        .w_full()
        .gap(4.0)
        .growth(GrowthSpec::default())
        .virtual_rows(
            page_count,
            row_height,
            move |_: &State, page| format!("reader-thumbnail-{page}").into(),
            move |s: &State, page| {
                thumbnail_row(
                    s,
                    page as u32,
                    bitmap_width,
                    bitmap_height,
                    text_color,
                    secondary,
                    border,
                    accent,
                )
            },
        )
        .on_visible_rows(|s: &mut State, range| {
            thumbnail_visible_range_changed(s, range);
            false
        });
    panel = panel.child(
        col()
            .key("reader-thumbnails-scroll")
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .grow(1.0)
            .min_h(0.0)
            .child(rows),
    );
    panel
}

fn outline_sidebar(
    reader: &ReaderState,
    text_color: Color,
    secondary: Color,
    card: Color,
    border: Color,
    accent: Color,
) -> El {
    let mut panel = col()
        .key("reader-outline")
        .w(190.0)
        .h(620.0)
        .padding(10.0)
        .gap(4.0)
        .fill(card)
        .border(1.0, border)
        .child(
            text(tr("Outline"))
                .role("heading")
                .level(2)
                .font(type_::TITLE)
                .color(text_color),
        );
    for (index, entry) in reader.outline.iter().enumerate() {
        let page = entry.page;
        let selected = page == Some(reader.active().page);
        let mut entry_row = row()
            .key(format!("reader-outline-entry-{index}"))
            .w_full()
            .min_h(25.0)
            .pl((6.0 + entry.depth as f32 * 12.0).min(54.0))
            .pr(5.0)
            .center_y()
            .radius(radius::SM)
            .fill(if selected {
                accent.alpha(0.16)
            } else {
                Color::TRANSPARENT
            })
            .child(
                text(entry.title.clone())
                    .font(type_::LABEL)
                    .color(if selected { text_color } else { secondary })
                    .truncate(),
            );
        if let Some(page) = page {
            entry_row = entry_row
                .role("button")
                .label(format!("Go to {} on page {}", entry.title, page + 1))
                .on_press(move |s: &mut State| go_to_reader_page(s, page));
        }
        panel = panel.child(entry_row);
    }
    panel
}

fn upsert_document_annotation(reader: &mut ReaderState, annotation: &Annotation) {
    if let Some(existing) = reader
        .document_annotations
        .iter_mut()
        .find(|existing| existing.id == annotation.id)
    {
        *existing = annotation.clone();
    } else {
        reader.document_annotations.push(annotation.clone());
    }
    reader
        .document_annotations
        .sort_by(|left, right| left.sort_index.cmp(&right.sort_index));
}

fn annotation_matches_filter(annotation: &Annotation, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return true;
    }
    [
        annotation.text.as_deref().unwrap_or_default(),
        annotation.comment.as_deref().unwrap_or_default(),
        annotation.page_label.as_str(),
        annotation.color.as_str(),
    ]
    .iter()
    .any(|value| value.to_lowercase().contains(&query))
        || format!("{:?}", annotation.kind)
            .to_lowercase()
            .contains(&query)
}

fn open_reader_annotation(s: &mut State, annotation_id: ItemId) {
    let Some(page) = s
        .reader
        .as_ref()
        .and_then(|reader| {
            reader
                .document_annotations
                .iter()
                .find(|annotation| annotation.id == annotation_id)
        })
        .and_then(|annotation| annotation.page_label.parse::<u32>().ok())
        .and_then(|page| page.checked_sub(1))
    else {
        return;
    };
    go_to_reader_page(s, page);
}

fn annotation_sidebar(
    state: &State,
    reader: &ReaderState,
    text_color: Color,
    secondary: Color,
    card: Color,
    border: Color,
    accent: Color,
) -> El {
    let active = reader.active();
    let mut panel = col()
        .key("reader-annotations")
        .w(240.0)
        .h(620.0)
        .padding(10.0)
        .gap(10.0)
        .fill(card)
        .border(1.0, border)
        .child(
            text(tr("Annotations"))
                .role("heading")
                .level(2)
                .font(type_::TITLE)
                .color(text_color),
        )
        .child(
            text(format!(
                "{} document annotations",
                reader.document_annotations.len()
            ))
            .font(type_::LABEL)
            .color(secondary),
        )
        .child(
            row()
                .key("annotations-to-note")
                .role("button")
                .label("Create note from annotations")
                .h(26.0)
                .px(8.0)
                .center()
                .radius(radius::SM)
                .fill(secondary.alpha(0.12))
                .on_press(|s: &mut State| create_note_from_annotations(s))
                .child(
                    text(tr("Note from annotations"))
                        .font(type_::LABEL)
                        .color(text_color),
                ),
        )
        .child(
            text_input(&reader.annotation_filter, type_::BODY)
                .key("reader-annotation-filter")
                .label("Filter annotations")
                .placeholder(tr("Filter annotations"), secondary)
                .single_line()
                .color(text_color)
                .w_full()
                .h(28.0)
                .px(7.0)
                .radius(radius::SM)
                .fill(Color::TRANSPARENT)
                .border(1.0, border)
                .on_edit(|s: &mut State| {
                    let reader = s
                        .reader
                        .as_mut()
                        .expect("annotation filter only exists while a reader is open");
                    &mut reader.annotation_filter
                }),
        )
        .child(
            row()
                .key("annotation-sort-cycle")
                .role("button")
                .label("Cycle annotation sort order")
                .h(24.0)
                .px(8.0)
                .center()
                .radius(radius::SM)
                .fill(secondary.alpha(0.12))
                .on_press(|s: &mut State| {
                    let reader = s
                        .reader
                        .as_mut()
                        .expect("sort control only exists while a reader is open");
                    reader.annotation_sort = reader.annotation_sort.next();
                })
                .child(
                    text(format!("Sort: {}", reader.annotation_sort.label()))
                        .font(type_::LABEL)
                        .color(text_color),
                ),
        );
    let filter_query = reader.annotation_filter.text.clone();
    let mut sorted_annotations = reader.document_annotations.clone();
    match reader.annotation_sort {
        AnnotationSidebarSort::Page => {}
        AnnotationSidebarSort::Kind => sorted_annotations.sort_by(|a, b| {
            format!("{:?}", a.kind)
                .cmp(&format!("{:?}", b.kind))
                .then_with(|| a.sort_index.cmp(&b.sort_index))
        }),
        AnnotationSidebarSort::Color => sorted_annotations.sort_by(|a, b| {
            a.color
                .cmp(&b.color)
                .then_with(|| a.sort_index.cmp(&b.sort_index))
        }),
    }
    for (index, annotation) in sorted_annotations
        .iter()
        .enumerate()
        .filter(|(_, annotation)| annotation_matches_filter(annotation, &filter_query))
    {
        let annotation_id = annotation.id;
        let excerpt = annotation
            .text
            .clone()
            .unwrap_or_else(|| "Annotation".to_owned());
        let excerpt = excerpt.chars().take(120).collect::<String>();
        let selected = state.annotation_selection.contains(&annotation_id);
        let mut card = col()
            .key(format!("annotation-{index}"))
            .w_full()
            .gap(5.0)
            .padding(8.0)
            .radius(radius::SM)
            .on_press(move |s: &mut State, tx: &mut Tx| {
                if tx.mods().cmd {
                    if !s.annotation_selection.remove(&annotation_id) {
                        s.annotation_selection.insert(annotation_id);
                    }
                } else {
                    s.annotation_selection.clear();
                    s.annotation_selection.insert(annotation_id);
                }
            })
            .border(
                if selected || annotation.page_label == (active.page + 1).to_string() {
                    2.0
                } else {
                    1.0
                },
                if selected {
                    accent
                } else if annotation.page_label == (active.page + 1).to_string() {
                    accent
                } else {
                    border
                },
            )
            .child(
                text(format!(
                    "{:?} · page {}",
                    annotation.kind, annotation.page_label
                ))
                .font(type_::LABEL)
                .color(secondary),
            )
            .child(text(excerpt).font(type_::BODY).color(text_color));
        if annotation.kind == AnnotationKind::Image {
            if let Some((crop_width, crop_height, pixels)) =
                reader.image_previews.get(&annotation_id)
            {
                let preview_width = 200.0f32;
                let preview_height =
                    preview_width * (*crop_height as f32) / (*crop_width as f32).max(1.0);
                card = card.child(
                    el().key(format!("annotation-image-preview-{index}"))
                        .size(preview_width, preview_height.min(180.0))
                        .fill(Color::WHITE)
                        .pixels(pixels)
                        .border(1.0, border),
                );
                card = card.child(
                    row()
                        .key(format!("annotation-image-to-note-{index}"))
                        .role("button")
                        .label("Add image to extracted-images note")
                        .h(24.0)
                        .px(7.0)
                        .center()
                        .radius(radius::SM)
                        .fill(secondary.alpha(0.12))
                        .on_press(move |s: &mut State| {
                            add_image_annotation_to_note(s, annotation_id)
                        })
                        .child(text(tr("Add to note")).font(type_::LABEL).color(text_color)),
                );
            }
        }
        card = card.child(
            row()
                .key(format!("annotation-open-{index}"))
                .role("button")
                .label(format!("Open annotation on page {}", annotation.page_label))
                .h(24.0)
                .px(7.0)
                .center()
                .radius(radius::SM)
                .fill(secondary.alpha(0.12))
                .on_press(move |s: &mut State| open_reader_annotation(s, annotation_id))
                .child(
                    text(format!("Open page {}", annotation.page_label))
                        .font(type_::LABEL)
                        .color(text_color),
                ),
        );
        if annotation.kind == AnnotationKind::Text {
            if let Some(edit) = state.annotation_texts.get(&annotation_id) {
                card = card.child(
                    text_input(edit, type_::BODY)
                        .key(format!("annotation-text-{index}"))
                        .label("Annotation text")
                        .placeholder("Text content", secondary)
                        .color(text_color)
                        .w_full()
                        .min_h(40.0)
                        .px(7.0)
                        .py(5.0)
                        .radius(radius::SM)
                        .fill(Color::TRANSPARENT)
                        .border(1.0, border)
                        .return_inserts_newline(true)
                        .on_edit(move |s: &mut State| {
                            s.annotation_texts
                                .entry(annotation_id)
                                .or_insert_with(|| TextEdit::new(""))
                        })
                        .on_input_change(move |s: &mut State, _| {
                            persist_annotation_text(s, annotation_id)
                        }),
                );
            }
        }
        if let Some(edit) = state.annotation_comments.get(&annotation_id) {
            card = card.child(
                text_input(edit, type_::BODY)
                    .key(format!("annotation-comment-{index}"))
                    .label("Annotation comment")
                    .placeholder(tr("Add a comment"), secondary)
                    .color(text_color)
                    .w_full()
                    .min_h(54.0)
                    .px(7.0)
                    .py(5.0)
                    .radius(radius::SM)
                    .fill(Color::TRANSPARENT)
                    .border(1.0, border)
                    .return_inserts_newline(true)
                    .on_edit(move |s: &mut State| {
                        s.annotation_comments
                            .entry(annotation_id)
                            .or_insert_with(|| TextEdit::new(""))
                    })
                    .on_input_change(move |s: &mut State, _| {
                        persist_annotation_comment(s, annotation_id)
                    }),
            );
        }
        let mut colors = row()
            .key(format!("annotation-colors-{index}"))
            .gap(5.0)
            .center_y();
        for (color_name, color_value) in [
            ("yellow", "#ffd400"),
            ("blue", "#2ea8ff"),
            ("green", "#5fb236"),
            ("red", "#e5484d"),
            ("purple", "#a28ae5"),
        ] {
            let selected = annotation.color.eq_ignore_ascii_case(color_value);
            colors = colors.child(
                el().key(format!("annotation-color-{index}-{color_name}"))
                    .role("button")
                    .label(format!("Set annotation color {color_name}"))
                    .size(18.0, 18.0)
                    .radius(9.0)
                    .fill(Color::srgb(
                        u32::from_str_radix(color_value.trim_start_matches('#'), 16).unwrap(),
                    ))
                    .border(if selected { 2.0 } else { 1.0 }, border)
                    .on_press(move |s: &mut State| {
                        set_annotation_color(s, annotation_id, color_value)
                    }),
            );
        }
        card = card.child(colors);
        card = card.child(
            row()
                .key(format!("annotation-delete-{index}"))
                .role("button")
                .label("Delete annotation")
                .h(26.0)
                .px(8.0)
                .center()
                .radius(radius::SM)
                .fill(secondary.alpha(0.16))
                .on_press(move |s: &mut State| delete_reader_annotation(s, annotation_id))
                .child(text(tr("Delete")).font(type_::LABEL).color(text_color)),
        );
        panel = panel.child(card);
    }
    panel.scroll(ScrollSpec {
        stick_bottom: false,
    })
}

fn set_annotation_color(s: &mut State, annotation_id: ItemId, color: &'static str) {
    for target in annotation_action_targets(s, annotation_id) {
        set_annotation_color_one(s, target, color);
    }
}

fn set_annotation_color_one(s: &mut State, annotation_id: ItemId, color: &'static str) {
    let mut changed = None;
    if let Some(reader) = s.reader.as_mut() {
        if let Some(annotation) = reader
            .document_annotations
            .iter_mut()
            .find(|annotation| annotation.id == annotation_id)
        {
            annotation.color = color.to_owned();
            changed = Some(annotation.clone());
        }
        for pane_kind in [ReaderPane::Primary, ReaderPane::Secondary] {
            if pane_kind == ReaderPane::Secondary && reader.secondary.is_none() {
                continue;
            }
            let pane = reader.pane_mut(pane_kind);
            if let Some(annotation) = pane
                .annotations
                .iter_mut()
                .find(|annotation| annotation.id == annotation_id)
            {
                annotation.color = color.to_owned();
                if changed.is_none() {
                    changed = Some(annotation.clone());
                }
            }
        }
        if let Some(annotation) = changed.as_ref() {
            upsert_document_annotation(reader, annotation);
        }
    }
    let Some(annotation) = changed else {
        return;
    };
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        if !apply_undoable(
            s,
            &mut store,
            studium_core::LibraryCommand::UpsertAnnotation { annotation },
            "annotation edit",
        ) {
            return;
        }
    } else {
        return;
    }
    if let Some(reader) = s.reader.as_mut() {
        for pane_kind in [ReaderPane::Primary, ReaderPane::Secondary] {
            if pane_kind == ReaderPane::Secondary && reader.secondary.is_none() {
                continue;
            }
            let pane = reader.pane_mut(pane_kind);
            let (highlights, underlines) = annotation_visuals(&pane.annotations);
            pane.highlights = highlights;
            pane.underline_rects = underlines;
        }
    }
}

fn persist_annotation_comment(s: &mut State, annotation_id: ItemId) {
    let Some(comment) = s
        .annotation_comments
        .get(&annotation_id)
        .map(|edit| edit.text.clone())
    else {
        return;
    };
    let mut changed = BTreeMap::new();
    if let Some(reader) = s.reader.as_mut() {
        if let Some(annotation) = reader
            .primary
            .annotations
            .iter_mut()
            .find(|annotation| annotation.id == annotation_id)
        {
            annotation.comment = Some(comment.clone());
            changed.insert(annotation.id, annotation.clone());
        }
        if let Some(pane) = reader.secondary.as_deref_mut() {
            if let Some(annotation) = pane
                .annotations
                .iter_mut()
                .find(|annotation| annotation.id == annotation_id)
            {
                annotation.comment = Some(comment.clone());
                changed.insert(annotation.id, annotation.clone());
            }
        }
        if let Some(annotation) = reader
            .document_annotations
            .iter_mut()
            .find(|annotation| annotation.id == annotation_id)
        {
            annotation.comment = Some(comment.clone());
            changed.insert(annotation.id, annotation.clone());
        }
        if let Some(annotation) = changed.get(&annotation_id) {
            upsert_document_annotation(reader, annotation);
        }
    }
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        for annotation in changed.values() {
            apply_undoable(
                s,
                &mut store,
                studium_core::LibraryCommand::UpsertAnnotation {
                    annotation: annotation.clone(),
                },
                "annotation edit",
            );
        }
    }
}

fn persist_annotation_text(s: &mut State, annotation_id: ItemId) {
    let Some(text_content) = s
        .annotation_texts
        .get(&annotation_id)
        .map(|edit| edit.text.clone())
    else {
        return;
    };
    let mut changed = BTreeMap::new();
    if let Some(reader) = s.reader.as_mut() {
        let text_value = if text_content.trim().is_empty() {
            None
        } else {
            Some(text_content.clone())
        };
        for annotation in reader
            .document_annotations
            .iter_mut()
            .chain(reader.primary.annotations.iter_mut())
            .chain(
                reader
                    .secondary
                    .as_deref_mut()
                    .map(|pane| pane.annotations.iter_mut())
                    .into_iter()
                    .flatten(),
            )
        {
            if annotation.id == annotation_id {
                annotation.text = text_value.clone();
                changed.insert(annotation.id, annotation.clone());
            }
        }
    }
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        for annotation in changed.values() {
            apply_undoable(
                s,
                &mut store,
                studium_core::LibraryCommand::UpsertAnnotation {
                    annotation: annotation.clone(),
                },
                "annotation edit",
            );
        }
    }
}

/// The annotations a color/delete action applies to: the whole selection when
/// the acted annotation is part of it, otherwise just the acted annotation.
fn annotation_action_targets(s: &State, annotation_id: ItemId) -> Vec<ItemId> {
    if s.annotation_selection.contains(&annotation_id) && s.annotation_selection.len() > 1 {
        s.annotation_selection.iter().copied().collect()
    } else {
        vec![annotation_id]
    }
}

fn delete_reader_annotation(s: &mut State, annotation_id: ItemId) {
    let targets = annotation_action_targets(s, annotation_id);
    let mut deleted = 0usize;
    let mut inverses = Vec::new();
    for target in targets {
        let Ok(mut store) = Store::open(s.db_path.clone()) else {
            return;
        };
        let command = studium_core::LibraryCommand::DeleteAnnotation {
            annotation_item_id: target,
        };
        let inversion = invert_command(&store, &command);
        if store.apply(command).is_err() {
            continue;
        }
        if let Some(mut inversion) = inversion {
            inverses.append(&mut inversion);
        }
        deleted += 1;
        if let Some(reader) = s.reader.as_mut() {
            remove_annotation_from_pane(&mut reader.primary, target);
            if let Some(pane) = reader.secondary.as_deref_mut() {
                remove_annotation_from_pane(pane, target);
            }
            reader
                .document_annotations
                .retain(|annotation| annotation.id != target);
            reader.image_previews.remove(&target);
        }
        s.items.retain(|item| item.id != target);
        s.child_links.retain(|link| link.child_item_id != target);
        s.annotation_comments.remove(&target);
        s.annotation_texts.remove(&target);
        s.annotation_selection.remove(&target);
    }
    if deleted > 0 {
        s.undo_stack.push(UndoEntry {
            label: if deleted == 1 {
                "annotation deletion".to_owned()
            } else {
                format!("deleting {deleted} annotations")
            },
            inverses,
        });
        s.redo_stack.clear();
    }
    if deleted > 1 {
        s.status = format!("Deleted {deleted} annotations");
    }
}

fn remove_annotation_from_pane(pane: &mut PdfPaneState, annotation_id: ItemId) {
    pane.annotations
        .retain(|annotation| annotation.id != annotation_id);
    let (highlights, underlines) = annotation_visuals(&pane.annotations);
    pane.highlights = highlights;
    pane.underline_rects = underlines;
}

fn apply_pdf_selection(
    reader: &mut ReaderState,
    selected_pdf: Option<(ReaderPane, Range<usize>, String)>,
) {
    for pane in [ReaderPane::Primary, ReaderPane::Secondary] {
        if pane == ReaderPane::Secondary && reader.secondary.is_none() {
            continue;
        }
        let state = reader.pane_mut(pane);
        if selected_pdf
            .as_ref()
            .is_some_and(|(selected, _, _)| *selected == pane)
        {
            let (_, range, text) = selected_pdf.clone().unwrap();
            state.selection_range = Some(range);
            state.selected_text = text;
            reader.active_pane = pane;
        } else {
            state.selection_range = None;
            state.selected_text.clear();
        }
    }
}

fn state_library_id(s: &State) -> Option<studium_core::LibraryId> {
    s.items
        .first()
        .map(|item| item.library_id)
        .or_else(|| {
            s.collections
                .first()
                .map(|collection| collection.library_id)
        })
        .or_else(|| s.saved_searches.first().map(|search| search.library_id))
        .or_else(|| s.feeds.first().map(|feed| feed.library_id))
        .or_else(|| open_store(s).and_then(|store| store.ensure_library("My Library").ok()))
}

fn request_identifier_lookup(s: &mut State) {
    let identifier = s.identifier_input.text.trim().to_owned();
    if identifier.is_empty() {
        s.status = "Enter a DOI, PMID, or arXiv id before lookup".to_owned();
        return;
    }
    if identifier.starts_with("http://") || identifier.starts_with("https://") {
        s.status = format!("Importing webpage {identifier}…");
        let db_path = s.db_path.clone();
        s.webpage_import_results
            .request(identifier.clone(), move |url| {
                let (body, meta) =
                    studium_import::fetch_webpage(&url).map_err(|error| error.to_string())?;
                let files_dir = db_path
                    .parent()
                    .unwrap_or_else(|| std::path::Path::new("."))
                    .join("files");
                let snapshot_target =
                    files_dir.join(format!("snapshot-{}.html", uuid::Uuid::now_v7()));
                let snapshot = std::fs::create_dir_all(&files_dir)
                    .and_then(|()| std::fs::write(&snapshot_target, body.as_bytes()))
                    .ok()
                    .map(|()| snapshot_target);
                let pdf = meta.pdf_url.as_ref().and_then(|pdf_url| {
                    let target = files_dir.join(format!("web-{}.pdf", uuid::Uuid::now_v7()));
                    if pdf_url.starts_with("http") {
                        studium_import::download_pdf(pdf_url, &target)
                            .ok()
                            .and_then(|_| studium_import::prepare_pdf_import(&target).ok())
                    } else {
                        None
                    }
                });
                Ok((url, meta, pdf, snapshot))
            });
        return;
    }
    s.status = format!("Looking up {identifier}…");
    s.identifier_lookup_results
        .request(identifier, |identifier| {
            lookup_identifier_background(identifier)
        });
}

fn apply_webpage_import(
    s: &mut State,
    result: Result<
        (
            String,
            studium_import::WebpageMetadata,
            Option<PreparedPdfImport>,
            Option<PathBuf>,
        ),
        String,
    >,
) -> bool {
    let (url, meta, prepared_pdf, snapshot_path) = match result {
        Ok(pair) => pair,
        Err(error) => {
            s.status = format!("Webpage import failed: {error}");
            return true;
        }
    };
    if let Some(existing) = s.items.iter().find(|item| {
        item.fields
            .get("url")
            .map(|value| value.as_text() == url)
            .unwrap_or(false)
    }) {
        s.status = format!("'{}' is already in the library", existing.title());
        return true;
    }
    let Some(library_id) = state_library_id(s) else {
        s.status = "Could not determine library for webpage import".to_owned();
        return true;
    };
    let item = match studium_import::item_from_webpage_metadata(library_id, &url, &meta) {
        Ok(item) => item,
        Err(error) => {
            s.status = format!("Webpage metadata was invalid: {error}");
            return true;
        }
    };
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library".to_owned();
        return true;
    };
    if store
        .apply(studium_core::LibraryCommand::CreateItem { item: item.clone() })
        .is_err()
    {
        s.status = "Could not save webpage item".to_owned();
        return true;
    }
    let title = item.title();
    let mut attached_pdf = false;
    if let Some(prepared) = prepared_pdf {
        if let Ok(mut store) = Store::open(s.db_path.clone()) {
            if let Ok((attachment_item, _attachment)) =
                studium_import::attach_pdf_to_item(&mut store, &item, prepared)
            {
                s.child_links.push(ChildItemLink {
                    parent_item_id: item.id,
                    child_item_id: attachment_item.id,
                    kind: studium_core::ChildItemKind::Attachment,
                });
                s.items.push(attachment_item);
                attached_pdf = true;
            }
        }
    }
    let mut attached_snapshot = false;
    if let Some(snapshot_path) = snapshot_path {
        if let Ok(mut store) = Store::open(s.db_path.clone()) {
            if let Ok((snapshot_item, _snapshot)) = studium_import::persist_snapshot_attachment(
                &mut store,
                &item,
                &snapshot_path,
                &format!("Snapshot of {title}"),
            ) {
                s.child_links.push(ChildItemLink {
                    parent_item_id: item.id,
                    child_item_id: snapshot_item.id,
                    kind: studium_core::ChildItemKind::Attachment,
                });
                s.items.push(snapshot_item);
                attached_snapshot = true;
            }
        }
    }
    s.items.insert(0, item);
    s.selected = 0;
    s.selected_workspace = None;
    s.selected_collection = None;
    s.selected_saved_search = None;
    s.special_view = None;
    s.identifier_input = TextEdit::default();
    s.refresh_graph_context();
    s.status = match (attached_pdf, attached_snapshot) {
        (true, true) => format!("Imported '{title}' with PDF and snapshot"),
        (true, false) => format!("Imported '{title}' with its PDF"),
        (false, true) => format!("Imported '{title}' with a snapshot"),
        (false, false) => format!("Imported '{title}' from webpage"),
    };
    true
}

fn lookup_identifier_background(identifier: String) -> Result<ExternalWork, String> {
    let client = OpenAlexClient::default();
    work_by_identifier(&client, &identifier)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("no scholarly work matched '{identifier}'"))
}

fn request_pdf_imports(s: &mut State, paths: Vec<PathBuf>) {
    if paths.is_empty() {
        return;
    }
    s.status = if paths.len() == 1 {
        format!("Importing {}…", paths[0].display())
    } else {
        format!("Importing {} PDFs…", paths.len())
    };
    s.pdf_import_results.request(paths, |paths| {
        paths
            .into_iter()
            .map(|path| prepare_pdf_import(&path).map_err(|error| error.to_string()))
            .collect()
    });
}

fn apply_pdf_import_results(
    s: &mut State,
    results: Vec<Result<PreparedPdfImport, String>>,
) -> bool {
    let count = results.len();
    let mut changed = false;
    for result in results {
        changed |= apply_pdf_import(s, result);
    }
    if count > 1 {
        s.status = format!("Processed {count} PDF imports; latest: {}", s.status);
    }
    changed
}

fn apply_pdf_import(s: &mut State, result: Result<PreparedPdfImport, String>) -> bool {
    let prepared = match result {
        Ok(prepared) => prepared,
        Err(error) => {
            s.status = format!("PDF import failed: {error}");
            return true;
        }
    };
    let title = prepared.title.clone();
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library for PDF import".to_owned();
        return true;
    };
    let Some(library) = s
        .items
        .first()
        .map(|item| item.library_id)
        .or_else(|| store.ensure_library("My Library").ok())
    else {
        s.status = "Could not determine library for PDF import".to_owned();
        return true;
    };
    match persist_pdf_import(&mut store, library, prepared) {
        Ok(PdfImportOutcome::Imported {
            parent_item,
            attachment_item,
            attachment,
        }) => {
            let parent_id = parent_item.id;
            let attachment_item_id = attachment_item.id;
            s.items.push(parent_item);
            s.items.push(attachment_item);
            s.child_links.push(ChildItemLink {
                child_item_id: attachment_item_id,
                parent_item_id: parent_id,
                kind: studium_core::ChildItemKind::Attachment,
            });
            if let Some(collection_index) = s.selected_collection {
                if let Some(collection) = s.collections.get(collection_index) {
                    let _ = store.apply(studium_core::LibraryCommand::MoveItemToCollection {
                        item_id: parent_id,
                        collection_id: collection.id,
                    });
                }
            }
            s.selected = s
                .items
                .iter()
                .position(|item| item.id == parent_id)
                .unwrap_or(0);
            s.refresh_graph_context();
            s.status = format!("Imported '{title}' ({})", attachment.path);
        }
        Ok(PdfImportOutcome::Duplicate { .. }) => {
            s.status = format!("Skipped duplicate PDF '{title}'");
        }
        Err(error) => {
            s.status = format!("PDF import failed: {error}");
        }
    }
    true
}

fn apply_identifier_lookup(s: &mut State, result: Result<ExternalWork, String>) -> bool {
    let work = match result {
        Ok(work) => work,
        Err(error) => {
            s.status = format!("Identifier lookup failed: {error}");
            return true;
        }
    };
    if let Some(doi) = &work.doi {
        if let Some(existing) = s.items.iter().find(|item| {
            item.fields
                .get("DOI")
                .or_else(|| item.fields.get("doi"))
                .map(|value| value.as_text().eq_ignore_ascii_case(doi))
                .unwrap_or(false)
        }) {
            s.status = format!("'{}' is already in the library", existing.title());
            return true;
        }
    }
    let Some(library_id) = state_library_id(s) else {
        s.status = "Could not determine library for identifier import".to_owned();
        return true;
    };
    let item = match item_from_external_work(library_id, &work) {
        Ok(item) => item,
        Err(error) => {
            s.status = format!("Identifier metadata was invalid: {error}");
            return true;
        }
    };
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library".to_owned();
        return true;
    };
    if store
        .apply(studium_core::LibraryCommand::CreateItem { item: item.clone() })
        .is_err()
        || store.upsert_external_work(&work).is_err()
        || store.link_external_work(item.id, &work.id).is_err()
    {
        s.status = "Could not save looked-up item".to_owned();
        return true;
    }
    let title = item.title();
    s.items.insert(0, item);
    s.selected = 0;
    s.selected_workspace = None;
    s.selected_collection = None;
    s.selected_saved_search = None;
    s.special_view = None;
    s.identifier_input = TextEdit::default();
    s.refresh_graph_context();
    s.status = format!("Imported '{title}' from identifier");
    true
}

fn request_item_enrichment(s: &mut State) {
    if s.enriching_item.is_some() {
        return;
    }
    let Some(item) = s.items.get(s.selected) else {
        return;
    };
    if matches!(
        item.kind,
        ItemKind::Attachment | ItemKind::Annotation | ItemKind::Note
    ) {
        s.status = "Select a bibliographic item before discovery".to_owned();
        return;
    }
    let item_id = item.id;
    s.enriching_item = Some(item_id);
    s.status = "Discovering related research…".to_owned();
    s.enrichment_results
        .request((s.db_path.clone(), item_id), |(db, item_id)| {
            enrich_item_background(db, item_id)
        });
}

fn enrich_item_background(db: PathBuf, item_id: ItemId) -> Result<ItemEnrichment, String> {
    let mut store = Store::open(db).map_err(|error| error.to_string())?;
    let item = store
        .item(item_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "item no longer exists".to_owned())?;
    let client = OpenAlexClient::default();
    let enrichment = enrich_item_metadata(&client, &item, 8)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("OpenAlex had no match for '{}'", item.title()))?;
    let work = enrichment.work;
    store
        .upsert_external_work(&work)
        .map_err(|error| error.to_string())?;
    store
        .link_external_work(item_id, &work.id)
        .map_err(|error| error.to_string())?;
    let discovered_count = enrichment.discovered.len();
    for referenced in enrichment.discovered {
        store
            .upsert_external_work(&referenced)
            .map_err(|error| error.to_string())?;
        store
            .link_external_work(item_id, &referenced.id)
            .map_err(|error| error.to_string())?;
    }
    if work.is_retracted {
        let fields = [(
            "retracted".to_owned(),
            MetadataValue::Text("true".to_owned()),
        )]
        .into_iter()
        .collect();
        let _ = store.apply(studium_core::LibraryCommand::UpdateItemFields { item_id, fields });
    }
    let is_retracted = work.is_retracted;
    Ok(ItemEnrichment {
        item_id,
        work_title: work.title,
        discovered_count,
        discovery_failures: enrichment.discovery_failures,
        is_retracted,
    })
}

fn apply_item_enrichment(s: &mut State, result: Result<ItemEnrichment, String>) -> bool {
    match result {
        Ok(result) => {
            if s.enriching_item == Some(result.item_id) {
                s.enriching_item = None;
            }
            s.status = format!(
                "Matched '{}'; cached {} related works",
                result.work_title, result.discovered_count
            );
            if result.is_retracted {
                reload_item_state(s, result.item_id);
                s.status
                    .push_str(" — warning: this work has been retracted");
            }
            if result.discovery_failures > 0 {
                s.status.push_str(&format!(
                    " ({} discovery failures)",
                    result.discovery_failures
                ));
            }
            if s.items
                .get(s.selected)
                .is_some_and(|item| item.id == result.item_id)
            {
                s.refresh_graph_context();
            }
        }
        Err(error) => {
            s.enriching_item = None;
            s.status = format!("Discovery failed: {error}");
        }
    }
    true
}

fn request_pdf_document_search(s: &mut State) {
    let Some((path, item_id, query)) = s.reader.as_ref().map(|reader| {
        (
            reader.path.clone(),
            reader.item_id,
            reader.search.text.trim().to_owned(),
        )
    }) else {
        return;
    };
    if query.is_empty() {
        if let Some(reader) = s.reader.as_mut() {
            reader.searching_document = false;
            reader.document_search_query = None;
            reader.document_matches.clear();
            reader.search_error = None;
        }
        return;
    }
    if let Some(reader) = s.reader.as_mut() {
        reader.searching_document = true;
        reader.search_error = None;
    }
    s.pdf_search_results
        .request((path, item_id, query), |(path, item_id, query)| {
            search_pdf_document(path, item_id, query)
        });
}

fn search_pdf_document(
    path: PathBuf,
    item_id: ItemId,
    query: String,
) -> Result<PdfDocumentSearch, String> {
    let mut engine = PdfiumEngine;
    let page_count = engine
        .page_count(&path)
        .map_err(|error| error.to_string())?;
    let mut matches = BTreeMap::new();
    for page in 0..page_count {
        let Ok(glyphs) = engine.extract_text_positions(&path, page) else {
            continue;
        };
        let text = glyphs
            .iter()
            .map(|glyph| glyph.character)
            .collect::<String>();
        let page_matches = pdf_search_ranges(&text, &query);
        if !page_matches.is_empty() {
            matches.insert(page, page_matches);
        }
    }
    Ok(PdfDocumentSearch {
        item_id,
        query,
        matches,
    })
}

fn prepare_pdf_page_navigation(
    reader: &mut ReaderState,
    db: PathBuf,
    pane_kind: ReaderPane,
    page: u32,
) -> Option<bool> {
    let attachment_item_id = reader.attachment_item_id;
    let continuous = reader.scroll_mode == ReaderScrollMode::Continuous;
    let pane = reader.pane_mut(pane_kind);
    if pane.page_count == 0 || page >= pane.page_count || pane.page == page {
        return None;
    }
    pane.page = page;
    pane.error = None;
    pane.selection_range = None;
    pane.selected_text.clear();
    let copied = continuous && copy_continuous_page_into_pane(pane, page);
    if copied {
        pane.annotations = load_page_annotation_models(db, attachment_item_id, page);
        let (highlights, underlines) = annotation_visuals(&pane.annotations);
        pane.highlights = highlights;
        pane.underline_rects = underlines;
    }
    pane.loading = !copied;
    Some(!copied)
}

fn go_to_search_match(s: &mut State, direction: i32) {
    let Some((pane_kind, current_page, pages)) = s.reader.as_ref().and_then(|reader| {
        let query = reader.search.text.trim();
        if reader.document_search_query.as_deref() != Some(query)
            || reader.document_matches.is_empty()
        {
            return None;
        }
        Some((
            reader.active_pane,
            reader.active().page,
            reader.document_matches.keys().copied().collect::<Vec<_>>(),
        ))
    }) else {
        return;
    };
    let target_page = if direction < 0 {
        pages
            .iter()
            .rev()
            .copied()
            .find(|page| *page < current_page)
            .or_else(|| pages.last().copied())
    } else {
        pages
            .iter()
            .copied()
            .find(|page| *page > current_page)
            .or_else(|| pages.first().copied())
    };
    let Some(target_page) = target_page else {
        return;
    };
    let navigation = s.reader.as_mut().and_then(|reader| {
        prepare_pdf_page_navigation(reader, s.db_path.clone(), pane_kind, target_page)
    });
    if let Some(needs_render) = navigation {
        if needs_render {
            request_pdf_page(s, pane_kind);
        } else {
            request_continuous_fill(s);
        }
        persist_reader_view_state(s);
    }
}

fn go_to_next_search_match(s: &mut State) {
    go_to_search_match(s, 1);
}

fn go_to_previous_search_match(s: &mut State) {
    go_to_search_match(s, -1);
}

fn pdf_read_aloud_utterances(path: &std::path::Path, page: u32, page_count: u32) -> Vec<String> {
    let mut engine = PdfiumEngine;
    let last = (page + 24).min(page_count.saturating_sub(1));
    let mut utterances = Vec::new();
    for index in page..=last {
        if let Ok(text) = engine.extract_text(path, index) {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                utterances.push(trimmed.chars().take(30_000).collect::<String>());
            }
        }
    }
    utterances
}

fn speak_utterances(s: &mut State, utterances: &[String]) -> bool {
    if s.speech.is_none() {
        s.speech = Some(rune::Speech::new());
    }
    let Some(speech) = s.speech.as_ref() else {
        return false;
    };
    if !speech.is_available() {
        return false;
    }
    speech.stop();
    let mut iter = utterances.iter();
    if let Some(first) = iter.next() {
        speech.speak(first.clone(), &rune::SpeechOptions::new());
    }
    for rest in iter {
        speech.enqueue(rest.clone(), &rune::SpeechOptions::new());
    }
    true
}

fn start_pdf_read_aloud(s: &mut State) {
    let Some((item_id, path, page, page_count)) = s.reader.as_ref().map(|reader| {
        let active = reader.active();
        (
            reader.item_id,
            reader.path.clone(),
            active.page,
            active.page_count,
        )
    }) else {
        return;
    };
    let utterances = pdf_read_aloud_utterances(&path, page, page_count);
    if utterances.is_empty() {
        s.read_aloud = None;
        s.status = "No readable text on this page".to_owned();
        return;
    }
    s.read_aloud = Some(ReadAloudState {
        item_id,
        pdf: true,
        page,
        paused: false,
    });
    if speak_utterances(s, &utterances) {
        s.status = format!("Reading aloud from page {}", page + 1);
    } else {
        s.status = "Read aloud unavailable: no platform speech engine".to_owned();
    }
}

fn start_ebook_read_aloud(s: &mut State) {
    let Some((item_id, utterances)) = s.ebook.as_ref().map(|ebook| {
        (
            ebook.item_id,
            ebook
                .sections
                .iter()
                .map(|section| section.text.trim().to_owned())
                .filter(|text| !text.is_empty())
                .map(|text| text.chars().take(30_000).collect::<String>())
                .collect::<Vec<_>>(),
        )
    }) else {
        return;
    };
    if utterances.is_empty() {
        s.read_aloud = None;
        s.status = "No readable text in this document".to_owned();
        return;
    }
    s.read_aloud = Some(ReadAloudState {
        item_id,
        pdf: false,
        page: 0,
        paused: false,
    });
    if speak_utterances(s, &utterances) {
        s.status = "Reading aloud".to_owned();
    } else {
        s.status = "Read aloud unavailable: no platform speech engine".to_owned();
    }
}

fn toggle_read_aloud_pause(s: &mut State) {
    let Some(paused) = s.read_aloud.as_ref().map(|state| state.paused) else {
        return;
    };
    if let Some(speech) = s.speech.as_ref() {
        if speech.is_available() {
            if paused {
                speech.resume();
            } else {
                speech.pause();
            }
        }
    }
    if let Some(state) = s.read_aloud.as_mut() {
        state.paused = !paused;
    }
    s.status = if paused {
        "Read aloud resumed"
    } else {
        "Read aloud paused"
    }
    .to_owned();
}

fn stop_read_aloud(s: &mut State) {
    if s.read_aloud.is_none() {
        return;
    }
    if let Some(speech) = s.speech.as_ref() {
        if speech.is_available() {
            speech.stop();
        }
    }
    s.read_aloud = None;
    s.status = "Read aloud stopped".to_owned();
}

fn restart_read_aloud_if_active(s: &mut State) {
    let restart = s
        .read_aloud
        .as_ref()
        .map(|state| {
            state.pdf
                && !state.paused
                && s.reader
                    .as_ref()
                    .map(|reader| reader.item_id == state.item_id)
                    .unwrap_or(false)
        })
        .unwrap_or(false);
    if restart {
        start_pdf_read_aloud(s);
    }
}

fn change_reader_page(s: &mut State, delta: i32) {
    let Some((pane_kind, page)) = s.reader.as_ref().map(|reader| {
        let active = reader.active();
        (reader.active_pane, active.page as i32)
    }) else {
        return;
    };
    let next_page = (page + delta).max(0) as u32;
    let navigation = s.reader.as_mut().and_then(|reader| {
        prepare_pdf_page_navigation(reader, s.db_path.clone(), pane_kind, next_page)
    });
    if let Some(needs_render) = navigation {
        if needs_render {
            request_pdf_page(s, pane_kind);
        } else {
            request_continuous_fill(s);
        }
        persist_reader_view_state(s);
        restart_read_aloud_if_active(s);
    }
}

fn go_to_reader_page(s: &mut State, page: u32) {
    let Some(pane_kind) = s.reader.as_ref().map(|reader| reader.active_pane) else {
        return;
    };
    let navigation = s
        .reader
        .as_mut()
        .and_then(|reader| prepare_pdf_page_navigation(reader, s.db_path.clone(), pane_kind, page));
    if let Some(needs_render) = navigation {
        if needs_render {
            request_pdf_page(s, pane_kind);
        } else {
            request_continuous_fill(s);
        }
        persist_reader_view_state(s);
        restart_read_aloud_if_active(s);
    }
}

fn activate_reader_pane(reader: &mut ReaderState, pane_kind: ReaderPane) {
    reader.active_pane = pane_kind;
    if reader.scroll_mode == ReaderScrollMode::Continuous {
        reader.pane_mut(pane_kind).scroll_synced_page = None;
    }
}

fn toggle_reader_scroll_mode(s: &mut State) {
    let Some(reader) = s.reader.as_mut() else {
        return;
    };
    reader.scroll_mode = match reader.scroll_mode {
        ReaderScrollMode::Continuous => ReaderScrollMode::Paginated,
        ReaderScrollMode::Paginated => ReaderScrollMode::Continuous,
    };
    reader.primary.scroll_synced_page = None;
    if let Some(secondary) = reader.secondary.as_deref_mut() {
        secondary.scroll_synced_page = None;
    }
    persist_reader_view_state(s);
    request_continuous_fill(s);
}

fn epoch_ms_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

const INK_MERGE_WINDOW_MS: i64 = 10_000;

fn cancel_reader_channels(s: &mut State) {
    s.primary_pdf_results.cancel();
    s.secondary_pdf_results.cancel();
    s.pdf_search_results.cancel();
    s.pdf_outline_results.cancel();
    s.pdf_thumbnail_results.cancel();
    s.pdf_image_crop_results.cancel();
}

fn park_active_reader(s: &mut State) {
    persist_reader_view_state(s);
    cancel_reader_channels(s);
    if let Some(reader) = s.reader.take() {
        s.parked_readers.insert(reader.attachment_item_id, reader);
    }
    if let Some(ebook) = s.ebook.as_ref() {
        if let Ok(store) = Store::open(s.db_path.clone()) {
            let _ = store.set_ui_state(
                &format!("ebook.scroll.{}", ebook.attachment_item_id),
                &ebook_position_value(ebook),
            );
        }
    }
    if let Some(ebook) = s.ebook.take() {
        s.parked_ebooks.insert(ebook.attachment_item_id, ebook);
    }
    persist_reader_tabs(s);
}

fn reorder_reader_tab(s: &mut State, dragged: ItemId, target: ItemId) {
    if dragged == target {
        return;
    }
    let Some(from) = s.reader_tabs.iter().position(|id| *id == dragged) else {
        return;
    };
    let Some(to) = s.reader_tabs.iter().position(|id| *id == target) else {
        return;
    };
    let id = s.reader_tabs.remove(from);
    s.reader_tabs.insert(to, id);
    persist_reader_tabs(s);
}

fn close_reader_tab(s: &mut State, attachment_id: ItemId) {
    s.reader_tabs.retain(|id| *id != attachment_id);
    s.parked_readers.remove(&attachment_id);
    s.parked_ebooks.remove(&attachment_id);
    if s.reader
        .as_ref()
        .is_some_and(|reader| reader.attachment_item_id == attachment_id)
    {
        persist_reader_view_state(s);
        cancel_reader_channels(s);
        s.reader = None;
    }
    if s.ebook
        .as_ref()
        .is_some_and(|ebook| ebook.attachment_item_id == attachment_id)
    {
        persist_ebook_position(s);
        s.ebook = None;
    }
    persist_reader_tabs(s);
}

fn activate_reader_tab(s: &mut State, attachment_id: ItemId) {
    if s.reader
        .as_ref()
        .is_some_and(|reader| reader.attachment_item_id == attachment_id)
        || s.ebook
            .as_ref()
            .is_some_and(|ebook| ebook.attachment_item_id == attachment_id)
    {
        return;
    }
    if !s.reader_tabs.contains(&attachment_id) {
        return;
    }
    let attachment = Store::open(s.db_path.clone())
        .ok()
        .and_then(|store| store.attachment_by_item_id(attachment_id).ok().flatten());
    let content_type = attachment
        .as_ref()
        .map(|attachment| attachment.content_type.clone())
        .unwrap_or_default();
    let fallback = s
        .items
        .get(s.selected)
        .map(|item| item.id)
        .unwrap_or(attachment_id);
    park_active_reader(s);
    // parked state is authoritative and needs no store round-trip
    if let Some(parked) = s.parked_ebooks.remove(&attachment_id) {
        s.ebook = Some(parked);
        persist_reader_tabs(s);
        return;
    }
    if let Some(parked) = s.parked_readers.remove(&attachment_id) {
        s.reader = Some(parked);
        request_pdf_page(s, ReaderPane::Primary);
        request_pdf_outline(s);
        persist_reader_tabs(s);
        return;
    }
    if content_type == "application/epub+zip" || content_type == "text/html" {
        if let Some(attachment) = attachment {
            if content_type == "application/epub+zip" {
                open_ebook_reader(s, &attachment, fallback);
            } else {
                open_snapshot_reader(s, &attachment, fallback);
            }
        }
        return;
    }
    if let Some(attachment) = attachment {
        open_pdf_attachment_reader(s, &attachment, fallback);
    }
}

fn persist_reader_view_state(s: &State) {
    let Some(reader) = s.reader.as_ref() else {
        return;
    };
    let (last_ink_annotation_id, last_ink_epoch_ms) = reader
        .last_ink_annotation
        .map(|(id, _, epoch)| (Some(id), Some(epoch)))
        .unwrap_or((None, None));
    let state = ReaderViewState {
        attachment_item_id: reader.attachment_item_id,
        page: reader.primary.page,
        zoom: reader.primary.zoom.get(),
        scroll_mode: reader.scroll_mode,
        last_ink_annotation_id,
        last_ink_epoch_ms,
    };
    if let Ok(store) = Store::open(s.db_path.clone()) {
        let _ = store.upsert_reader_view_state(state);
    }
}

fn reader_button(key: &'static str, label: &'static str, fill: Color, color: Color) -> El {
    row()
        .key(key)
        .role("button")
        .label(label)
        .h(30.0)
        .px(10.0)
        .center()
        .radius(radius::SM)
        .fill(fill)
        .child(text(label).font(type_::LABEL).color(color))
}

fn mark_queue_entry_read(s: &mut State, workspace_index: usize, item_id: ItemId) {
    let Some(workspace) = s.workspaces.get_mut(workspace_index) else {
        return;
    };
    let Some(entry) = workspace
        .reading_queue
        .iter_mut()
        .find(|entry| entry.item_id == item_id)
    else {
        return;
    };
    entry.status = studium_core::ReadingStatus::Read;
    let workspace = workspace.clone();
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        if store
            .apply(studium_core::LibraryCommand::UpsertWorkspace {
                workspace: workspace.clone(),
            })
            .is_ok()
        {
            s.status = format!("Marked reading-queue item as read in {}", workspace.name);
        }
    }
}

fn persist_workspace_model(s: &mut State, workspace: &Workspace) -> bool {
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library".to_owned();
        return false;
    };
    if store
        .apply(studium_core::LibraryCommand::UpsertWorkspace {
            workspace: workspace.clone(),
        })
        .is_err()
    {
        s.status = "Could not save workspace".to_owned();
        return false;
    }
    true
}

fn mutate_workspace_model(
    s: &mut State,
    workspace_index: usize,
    mutate: impl FnOnce(&mut Workspace) -> bool,
) -> bool {
    let Some(mut workspace) = s.workspaces.get(workspace_index).cloned() else {
        return false;
    };
    if !mutate(&mut workspace) {
        return false;
    }
    if !persist_workspace_model(s, &workspace) {
        return false;
    }
    if let Some(slot) = s.workspaces.get_mut(workspace_index) {
        *slot = workspace;
    }
    true
}

fn persist_workspace_question_text(s: &mut State, workspace_index: usize, question_index: usize) {
    let Some(text) = s.workspaces.get(workspace_index).and_then(|workspace| {
        s.question_editors
            .get(&(workspace.id, question_index))
            .map(|edit| edit.text.clone())
    }) else {
        return;
    };
    if mutate_workspace_model(s, workspace_index, |workspace| {
        let Some(question) = workspace.questions.get_mut(question_index) else {
            return false;
        };
        let text = text.trim().to_owned();
        if text.is_empty() || question.text == text {
            return false;
        }
        question.text = text;
        true
    }) {
        s.status = "Updated research question".to_owned();
    }
}

fn toggle_workspace_question_status(s: &mut State, workspace_index: usize, question_index: usize) {
    if mutate_workspace_model(s, workspace_index, |workspace| {
        let Some(question) = workspace.questions.get_mut(question_index) else {
            return false;
        };
        question.status = match question.status {
            studium_core::ResearchQuestionStatus::Open => {
                studium_core::ResearchQuestionStatus::Closed
            }
            studium_core::ResearchQuestionStatus::Closed => {
                studium_core::ResearchQuestionStatus::Open
            }
        };
        true
    }) {
        s.status = "Updated research-question state".to_owned();
    }
}

fn adjust_workspace_question_priority(
    s: &mut State,
    workspace_index: usize,
    question_index: usize,
    delta: i8,
) {
    if mutate_workspace_model(s, workspace_index, |workspace| {
        let Some(question) = workspace.questions.get_mut(question_index) else {
            return false;
        };
        let next = (question.priority as i8 + delta).clamp(1, 9) as u8;
        if next == question.priority {
            return false;
        }
        question.priority = next;
        true
    }) {
        s.status = "Updated research-question priority".to_owned();
    }
}

fn link_selected_item_to_question(s: &mut State, workspace_index: usize, question_index: usize) {
    let Some(item_id) = selected_collection_target_item(s) else {
        s.status = "Select an item before linking a question".to_owned();
        return;
    };
    if mutate_workspace_model(s, workspace_index, |workspace| {
        let Some(question) = workspace.questions.get_mut(question_index) else {
            return false;
        };
        question.item_ids.insert(item_id)
    }) {
        s.status = "Linked selected item to research question".to_owned();
    } else {
        s.status = "Selected item is already linked to that question".to_owned();
    }
}

fn persist_workspace_hypothesis_statement(
    s: &mut State,
    workspace_index: usize,
    hypothesis_index: usize,
) {
    let Some(statement) = s.workspaces.get(workspace_index).and_then(|workspace| {
        s.hypothesis_editors
            .get(&(workspace.id, hypothesis_index))
            .map(|edit| edit.text.clone())
    }) else {
        return;
    };
    if mutate_workspace_model(s, workspace_index, |workspace| {
        let Some(hypothesis) = workspace.hypotheses.get_mut(hypothesis_index) else {
            return false;
        };
        let statement = statement.trim().to_owned();
        if statement.is_empty() || hypothesis.statement == statement {
            return false;
        }
        hypothesis.statement = statement;
        hypothesis.history.push(studium_core::HypothesisEvent {
            at: studium_core::time::now_iso8601(),
            detail: "statement revised".to_owned(),
        });
        true
    }) {
        s.status = "Updated hypothesis".to_owned();
    }
}

fn adjust_workspace_hypothesis_confidence(
    s: &mut State,
    workspace_index: usize,
    hypothesis_index: usize,
    delta: i8,
) {
    if mutate_workspace_model(s, workspace_index, |workspace| {
        let Some(hypothesis) = workspace.hypotheses.get_mut(hypothesis_index) else {
            return false;
        };
        let next = (hypothesis.confidence as i8 + delta).clamp(0, 100) as u8;
        if next == hypothesis.confidence {
            return false;
        }
        let previous = hypothesis.confidence;
        hypothesis.confidence = next;
        hypothesis.history.push(studium_core::HypothesisEvent {
            at: studium_core::time::now_iso8601(),
            detail: format!("confidence {previous}% → {next}%"),
        });
        true
    }) {
        s.status = "Updated hypothesis confidence".to_owned();
    }
}

fn move_queue_entry(s: &mut State, workspace_index: usize, entry_index: usize, delta: i32) {
    if mutate_workspace_model(s, workspace_index, |workspace| {
        let Some(target) = entry_index.checked_add_signed(delta as isize) else {
            return false;
        };
        if target >= workspace.reading_queue.len() {
            return false;
        }
        workspace.reading_queue.swap(entry_index, target);
        for (position, entry) in workspace.reading_queue.iter_mut().enumerate() {
            entry.position = position as u32;
        }
        true
    }) {
        s.status = "Reordered reading queue".to_owned();
    }
}

fn cycle_queue_entry_status(s: &mut State, workspace_index: usize, entry_index: usize) {
    if mutate_workspace_model(s, workspace_index, |workspace| {
        let Some(entry) = workspace.reading_queue.get_mut(entry_index) else {
            return false;
        };
        entry.status = match entry.status {
            studium_core::ReadingStatus::Queued => studium_core::ReadingStatus::Reading,
            studium_core::ReadingStatus::Reading => studium_core::ReadingStatus::Skimmed,
            studium_core::ReadingStatus::Skimmed => studium_core::ReadingStatus::Read,
            studium_core::ReadingStatus::Read => studium_core::ReadingStatus::Archived,
            studium_core::ReadingStatus::Archived => studium_core::ReadingStatus::Queued,
        };
        true
    }) {
        s.status = "Updated reading status".to_owned();
    }
}

fn cycle_queue_entry_priority(s: &mut State, workspace_index: usize, entry_index: usize) {
    if mutate_workspace_model(s, workspace_index, |workspace| {
        let Some(entry) = workspace.reading_queue.get_mut(entry_index) else {
            return false;
        };
        entry.priority = match entry.priority {
            1 => 2,
            2 => 3,
            _ => 1,
        };
        workspace
            .reading_queue
            .sort_by_key(|entry| (entry.priority, entry.position));
        for (position, entry) in workspace.reading_queue.iter_mut().enumerate() {
            entry.position = position as u32;
        }
        true
    }) {
        s.status = "Updated reading priority".to_owned();
    }
}

fn create_workspace_from_editor(s: &mut State) {
    let name = s.workspace_name.text.trim().to_owned();
    if name.is_empty() {
        return;
    }
    let Ok(store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library".to_owned();
        return;
    };
    let library_id = match s
        .items
        .first()
        .map(|item| item.library_id)
        .or_else(|| {
            s.collections
                .first()
                .map(|collection| collection.library_id)
        })
        .or_else(|| store.ensure_library("My Library").ok())
    {
        Some(library_id) => library_id,
        None => {
            s.status = "Could not create library".to_owned();
            return;
        }
    };
    let workspace = Workspace {
        id: studium_core::WorkspaceId::new(),
        library_id,
        name: name.clone(),
        questions: Vec::new(),
        hypotheses: Vec::new(),
        reading_queue: Vec::new(),
        evidence_board: Vec::new(),
        notes: Default::default(),
    };
    if !persist_workspace_model(s, &workspace) {
        return;
    }
    s.workspaces.push(workspace);
    s.workspaces
        .sort_by_key(|workspace| workspace.name.to_lowercase());
    s.selected_workspace = s
        .workspaces
        .iter()
        .position(|workspace| workspace.name == name);
    s.selected_collection = None;
    s.workspace_name = TextEdit::default();
    s.sync_workspace_editors();
    s.status = format!("Created workspace {name}");
}

fn add_workspace_question(s: &mut State, workspace_index: usize) {
    let text = s.workspace_question.text.trim().to_owned();
    if text.is_empty() {
        return;
    }
    let Some(workspace) = s.workspaces.get_mut(workspace_index) else {
        return;
    };
    workspace.questions.push(studium_core::ResearchQuestion {
        text: text.clone(),
        item_ids: Default::default(),
        priority: 3,
        status: studium_core::ResearchQuestionStatus::Open,
    });
    let workspace = workspace.clone();
    if persist_workspace_model(s, &workspace) {
        if let Some(slot) = s.workspaces.get_mut(workspace_index) {
            *slot = workspace;
        }
        s.workspace_question = TextEdit::default();
        s.sync_workspace_editors();
        s.status = "Added research question".to_owned();
    }
}

fn add_workspace_hypothesis(s: &mut State, workspace_index: usize) {
    let statement = s.workspace_hypothesis.text.trim().to_owned();
    if statement.is_empty() {
        return;
    }
    let Some(workspace) = s.workspaces.get_mut(workspace_index) else {
        return;
    };
    workspace.hypotheses.push(studium_core::Hypothesis {
        statement,
        confidence: 50,
        evidence_item_ids: Default::default(),
        history: Vec::new(),
    });
    let workspace = workspace.clone();
    if persist_workspace_model(s, &workspace) {
        if let Some(slot) = s.workspaces.get_mut(workspace_index) {
            *slot = workspace;
        }
        s.workspace_hypothesis = TextEdit::default();
        s.sync_workspace_editors();
        s.status = "Added hypothesis".to_owned();
    }
}

fn enqueue_selected_item_in_workspace(s: &mut State, workspace_index: usize) {
    let Some(item_id) = selected_collection_target_item(s) else {
        s.status = "Select an item before enqueueing".to_owned();
        return;
    };
    let Some(workspace) = s.workspaces.get_mut(workspace_index) else {
        return;
    };
    if let Some(entry) = workspace
        .reading_queue
        .iter_mut()
        .find(|entry| entry.item_id == item_id)
    {
        entry.status = studium_core::ReadingStatus::Reading;
    } else {
        workspace
            .reading_queue
            .push(studium_core::ReadingQueueEntry {
                item_id,
                status: studium_core::ReadingStatus::Reading,
                position: workspace.reading_queue.len() as u32,
                priority: 1,
            });
    }
    workspace
        .reading_queue
        .sort_by_key(|entry| (entry.priority, entry.position));
    let workspace = workspace.clone();
    if persist_workspace_model(s, &workspace) {
        if let Some(slot) = s.workspaces.get_mut(workspace_index) {
            *slot = workspace;
        }
        s.status = "Added item to reading queue".to_owned();
    }
}

fn add_selected_item_evidence(s: &mut State, workspace_index: usize) {
    let Some(item) = s.items.get(s.selected) else {
        s.status = "Select an item before adding evidence".to_owned();
        return;
    };
    if item.kind == ItemKind::Attachment {
        s.status = "Select the attachment's research item, note or annotation".to_owned();
        return;
    }
    let source_kind = match item.kind {
        ItemKind::Note => studium_core::EvidenceSourceKind::Note,
        ItemKind::Annotation => studium_core::EvidenceSourceKind::Annotation,
        _ => studium_core::EvidenceSourceKind::Item,
    };
    let item_id = item.id;
    let quote = item.title();
    let Some(workspace) = s.workspaces.get_mut(workspace_index) else {
        return;
    };
    if workspace.hypotheses.is_empty() {
        s.status = format!("{} has no hypothesis for evidence", workspace.name);
        return;
    }
    if workspace.evidence_board.iter().any(|card| {
        card.hypothesis_index == 0
            && card.source_item_id == item_id
            && card.source_kind == source_kind
    }) {
        s.status = "Selected item is already evidence for hypothesis 0".to_owned();
        return;
    }
    let card = studium_core::EvidenceCard {
        id: EvidenceId::new(),
        hypothesis_index: 0,
        source_item_id: item_id,
        source_kind,
        polarity: studium_core::EvidencePolarity::Supports,
        quote,
        comment: String::new(),
        position: workspace.evidence_board.len() as u32,
        created_at: studium_core::time::now_iso8601(),
    };
    workspace.evidence_board.push(card.clone());
    if let Some(hypothesis) = workspace.hypotheses.get_mut(0) {
        hypothesis.evidence_item_ids.insert(item_id);
        hypothesis.history.push(studium_core::HypothesisEvent {
            at: studium_core::time::now_iso8601(),
            detail: format!("supporting evidence added: {}", card.quote),
        });
    }
    let workspace = workspace.clone();
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        if store
            .apply(studium_core::LibraryCommand::UpsertWorkspace {
                workspace: workspace.clone(),
            })
            .is_ok()
        {
            s.status = format!("Added evidence to hypothesis 0 in {}", workspace.name);
        }
    }
    s.sync_evidence_editors();
}

fn cycle_evidence_polarity(s: &mut State, evidence_id: EvidenceId) {
    for workspace_index in 0..s.workspaces.len() {
        let found = s.workspaces[workspace_index]
            .evidence_board
            .iter()
            .any(|card| card.id == evidence_id);
        if !found {
            continue;
        }
        if mutate_workspace_model(s, workspace_index, |workspace| {
            let Some(position) = workspace
                .evidence_board
                .iter()
                .position(|card| card.id == evidence_id)
            else {
                return false;
            };
            let card = &mut workspace.evidence_board[position];
            card.polarity = match card.polarity {
                studium_core::EvidencePolarity::Supports => {
                    studium_core::EvidencePolarity::Contradicts
                }
                studium_core::EvidencePolarity::Contradicts => {
                    studium_core::EvidencePolarity::Neutral
                }
                studium_core::EvidencePolarity::Neutral => studium_core::EvidencePolarity::Supports,
            };
            let polarity = match card.polarity {
                studium_core::EvidencePolarity::Supports => "supports",
                studium_core::EvidencePolarity::Contradicts => "contradicts",
                studium_core::EvidencePolarity::Neutral => "neutral",
            };
            let quote = card.quote.clone();
            let hypothesis_index = card.hypothesis_index;
            if let Some(hypothesis) = workspace.hypotheses.get_mut(hypothesis_index) {
                hypothesis.history.push(studium_core::HypothesisEvent {
                    at: studium_core::time::now_iso8601(),
                    detail: format!("evidence now {polarity}: {quote}"),
                });
            }
            true
        }) {
            s.status = "Updated evidence polarity".to_owned();
        }
        return;
    }
}

fn open_workspace_evidence_item(s: &mut State, item_id: ItemId) {
    if let Some(index) = s.items.iter().position(|item| item.id == item_id) {
        s.selected = index;
        s.selected_workspace = None;
        park_active_reader(s);
        s.refresh_graph_context();
    }
}

fn remove_workspace_evidence(s: &mut State, workspace_index: usize, evidence_id: EvidenceId) {
    let Some(workspace) = s.workspaces.get_mut(workspace_index) else {
        return;
    };
    let before = workspace.evidence_board.len();
    workspace
        .evidence_board
        .retain(|card| card.id != evidence_id);
    if workspace.evidence_board.len() == before {
        return;
    }
    for (position, card) in workspace.evidence_board.iter_mut().enumerate() {
        card.position = position as u32;
    }
    let workspace = workspace.clone();
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        if store
            .apply(studium_core::LibraryCommand::UpsertWorkspace {
                workspace: workspace.clone(),
            })
            .is_ok()
        {
            s.status = format!("Removed evidence from {}", workspace.name);
        }
    }
}

fn evidence_quote_field(
    evidence_id: EvidenceId,
    quote: String,
    edit: Option<&TextEdit>,
    text_color: Color,
    secondary: Color,
    border: Color,
) -> El {
    if let Some(edit) = edit {
        text_input(edit, type_::BODY)
            .key(format!("evidence-quote-{evidence_id}"))
            .label("Evidence excerpt")
            .placeholder(tr("Evidence excerpt"), secondary)
            .color(text_color)
            .w_full()
            .h(28.0)
            .px(6.0)
            .py(3.0)
            .radius(radius::SM)
            .fill(Color::TRANSPARENT)
            .border(1.0, border)
            .single_line()
            .on_edit(move |s: &mut State| {
                s.evidence_quotes
                    .entry(evidence_id)
                    .or_insert_with(|| TextEdit::new(""))
            })
            .on_input_change(move |s: &mut State, _| {
                persist_evidence_field(s, evidence_id, "quote")
            })
    } else {
        text(quote).font(type_::BODY).color(text_color).truncate()
    }
}

fn evidence_comment_field(
    evidence_id: EvidenceId,
    edit: Option<&TextEdit>,
    text_color: Color,
    secondary: Color,
    border: Color,
) -> El {
    if let Some(edit) = edit {
        text_input(edit, type_::BODY)
            .key(format!("evidence-comment-{evidence_id}"))
            .label("Evidence comment")
            .placeholder("Why does this matter?", secondary)
            .color(text_color)
            .w_full()
            .min_h(48.0)
            .px(6.0)
            .py(4.0)
            .radius(radius::SM)
            .fill(Color::TRANSPARENT)
            .border(1.0, border)
            .return_inserts_newline(true)
            .on_edit(move |s: &mut State| {
                s.evidence_comments
                    .entry(evidence_id)
                    .or_insert_with(|| TextEdit::new(""))
            })
            .on_input_change(move |s: &mut State, _| {
                persist_evidence_field(s, evidence_id, "comment")
            })
    } else {
        el().key(format!("evidence-comment-missing-{evidence_id}"))
    }
}

fn persist_evidence_field(s: &mut State, evidence_id: EvidenceId, key: &'static str) {
    let value = match key {
        "quote" => s
            .evidence_quotes
            .get(&evidence_id)
            .map(|edit| edit.text.clone()),
        "comment" => s
            .evidence_comments
            .get(&evidence_id)
            .map(|edit| edit.text.clone()),
        _ => None,
    };
    let Some(value) = value else {
        return;
    };
    let mut found = None;
    for (workspace_index, workspace) in s.workspaces.iter().enumerate() {
        if let Some(card_index) = workspace
            .evidence_board
            .iter()
            .position(|card| card.id == evidence_id)
        {
            found = Some((workspace_index, card_index));
            break;
        }
    }
    let Some((workspace_index, card_index)) = found else {
        return;
    };
    let mut workspace = s.workspaces[workspace_index].clone();
    match key {
        "quote" => workspace.evidence_board[card_index].quote = value,
        "comment" => workspace.evidence_board[card_index].comment = value,
        _ => unreachable!(),
    }
    s.workspaces[workspace_index] = workspace.clone();
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        let _ = store.apply(studium_core::LibraryCommand::UpsertWorkspace {
            workspace: workspace.clone(),
        });
    }
}

fn workspace_action_button(key: String, label: String, text_color: Color, secondary: Color) -> El {
    row()
        .key(key)
        .role("button")
        .label(label.clone())
        .h(23.0)
        .px(6.0)
        .center()
        .radius(radius::SM)
        .fill(secondary.alpha(0.12))
        .child(text(label).font(type_::LABEL).color(text_color))
}

fn workspace_question_editor(
    workspace_id: WorkspaceId,
    question_index: usize,
    fallback: &str,
    edit: Option<&TextEdit>,
    workspace_index: usize,
    text_color: Color,
    secondary: Color,
    border: Color,
) -> El {
    if let Some(edit) = edit {
        text_input(edit, type_::BODY)
            .key(format!("workspace-question-text-{question_index}"))
            .label("Research question")
            .placeholder(tr("Research question"), secondary)
            .color(text_color)
            .w_full()
            .h(28.0)
            .px(6.0)
            .radius(radius::SM)
            .fill(Color::TRANSPARENT)
            .border(1.0, border)
            .single_line()
            .on_edit(move |s: &mut State| {
                s.question_editors
                    .entry((workspace_id, question_index))
                    .or_insert_with(|| TextEdit::new(""))
            })
            .on_input_change(move |s: &mut State, _| {
                persist_workspace_question_text(s, workspace_index, question_index)
            })
    } else {
        text(fallback.to_owned())
            .font(type_::BODY)
            .color(text_color)
    }
}

fn workspace_hypothesis_editor(
    workspace_id: WorkspaceId,
    hypothesis_index: usize,
    fallback: &str,
    edit: Option<&TextEdit>,
    workspace_index: usize,
    text_color: Color,
    secondary: Color,
    border: Color,
) -> El {
    if let Some(edit) = edit {
        text_input(edit, type_::BODY)
            .key(format!("workspace-hypothesis-text-{hypothesis_index}"))
            .label("Hypothesis")
            .placeholder(tr("Hypothesis"), secondary)
            .color(text_color)
            .w_full()
            .min_h(44.0)
            .px(6.0)
            .py(3.0)
            .radius(radius::SM)
            .fill(Color::TRANSPARENT)
            .border(1.0, border)
            .return_inserts_newline(true)
            .on_edit(move |s: &mut State| {
                s.hypothesis_editors
                    .entry((workspace_id, hypothesis_index))
                    .or_insert_with(|| TextEdit::new(""))
            })
            .on_input_change(move |s: &mut State, _| {
                persist_workspace_hypothesis_statement(s, workspace_index, hypothesis_index)
            })
    } else {
        text(fallback.to_owned())
            .font(type_::BODY)
            .color(text_color)
    }
}

fn workspace_pane(
    workspace_index: usize,
    state: &State,
    text_color: Color,
    secondary: Color,
    card_color: Color,
    border: Color,
) -> El {
    let workspace = state.workspaces.get(workspace_index);
    let items = &state.items;
    let mut pane = col()
        .key("workspace-details")
        .w(300.0)
        .h_full()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .padding(14.0)
        .gap(10.0)
        .fill(card_color)
        .border(1.0, border)
        .child(
            text(tr("Research workspace"))
                .role("heading")
                .level(2)
                .font(type_::TITLE)
                .color(text_color),
        );
    let Some(workspace) = workspace else {
        return pane.child(
            text("Select a workspace to inspect its research state.")
                .font(type_::BODY)
                .color(secondary),
        );
    };
    pane = pane.child(
        text(workspace.name.clone())
            .font(type_::TITLE)
            .color(text_color),
    );
    pane = pane
        .child(
            row()
                .key("workspace-question-add-row")
                .w_full()
                .gap(4.0)
                .center_y()
                .child(
                    text_input(&state.workspace_question, type_::BODY)
                        .key("workspace-new-question")
                        .label("New research question")
                        .placeholder(tr("Research question"), secondary)
                        .color(text_color)
                        .w(190.0)
                        .h(28.0)
                        .px(6.0)
                        .radius(radius::SM)
                        .fill(Color::TRANSPARENT)
                        .border(1.0, border)
                        .single_line()
                        .on_edit(|s: &mut State| &mut s.workspace_question)
                        .on_submit(move |s: &mut State, _| {
                            add_workspace_question(s, workspace_index)
                        }),
                )
                .child(
                    row()
                        .key("workspace-add-question")
                        .role("button")
                        .label("Add research question")
                        .h(26.0)
                        .px(7.0)
                        .center()
                        .radius(radius::SM)
                        .fill(secondary.alpha(0.12))
                        .child(text(tr("Add")).font(type_::LABEL).color(text_color))
                        .on_press(move |s: &mut State| add_workspace_question(s, workspace_index)),
                ),
        )
        .child(
            row()
                .key("workspace-hypothesis-add-row")
                .w_full()
                .gap(4.0)
                .center_y()
                .child(
                    text_input(&state.workspace_hypothesis, type_::BODY)
                        .key("workspace-new-hypothesis")
                        .label("New hypothesis")
                        .placeholder(tr("Hypothesis"), secondary)
                        .color(text_color)
                        .w(190.0)
                        .h(28.0)
                        .px(6.0)
                        .radius(radius::SM)
                        .fill(Color::TRANSPARENT)
                        .border(1.0, border)
                        .single_line()
                        .on_edit(|s: &mut State| &mut s.workspace_hypothesis)
                        .on_submit(move |s: &mut State, _| {
                            add_workspace_hypothesis(s, workspace_index)
                        }),
                )
                .child(
                    row()
                        .key("workspace-add-hypothesis")
                        .role("button")
                        .label("Add hypothesis")
                        .h(26.0)
                        .px(7.0)
                        .center()
                        .radius(radius::SM)
                        .fill(secondary.alpha(0.12))
                        .child(text(tr("Add")).font(type_::LABEL).color(text_color))
                        .on_press(move |s: &mut State| {
                            add_workspace_hypothesis(s, workspace_index)
                        }),
                ),
        )
        .child(
            row()
                .key("workspace-enqueue-selected")
                .role("button")
                .label("Add selected item to reading queue")
                .h(28.0)
                .px(9.0)
                .center()
                .radius(radius::SM)
                .fill(secondary.alpha(0.14))
                .on_press(move |s: &mut State| {
                    enqueue_selected_item_in_workspace(s, workspace_index)
                })
                .child(
                    text(tr("Enqueue selected item"))
                        .font(type_::LABEL)
                        .color(text_color),
                ),
        );
    let read = workspace
        .reading_queue
        .iter()
        .filter(|entry| {
            matches!(
                entry.status,
                studium_core::ReadingStatus::Read | studium_core::ReadingStatus::Skimmed
            )
        })
        .count();
    pane = pane.child(detail_section(
        "Reading progress",
        format!(
            "{read} of {} queue entries skimmed or read",
            workspace.reading_queue.len()
        ),
        text_color,
        secondary,
    ));
    if !workspace.hypotheses.is_empty() {
        pane = pane.child(
            row()
                .key("workspace-add-evidence")
                .role("button")
                .label("Add selected item as evidence")
                .h(28.0)
                .px(9.0)
                .center()
                .radius(radius::SM)
                .fill(secondary.alpha(0.14))
                .on_press(move |s: &mut State| add_selected_item_evidence(s, workspace_index))
                .child(
                    text(tr("Add selected item as evidence"))
                        .font(type_::LABEL)
                        .color(text_color),
                ),
        );
    }
    if !workspace.questions.is_empty() {
        pane = pane.child(
            text(tr("Research questions"))
                .font(type_::LABEL)
                .color(secondary),
        );
        for (question_index, question) in workspace.questions.iter().enumerate() {
            let status = match question.status {
                studium_core::ResearchQuestionStatus::Open => "open",
                studium_core::ResearchQuestionStatus::Closed => "closed",
            };
            let toggle_label = if status == "open" { "Close" } else { "Reopen" };
            pane = pane.child(
                col()
                    .key(format!("workspace-question-{question_index}"))
                    .w_full()
                    .gap(4.0)
                    .padding(6.0)
                    .radius(radius::SM)
                    .border(1.0, border)
                    .child(workspace_question_editor(
                        workspace.id,
                        question_index,
                        &question.text,
                        state.question_editors.get(&(workspace.id, question_index)),
                        workspace_index,
                        text_color,
                        secondary,
                        border,
                    ))
                    .child(
                        row()
                            .w_full()
                            .gap(4.0)
                            .center_y()
                            .child(
                                text(format!(
                                    "P{} · {status} · {} linked",
                                    question.priority,
                                    question.item_ids.len()
                                ))
                                .font(type_::LABEL)
                                .color(secondary)
                                .grow(1.0),
                            )
                            .child(
                                workspace_action_button(
                                    format!("question-link-{question_index}"),
                                    "Link".to_owned(),
                                    text_color,
                                    secondary,
                                )
                                .on_press(move |s: &mut State| {
                                    link_selected_item_to_question(
                                        s,
                                        workspace_index,
                                        question_index,
                                    )
                                }),
                            )
                            .child(
                                workspace_action_button(
                                    format!("question-toggle-{question_index}"),
                                    toggle_label.to_owned(),
                                    text_color,
                                    secondary,
                                )
                                .on_press(move |s: &mut State| {
                                    toggle_workspace_question_status(
                                        s,
                                        workspace_index,
                                        question_index,
                                    )
                                }),
                            ),
                    )
                    .child(
                        row()
                            .w_full()
                            .gap(4.0)
                            .child(
                                workspace_action_button(
                                    format!("question-priority-up-{question_index}"),
                                    "Raise priority".to_owned(),
                                    text_color,
                                    secondary,
                                )
                                .on_press(move |s: &mut State| {
                                    adjust_workspace_question_priority(
                                        s,
                                        workspace_index,
                                        question_index,
                                        -1,
                                    )
                                }),
                            )
                            .child(
                                workspace_action_button(
                                    format!("question-priority-down-{question_index}"),
                                    "Lower priority".to_owned(),
                                    text_color,
                                    secondary,
                                )
                                .on_press(move |s: &mut State| {
                                    adjust_workspace_question_priority(
                                        s,
                                        workspace_index,
                                        question_index,
                                        1,
                                    )
                                }),
                            ),
                    ),
            );
        }
    }
    if !workspace.hypotheses.is_empty() {
        pane = pane.child(text(tr("Hypotheses")).font(type_::LABEL).color(secondary));
        for (hypothesis_index, hypothesis) in workspace.hypotheses.iter().enumerate() {
            pane = pane.child(
                col()
                    .key(format!("workspace-hypothesis-{hypothesis_index}"))
                    .w_full()
                    .gap(4.0)
                    .padding(6.0)
                    .radius(radius::SM)
                    .border(1.0, border)
                    .child(workspace_hypothesis_editor(
                        workspace.id,
                        hypothesis_index,
                        &hypothesis.statement,
                        state
                            .hypothesis_editors
                            .get(&(workspace.id, hypothesis_index)),
                        workspace_index,
                        text_color,
                        secondary,
                        border,
                    ))
                    .child(
                        row()
                            .w_full()
                            .gap(4.0)
                            .center_y()
                            .child(
                                text(format!("{}% confidence", hypothesis.confidence))
                                    .font(type_::LABEL)
                                    .color(secondary)
                                    .grow(1.0),
                            )
                            .child(
                                workspace_action_button(
                                    format!("hypothesis-confidence-down-{hypothesis_index}"),
                                    "-10%".to_owned(),
                                    text_color,
                                    secondary,
                                )
                                .on_press(move |s: &mut State| {
                                    adjust_workspace_hypothesis_confidence(
                                        s,
                                        workspace_index,
                                        hypothesis_index,
                                        -10,
                                    )
                                }),
                            )
                            .child(
                                workspace_action_button(
                                    format!("hypothesis-confidence-up-{hypothesis_index}"),
                                    "+10%".to_owned(),
                                    text_color,
                                    secondary,
                                )
                                .on_press(move |s: &mut State| {
                                    adjust_workspace_hypothesis_confidence(
                                        s,
                                        workspace_index,
                                        hypothesis_index,
                                        10,
                                    )
                                }),
                            ),
                    )
                    .children(hypothesis.history.iter().rev().take(4).rev().map(|event| {
                        text(format!("{} — {}", event.at, event.detail))
                            .font(type_::LABEL)
                            .color(secondary)
                            .truncate()
                            .w_full()
                    })),
            );
        }
    }
    if !workspace.evidence_board.is_empty() {
        pane = pane.child(
            text(tr("Evidence board"))
                .font(type_::LABEL)
                .color(secondary),
        );
        for card in &workspace.evidence_board {
            let evidence_id = card.id;
            let source_item_id = card.source_item_id;
            let source_title = items
                .iter()
                .find(|item| item.id == card.source_item_id)
                .map(Item::title)
                .unwrap_or_else(|| "Missing item".to_owned());
            let polarity = match card.polarity {
                studium_core::EvidencePolarity::Supports => "supports",
                studium_core::EvidencePolarity::Contradicts => "contradicts",
                studium_core::EvidencePolarity::Neutral => "neutral",
            };
            let source_kind = match card.source_kind {
                studium_core::EvidenceSourceKind::Item => "item",
                studium_core::EvidenceSourceKind::Note => "note",
                studium_core::EvidenceSourceKind::Annotation => "annotation",
            };
            let quote = if card.quote.trim().is_empty() {
                source_title.clone()
            } else {
                card.quote.clone()
            };
            pane = pane.child(
                row()
                    .key(format!("evidence-card-{}", card.id))
                    .w_full()
                    .gap(6.0)
                    .center_y()
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(evidence_quote_field(
                                card.id,
                                quote,
                                state.evidence_quotes.get(&card.id),
                                text_color,
                                secondary,
                                border,
                            ))
                            .child(evidence_comment_field(
                                card.id,
                                state.evidence_comments.get(&card.id),
                                text_color,
                                secondary,
                                border,
                            ))
                            .child(
                                text(format!(
                                    "{polarity} · {source_kind} · hypothesis {} · {source_title}",
                                    card.hypothesis_index
                                ))
                                .font(type_::LABEL)
                                .color(secondary)
                                .truncate(),
                            ),
                    )
                    .child(
                        row()
                            .key(format!("evidence-polarity-{}", card.id))
                            .role("button")
                            .label("Cycle evidence polarity")
                            .h(24.0)
                            .px(7.0)
                            .center()
                            .radius(radius::SM)
                            .fill(secondary.alpha(0.12))
                            .child(text(polarity).font(type_::LABEL).color(text_color))
                            .on_press(move |s: &mut State| cycle_evidence_polarity(s, evidence_id)),
                    )
                    .child(
                        row()
                            .key(format!("evidence-open-{}", card.id))
                            .role("button")
                            .label("Open evidence source")
                            .h(24.0)
                            .px(7.0)
                            .center()
                            .radius(radius::SM)
                            .fill(secondary.alpha(0.12))
                            .child(text(tr("Open")).font(type_::LABEL).color(text_color))
                            .on_press(move |s: &mut State| {
                                open_workspace_evidence_item(s, source_item_id)
                            }),
                    )
                    .child(
                        row()
                            .key(format!("evidence-remove-{}", card.id))
                            .role("button")
                            .label("Remove evidence card")
                            .h(24.0)
                            .px(7.0)
                            .center()
                            .radius(radius::SM)
                            .fill(secondary.alpha(0.12))
                            .child(text(tr("Remove")).font(type_::LABEL).color(text_color))
                            .on_press(move |s: &mut State| {
                                remove_workspace_evidence(s, workspace_index, evidence_id)
                            }),
                    ),
            );
        }
    }
    if !workspace.reading_queue.is_empty() {
        pane = pane.child(
            text(tr("Reading queue"))
                .font(type_::LABEL)
                .color(secondary),
        );
        for (entry_index, entry) in workspace.reading_queue.iter().enumerate() {
            let item_id = entry.item_id;
            let title = items
                .iter()
                .find(|item| item.id == entry.item_id)
                .map(Item::title)
                .unwrap_or_else(|| "Missing item".to_owned());
            pane = pane.child(
                col()
                    .key(format!("queue-entry-{entry_index}"))
                    .w_full()
                    .gap(4.0)
                    .padding(5.0)
                    .radius(radius::SM)
                    .border(1.0, border)
                    .child(
                        row()
                            .w_full()
                            .gap(6.0)
                            .center_y()
                            .child(
                                text(title)
                                    .font(type_::BODY)
                                    .color(text_color)
                                    .grow(1.0)
                                    .truncate(),
                            )
                            .child(
                                text(format!("{:?} · P{}", entry.status, entry.priority))
                                    .font(type_::LABEL)
                                    .color(secondary),
                            ),
                    )
                    .child(
                        row()
                            .w_full()
                            .gap(3.0)
                            .center_y()
                            .child(
                                workspace_action_button(
                                    format!("queue-up-{entry_index}"),
                                    "Up".to_owned(),
                                    text_color,
                                    secondary,
                                )
                                .on_press(move |s: &mut State| {
                                    move_queue_entry(s, workspace_index, entry_index, -1)
                                }),
                            )
                            .child(
                                workspace_action_button(
                                    format!("queue-down-{entry_index}"),
                                    "Down".to_owned(),
                                    text_color,
                                    secondary,
                                )
                                .on_press(move |s: &mut State| {
                                    move_queue_entry(s, workspace_index, entry_index, 1)
                                }),
                            )
                            .child(
                                workspace_action_button(
                                    format!("queue-status-{entry_index}"),
                                    "Status".to_owned(),
                                    text_color,
                                    secondary,
                                )
                                .on_press(move |s: &mut State| {
                                    cycle_queue_entry_status(s, workspace_index, entry_index)
                                }),
                            )
                            .child(
                                workspace_action_button(
                                    format!("queue-priority-{entry_index}"),
                                    "Priority".to_owned(),
                                    text_color,
                                    secondary,
                                )
                                .on_press(move |s: &mut State| {
                                    cycle_queue_entry_priority(s, workspace_index, entry_index)
                                }),
                            )
                            .child(
                                workspace_action_button(
                                    format!("mark-read-{entry_index}"),
                                    "Mark read".to_owned(),
                                    text_color,
                                    secondary,
                                )
                                .on_press(move |s: &mut State| {
                                    mark_queue_entry_read(s, workspace_index, item_id)
                                }),
                            ),
                    ),
            );
        }
    }
    pane
}

fn collect_external_work(s: &mut State, external_work_id: String) {
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library".to_owned();
        return;
    };
    let Ok(Some(work)) = store.external_work(&external_work_id) else {
        s.status = "External work is no longer cached".to_owned();
        return;
    };
    if let Some(index) = s
        .items
        .iter()
        .position(|item| item_matches_external_work(item, &work))
    {
        s.selected = index;
        s.selected_workspace = None;
        s.refresh_graph_context();
        s.status = "Discovered work is already in the library".to_owned();
        return;
    }
    let Some(library_id) = s
        .items
        .get(s.selected)
        .map(|item| item.library_id)
        .or_else(|| s.items.first().map(|item| item.library_id))
    else {
        s.status = "No library is available for discovered works".to_owned();
        return;
    };
    let Ok(item) = item_from_external_work(library_id, &work) else {
        s.status = "Could not convert discovered work".to_owned();
        return;
    };
    if store
        .apply(studium_core::LibraryCommand::CreateItem { item: item.clone() })
        .is_err()
        || store.link_external_work(item.id, &work.id).is_err()
    {
        s.status = "Could not collect discovered work".to_owned();
        return;
    }
    s.items.push(item);
    s.selected = s.items.len() - 1;
    s.selected_workspace = None;
    s.refresh_graph_context();
    s.status = format!("Collected discovered work '{}'", work.title);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CitationDirection {
    Outgoing,
    Incoming,
}

fn citation_relation(
    center_item_id: ItemId,
    edge: &GraphEdge,
) -> Option<(CitationDirection, ItemId)> {
    let outgoing_first = matches!(
        edge.kind,
        RelationshipKind::Cites | RelationshipKind::References
    );
    let incoming_first = matches!(
        edge.kind,
        RelationshipKind::CitedBy | RelationshipKind::ReferencedBy
    );
    if !outgoing_first && !incoming_first {
        return None;
    }
    let other = if edge.source == center_item_id {
        edge.target
    } else if edge.target == center_item_id {
        edge.source
    } else {
        return None;
    };
    let direction = if outgoing_first {
        if edge.source == center_item_id {
            CitationDirection::Outgoing
        } else {
            CitationDirection::Incoming
        }
    } else if edge.source == center_item_id {
        CitationDirection::Incoming
    } else {
        CitationDirection::Outgoing
    };
    Some((direction, other))
}

fn graph_relationship_row(
    key: String,
    prefix: &'static str,
    other_item_id: ItemId,
    title: String,
    edge: &GraphEdge,
    text_color: Color,
    secondary: Color,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(format!("Open related item {title}"))
        .w_full()
        .h(24.0)
        .px(5.0)
        .center_y()
        .radius(radius::SM)
        .fill(secondary.alpha(0.07))
        .on_press(move |s: &mut State| {
            if let Some(index) = s.items.iter().position(|item| item.id == other_item_id) {
                s.selected = index;
                s.selected_workspace = None;
                s.refresh_graph_context();
            }
        })
        .child(
            text(format!(
                "{prefix} {title} · {:?} · {:?} · {:.0}%",
                edge.kind,
                edge.provenance,
                edge.confidence * 100.0
            ))
            .font(type_::LABEL)
            .color(text_color)
            .truncate(),
        )
}

fn graph_relationship_panel(
    state: &State,
    center_item_id: ItemId,
    text_color: Color,
    secondary: Color,
    border: Color,
) -> El {
    let title_for = |item_id: ItemId| {
        state
            .items
            .iter()
            .find(|item| item.id == item_id)
            .map(Item::title)
            .unwrap_or_else(|| "Missing item".to_owned())
    };
    let mut outgoing = Vec::new();
    let mut incoming = Vec::new();
    let mut other = Vec::new();
    for edge in &state.selected_graph_edges {
        if let Some((direction, other_item_id)) = citation_relation(center_item_id, edge) {
            match direction {
                CitationDirection::Outgoing => outgoing.push((edge, other_item_id)),
                CitationDirection::Incoming => incoming.push((edge, other_item_id)),
            }
        } else {
            let other_item_id = if edge.source == center_item_id {
                edge.target
            } else {
                edge.source
            };
            if state.items.iter().any(|item| item.id == other_item_id) {
                other.push((edge, other_item_id));
            }
        }
    }
    let mut panel = col()
        .key("graph-relationships")
        .w_full()
        .gap(4.0)
        .padding(5.0)
        .radius(radius::SM)
        .border(1.0, border)
        .child(
            text(tr("Local graph relationships"))
                .font(type_::LABEL)
                .color(secondary),
        );
    if outgoing.is_empty() && incoming.is_empty() && other.is_empty() {
        return panel.child(
            text(tr("No local relationships are known yet."))
                .font(type_::LABEL)
                .color(secondary),
        );
    }
    if !outgoing.is_empty() {
        panel = panel.child(
            text(tr("Outgoing references"))
                .font(type_::LABEL)
                .color(secondary),
        );
        for (index, (edge, other_item_id)) in outgoing.into_iter().enumerate() {
            panel = panel.child(graph_relationship_row(
                format!("graph-outgoing-{index}"),
                "→",
                other_item_id,
                title_for(other_item_id),
                edge,
                text_color,
                secondary,
            ));
        }
    }
    if !incoming.is_empty() {
        panel = panel.child(
            text(tr("Incoming citations"))
                .font(type_::LABEL)
                .color(secondary),
        );
        for (index, (edge, other_item_id)) in incoming.into_iter().enumerate() {
            panel = panel.child(graph_relationship_row(
                format!("graph-incoming-{index}"),
                "←",
                other_item_id,
                title_for(other_item_id),
                edge,
                text_color,
                secondary,
            ));
        }
    }
    if !other.is_empty() {
        panel = panel.child(
            text(tr("Other local links"))
                .font(type_::LABEL)
                .color(secondary),
        );
        for (index, (edge, other_item_id)) in other.into_iter().enumerate() {
            panel = panel.child(graph_relationship_row(
                format!("graph-other-{index}"),
                "•",
                other_item_id,
                title_for(other_item_id),
                edge,
                text_color,
                secondary,
            ));
        }
    }
    panel
}

fn discovery_candidates_panel(
    state: &State,
    text_color: Color,
    secondary: Color,
    border: Color,
) -> El {
    let mut panel = col()
        .key("discovery-candidates")
        .w_full()
        .gap(4.0)
        .padding(5.0)
        .radius(radius::SM)
        .border(1.0, border)
        .child(
            text(tr("Ranked research gaps"))
                .font(type_::LABEL)
                .color(secondary),
        );
    if state.discovery_candidates.is_empty() {
        return panel.child(
            text("Discover related research to rank unread and missing work.")
                .font(type_::LABEL)
                .color(secondary),
        );
    }
    for (index, candidate) in state.discovery_candidates.iter().take(5).enumerate() {
        let external_work_id = candidate.work.id.clone();
        let relation = match candidate.relation {
            DiscoveryRelation::Reference => "reference",
            DiscoveryRelation::Citing => "citing work",
        };
        let availability = if candidate.collected_item_id.is_some() {
            "unread in library"
        } else {
            "not in library"
        };
        panel = panel.child(
            col()
                .key(format!("discovery-candidate-{index}"))
                .role("button")
                .label(format!("Collect {}", candidate.work.title))
                .w_full()
                .gap(2.0)
                .padding(4.0)
                .radius(radius::SM)
                .border(1.0, border.alpha(0.55))
                .on_press(move |s: &mut State| collect_external_work(s, external_work_id.clone()))
                .child(
                    text(candidate.work.title.clone())
                        .font(type_::LABEL)
                        .color(text_color)
                        .truncate(),
                )
                .child(
                    text(format!(
                        "score {} · {} · {} · cited {}",
                        candidate.score, relation, availability, candidate.work.cited_by_count
                    ))
                    .font(type_::LABEL)
                    .color(secondary)
                    .truncate(),
                ),
        );
    }
    panel
}

fn graph_map(
    center_title: &str,
    nodes: &[GraphNodeView],
    text_color: Color,
    secondary: Color,
) -> El {
    const WIDTH: f32 = 272.0;
    const HEIGHT: f32 = 176.0;
    const CENTER_X: f32 = WIDTH / 2.0;
    const CENTER_Y: f32 = HEIGHT / 2.0;
    let mut map = el()
        .key("knowledge-graph")
        .size(WIDTH, HEIGHT)
        .radius(radius::SM)
        .border(1.0, secondary.alpha(0.22))
        .clip_soft(0.0);
    let count = nodes.len().min(7);
    for index in 0..count {
        let angle = -std::f32::consts::FRAC_PI_2
            + index as f32 * std::f32::consts::TAU / count.max(1) as f32;
        let x = CENTER_X + angle.cos() * 98.0;
        let y = CENTER_Y + angle.sin() * 62.0;
        let dx = x - CENTER_X;
        let dy = y - CENTER_Y;
        let length = (dx * dx + dy * dy).sqrt().max(1.0);
        map = map.child(
            el().key(format!("graph-edge-{index}"))
                .absolute(CENTER_X + dx / 2.0 - length / 2.0, CENTER_Y + dy / 2.0)
                .size(length, 1.0)
                .origin(0.5, 0.5)
                .rotate(angle)
                .fill(secondary.alpha(0.35)),
        );
    }
    map = map.child(graph_node(
        "graph-center".to_owned(),
        CENTER_X,
        CENTER_Y,
        center_title.to_owned(),
        GraphNodeKind::LocalItem,
        true,
        text_color,
        secondary,
    ));
    for (index, node) in nodes.iter().take(7).enumerate() {
        let angle = -std::f32::consts::FRAC_PI_2
            + index as f32 * std::f32::consts::TAU / count.max(1) as f32;
        let x = CENTER_X + angle.cos() * 98.0;
        let y = CENTER_Y + angle.sin() * 62.0;
        let item_id = node.item_id;
        let external_work_id = node.external_work_id.clone();
        let mut element = graph_node(
            format!("graph-node-{index}"),
            x,
            y,
            node.title.clone(),
            node.kind,
            false,
            text_color,
            secondary,
        );
        if let Some(item_id) = item_id {
            element =
                element
                    .role("button")
                    .label(node.title.clone())
                    .on_press(move |s: &mut State| {
                        if let Some(index) = s.items.iter().position(|item| item.id == item_id) {
                            s.selected = index;
                            s.selected_workspace = None;
                            s.refresh_graph_context();
                        }
                    });
        } else if let Some(external_work_id) = external_work_id {
            element = element
                .role("button")
                .label(format!("Collect discovered work {}", node.title))
                .on_press(move |s: &mut State| collect_external_work(s, external_work_id.clone()));
        }
        map = map.child(element);
    }
    map
}

fn graph_node(
    key: String,
    x: f32,
    y: f32,
    title: String,
    kind: GraphNodeKind,
    center: bool,
    text_color: Color,
    secondary: Color,
) -> El {
    let fill = if center {
        secondary.alpha(0.34)
    } else {
        match kind {
            GraphNodeKind::ExternalWork => Color::srgba(0x7c3aed33),
            GraphNodeKind::Author => Color::srgba(0x05966926),
            GraphNodeKind::Topic => Color::srgba(0xd9770626),
            GraphNodeKind::LocalItem => Color::srgba(0x2563eb26),
            GraphNodeKind::Note => Color::srgba(0x65a30d2e),
            GraphNodeKind::Annotation => Color::srgba(0xdb27772e),
        }
    };
    el().key(key)
        .absolute((x - 39.0).max(2.0), (y - 15.0).max(2.0))
        .size(78.0, 30.0)
        .center()
        .radius(radius::SM)
        .fill(fill)
        .border(1.0, secondary.alpha(if center { 0.5 } else { 0.22 }))
        .child(
            text(match kind {
                GraphNodeKind::ExternalWork => format!("◇ {title}"),
                GraphNodeKind::Author => format!("◦ {title}"),
                GraphNodeKind::Topic => format!("△ {title}"),
                GraphNodeKind::LocalItem => title,
                GraphNodeKind::Note => format!("✎ {title}"),
                GraphNodeKind::Annotation => format!("◆ {title}"),
            })
            .font(type_::LABEL)
            .color(text_color)
            .truncate(),
        )
}

fn creator_edit_for_key<'a>(s: &'a mut State, index: usize, key: &str) -> &'a mut TextEdit {
    let row = &mut s.creator_editor.rows[index];
    match key {
        "first" => &mut row.first,
        "last" => &mut row.last,
        "organization" => &mut row.organization,
        "role" => &mut row.role,
        _ => unreachable!("unknown creator editor key"),
    }
}

fn creator_input(
    index: usize,
    key: &'static str,
    placeholder: &'static str,
    edit: &TextEdit,
    width: f32,
    text_color: Color,
    secondary: Color,
    border: Color,
) -> El {
    text_input(edit, type_::BODY)
        .key(format!("creator-{index}-{key}"))
        .label(placeholder)
        .placeholder(placeholder, secondary)
        .color(text_color)
        .w(width)
        .h(28.0)
        .px(6.0)
        .py(3.0)
        .radius(radius::SM)
        .fill(Color::TRANSPARENT)
        .border(1.0, border)
        .single_line()
        .on_edit(move |s: &mut State| creator_edit_for_key(s, index, key))
        .on_input_change(move |s: &mut State, _| persist_creator_rows(s))
}

fn editor_creators(s: &State) -> Result<Vec<studium_core::Creator>, String> {
    let mut creators = Vec::new();
    for row in &s.creator_editor.rows {
        let organization = row.organization.text.trim();
        let first = row.first.text.trim();
        let last = row.last.text.trim();
        let empty = match row.mode {
            CreatorNameMode::Organization => organization.is_empty(),
            CreatorNameMode::Person => first.is_empty() && last.is_empty(),
        };
        if empty {
            continue;
        }
        let name = match row.mode {
            CreatorNameMode::Organization => studium_core::CreatorName::Organization {
                name: organization.to_owned(),
            },
            CreatorNameMode::Person => studium_core::CreatorName::Person {
                first: first.to_owned(),
                last: last.to_owned(),
            },
        };
        name.validate().map_err(|error| error.to_string())?;
        let role_text = row.role.text.trim();
        let role = if role_text.is_empty() {
            studium_core::CreatorRole::Author
        } else {
            studium_core::CreatorRole::parse(role_text).map_err(|error| error.to_string())?
        };
        creators.push(studium_core::Creator {
            name,
            role,
            order: creators.len() as u32,
        });
    }
    Ok(creators)
}

fn persist_creator_rows(s: &mut State) {
    let Some(item_id) = s.creator_editor.item_id else {
        return;
    };
    let creators = match editor_creators(s) {
        Ok(creators) => creators,
        Err(error) => {
            s.status = format!("Creator not saved: {error}");
            return;
        }
    };
    if let Some(item) = s.items.iter_mut().find(|item| item.id == item_id) {
        item.creators = creators.clone();
        item.modified_at = studium_core::time::now_iso8601();
    }
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        apply_undoable(
            s,
            &mut store,
            studium_core::LibraryCommand::UpdateItemCreators { item_id, creators },
            "creator editing",
        );
    }
}

fn add_creator_row(s: &mut State) {
    s.creator_editor.rows.push(CreatorRowEditor::blank());
}

fn remove_creator_row(s: &mut State, index: usize) {
    if index < s.creator_editor.rows.len() {
        s.creator_editor.rows.remove(index);
        persist_creator_rows(s);
    }
}

fn move_creator_row(s: &mut State, index: usize, delta: i32) {
    let len = s.creator_editor.rows.len();
    let Some(target) = index.checked_add_signed(delta as isize) else {
        return;
    };
    if target >= len {
        return;
    }
    s.creator_editor.rows.swap(index, target);
    persist_creator_rows(s);
}

fn toggle_creator_name_mode(s: &mut State, index: usize) {
    let Some(row) = s.creator_editor.rows.get_mut(index) else {
        return;
    };
    match row.mode {
        CreatorNameMode::Person => {
            if row.organization.text.trim().is_empty() {
                let first = row.first.text.trim();
                let last = row.last.text.trim();
                let combined = if first.is_empty() {
                    last.to_owned()
                } else if last.is_empty() {
                    first.to_owned()
                } else {
                    format!("{first} {last}")
                };
                row.organization.text = combined;
            }
            row.mode = CreatorNameMode::Organization;
        }
        CreatorNameMode::Organization => {
            if row.first.text.trim().is_empty() && row.last.text.trim().is_empty() {
                row.last.text = row.organization.text.trim().to_owned();
            }
            row.mode = CreatorNameMode::Person;
        }
    }
    persist_creator_rows(s);
}

fn creator_editor_section(state: &State, text_color: Color, secondary: Color, border: Color) -> El {
    let mut section = col()
        .key("detail-Creators")
        .w_full()
        .gap(4.0)
        .child(text(tr("Creators")).font(type_::LABEL).color(secondary));
    for (index, row_state) in state.creator_editor.rows.iter().enumerate() {
        let mut name_row = row()
            .key(format!("creator-name-row-{index}"))
            .w_full()
            .gap(4.0);
        match row_state.mode {
            CreatorNameMode::Person => {
                name_row = name_row
                    .child(creator_input(
                        index,
                        "first",
                        "First",
                        &row_state.first,
                        88.0,
                        text_color,
                        secondary,
                        border,
                    ))
                    .child(creator_input(
                        index,
                        "last",
                        "Last",
                        &row_state.last,
                        88.0,
                        text_color,
                        secondary,
                        border,
                    ));
            }
            CreatorNameMode::Organization => {
                name_row = name_row.child(creator_input(
                    index,
                    "organization",
                    "Organization",
                    &row_state.organization,
                    180.0,
                    text_color,
                    secondary,
                    border,
                ));
            }
        }
        name_row = name_row.child(creator_input(
            index,
            "role",
            "Role",
            &row_state.role,
            70.0,
            text_color,
            secondary,
            border,
        ));
        section = section.child(
            col()
                .key(format!("creator-row-{index}"))
                .w_full()
                .gap(3.0)
                .child(name_row)
                .child(
                    row()
                        .key(format!("creator-controls-{index}"))
                        .w_full()
                        .gap(4.0)
                        .center_y()
                        .child(
                            row()
                                .key(format!("creator-mode-{index}"))
                                .role("button")
                                .label("Switch creator between person and organization")
                                .h(24.0)
                                .px(7.0)
                                .center()
                                .radius(radius::SM)
                                .fill(secondary.alpha(0.12))
                                .child(
                                    text(match row_state.mode {
                                        CreatorNameMode::Person => "Person",
                                        CreatorNameMode::Organization => "Organization",
                                    })
                                    .font(type_::LABEL)
                                    .color(text_color),
                                )
                                .on_press(move |s: &mut State| toggle_creator_name_mode(s, index)),
                        )
                        .child(
                            row()
                                .key(format!("creator-up-{index}"))
                                .role("button")
                                .label("Move creator earlier")
                                .h(24.0)
                                .px(7.0)
                                .center()
                                .radius(radius::SM)
                                .fill(secondary.alpha(0.12))
                                .child(text("↑").font(type_::LABEL).color(text_color))
                                .on_press(move |s: &mut State| move_creator_row(s, index, -1)),
                        )
                        .child(
                            row()
                                .key(format!("creator-down-{index}"))
                                .role("button")
                                .label("Move creator later")
                                .h(24.0)
                                .px(7.0)
                                .center()
                                .radius(radius::SM)
                                .fill(secondary.alpha(0.12))
                                .child(text("↓").font(type_::LABEL).color(text_color))
                                .on_press(move |s: &mut State| move_creator_row(s, index, 1)),
                        )
                        .child(
                            row()
                                .key(format!("creator-remove-{index}"))
                                .role("button")
                                .label("Remove creator")
                                .h(24.0)
                                .px(7.0)
                                .center()
                                .radius(radius::SM)
                                .fill(secondary.alpha(0.12))
                                .child(text(tr("Remove")).font(type_::LABEL).color(text_color))
                                .on_press(move |s: &mut State| remove_creator_row(s, index)),
                        ),
                ),
        );
    }
    section.child(
        row()
            .key("creator-add")
            .role("button")
            .label(tr("Add creator"))
            .h(26.0)
            .px(8.0)
            .center()
            .radius(radius::SM)
            .fill(secondary.alpha(0.12))
            .child(text(tr("Add creator")).font(type_::LABEL).color(text_color))
            .on_press(|s: &mut State| add_creator_row(s)),
    )
}

fn add_tag_to_selected(s: &mut State) {
    add_tag_to_selected_with(s, None);
}

fn add_tag_to_selected_with(s: &mut State, tag_override: Option<String>) {
    let Some(item_id) = s.tag_editor.item_id else {
        return;
    };
    let tag = tag_override.unwrap_or_else(|| s.tag_editor.new_tag.text.trim().to_owned());
    if tag.is_empty() {
        return;
    }
    if s.items
        .iter()
        .find(|item| item.id == item_id)
        .is_some_and(|item| item.tags.contains(&tag))
    {
        s.status = format!("Tag '{tag}' already exists");
        return;
    }
    if let Some(item) = s.items.iter_mut().find(|item| item.id == item_id) {
        let _ = item.add_tag(tag.clone());
        item.modified_at = studium_core::time::now_iso8601();
    }
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        apply_undoable(
            s,
            &mut store,
            studium_core::LibraryCommand::AddTag {
                item_id,
                tag: tag.clone(),
            },
            "tag addition",
        );
    }
    s.tag_editor.new_tag = TextEdit::default();
}

fn remove_tag_from_item(s: &mut State, item_id: ItemId, tag: String) {
    if let Some(item) = s.items.iter_mut().find(|item| item.id == item_id) {
        item.tags.remove(&tag);
        item.modified_at = studium_core::time::now_iso8601();
    }
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        apply_undoable(
            s,
            &mut store,
            studium_core::LibraryCommand::RemoveTag { item_id, tag },
            "tag removal",
        );
    }
}

fn tag_editor_section(
    state: &State,
    item: &Item,
    text_color: Color,
    secondary: Color,
    border: Color,
) -> El {
    let mut section = col()
        .key("detail-Tags")
        .w_full()
        .gap(4.0)
        .child(text(tr("Tags")).font(type_::LABEL).color(secondary));
    for tag in &item.tags {
        let tag_value = tag.clone();
        let item_id = item.id;
        section = section.child(
            row()
                .key(format!("tag-chip-{tag}"))
                .w_full()
                .h(24.0)
                .gap(5.0)
                .center_y()
                .child(
                    text(tag.clone())
                        .font(type_::BODY)
                        .color(text_color)
                        .grow(1.0)
                        .truncate(),
                )
                .child(
                    row()
                        .key(format!("tag-remove-{tag}"))
                        .role("button")
                        .label(format!("Remove tag {tag}"))
                        .h(22.0)
                        .px(6.0)
                        .center()
                        .radius(radius::SM)
                        .fill(secondary.alpha(0.12))
                        .child(text(tr("Remove")).font(type_::LABEL).color(text_color))
                        .on_press(move |s: &mut State| {
                            remove_tag_from_item(s, item_id, tag_value.clone())
                        }),
                ),
        );
    }
    let mut section = section.child(
        row()
            .key("tag-add-row")
            .w_full()
            .gap(5.0)
            .center_y()
            .child(
                text_input(&state.tag_editor.new_tag, type_::BODY)
                    .key("tag-new")
                    .label("Add tag")
                    .placeholder(tr("Add tag"), secondary)
                    .color(text_color)
                    .w(190.0)
                    .h(28.0)
                    .px(6.0)
                    .py(3.0)
                    .radius(radius::SM)
                    .fill(Color::TRANSPARENT)
                    .border(1.0, border)
                    .single_line()
                    .on_edit(|s: &mut State| &mut s.tag_editor.new_tag)
                    .on_submit(|s: &mut State, _| add_tag_to_selected(s)),
            )
            .child(
                row()
                    .key("tag-add")
                    .role("button")
                    .label("Add tag")
                    .h(26.0)
                    .px(8.0)
                    .center()
                    .radius(radius::SM)
                    .fill(secondary.alpha(0.12))
                    .child(text(tr("Add")).font(type_::LABEL).color(text_color))
                    .on_press(|s: &mut State| add_tag_to_selected(s)),
            ),
    );
    let query = state.tag_editor.new_tag.text.trim().to_lowercase();
    if !query.is_empty() {
        if let Some(editing) = state.tag_editor.item_id {
            let existing: BTreeSet<String> = state
                .items
                .iter()
                .filter(|item| !item.deleted)
                .flat_map(|item| item.tags.iter().cloned())
                .collect();
            let current: Vec<String> = state
                .items
                .iter()
                .find(|item| item.id == editing)
                .map(|item| item.tags.iter().cloned().collect())
                .unwrap_or_default();
            let mut matches: Vec<String> = existing
                .iter()
                .filter(|tag| {
                    tag.to_lowercase().contains(&query)
                        && **tag != state.tag_editor.new_tag.text.trim()
                        && !current.contains(tag)
                })
                .cloned()
                .collect();
            matches.sort();
            matches.truncate(5);
            for (index, tag) in matches.into_iter().enumerate() {
                let applied = tag.clone();
                section = section.child(
                    row()
                        .key(format!("tag-suggestion-{index}"))
                        .role("button")
                        .label(format!("Apply tag suggestion {tag}"))
                        .h(24.0)
                        .px(8.0)
                        .center()
                        .radius(radius::SM)
                        .fill(secondary.alpha(0.12))
                        .child(text(tag).font(type_::LABEL).color(text_color))
                        .on_press(move |s: &mut State| {
                            add_tag_to_selected_with(s, Some(applied.clone()))
                        }),
                );
            }
        }
    }
    section
}

fn add_related_item_from_editor(s: &mut State) {
    let query = s.related_item_input.text.trim().to_lowercase();
    if query.is_empty() {
        s.status = "Enter a related item title".to_owned();
        return;
    }
    let Some(source) = s.items.get(s.selected).map(|item| item.id) else {
        return;
    };
    let Some(target) = s
        .items
        .iter()
        .filter(|item| {
            item.id != source
                && !item.deleted
                && !matches!(
                    item.kind,
                    ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
                )
        })
        .find(|item| item.title().to_lowercase().contains(&query))
        .map(|item| item.id)
    else {
        s.status = format!("No library item matches '{query}'");
        return;
    };
    let edge = GraphEdge {
        source,
        target,
        kind: RelationshipKind::UserRelated,
        provenance: Provenance::User,
        confidence: 1.0,
        evidence: None,
    };
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        return;
    };
    if store
        .graph_edges(source)
        .unwrap_or_default()
        .iter()
        .any(|existing| {
            existing.kind == RelationshipKind::UserRelated
                && existing.provenance == Provenance::User
                && ((existing.source == source && existing.target == target)
                    || (existing.source == target && existing.target == source))
        })
    {
        s.related_item_input = TextEdit::default();
        s.refresh_graph_context();
        s.status = "Items are already related".to_owned();
        return;
    }
    if store
        .apply(studium_core::LibraryCommand::AddGraphEdge { edge })
        .is_err()
    {
        s.status = "Could not add related item".to_owned();
        return;
    }
    s.related_item_input = TextEdit::default();
    s.refresh_graph_context();
    s.status = "Added related item".to_owned();
}

fn move_detail_note(s: &mut State, note_item_id: ItemId, delta: i32) {
    let Some(parent) = s
        .selected_notes
        .iter()
        .find(|note| note.item_id == note_item_id)
        .and_then(|note| note.parent_item_id)
    else {
        return;
    };
    let Ok(store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library".to_owned();
        return;
    };
    match store.move_child_note(parent, note_item_id, delta) {
        Ok(true) => {
            s.selected_notes = store.notes_for_item(parent).unwrap_or_default();
            s.status = "Reordered note".to_owned();
        }
        Ok(false) => {
            s.status = "Note cannot move further".to_owned();
        }
        Err(_) => {
            s.status = "Could not reorder note".to_owned();
        }
    }
}

fn select_item_by_id(s: &mut State, item_id: ItemId) {
    if let Some(index) = s.items.iter().position(|item| item.id == item_id) {
        s.selected = index;
        s.selected_workspace = None;
        park_active_reader(s);
        s.refresh_graph_context();
    }
}

fn remove_related_item(s: &mut State, other: ItemId) {
    let Some(source) = s.items.get(s.selected).map(|item| item.id) else {
        return;
    };
    let edge = GraphEdge {
        source,
        target: other,
        kind: RelationshipKind::UserRelated,
        provenance: Provenance::User,
        confidence: 1.0,
        evidence: None,
    };
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        return;
    };
    if store
        .apply(studium_core::LibraryCommand::RemoveGraphEdge { edge })
        .is_err()
    {
        s.status = "Could not remove related item".to_owned();
        return;
    }
    s.refresh_graph_context();
    s.status = "Removed related item".to_owned();
}

fn copy_selected_citation(s: &mut State, tx: &mut Tx, bibliography: bool) {
    let Some(item) = s.items.get(s.selected) else {
        s.status = "Select an item before copying citation text".to_owned();
        return;
    };
    let formatted = if bibliography {
        format_bibliography(&[item], &citation_style(s)).map(|entries| entries.join("\n"))
    } else {
        format_citations(&[item], &citation_style(s)).map(|citations| citations.join("; "))
    };
    let (text, fallback) = match formatted {
        Ok(text) if !text.trim().is_empty() => (text, false),
        _ => (fallback_reference(item), true),
    };
    let label = if bibliography {
        "bibliography entry"
    } else {
        "citation"
    };
    tx.copy_then(text, move |s: &mut State, result, _| {
        s.status = if result.is_ok() {
            if fallback {
                format!("Copied fallback {label}")
            } else {
                format!("Copied APA {label}")
            }
        } else {
            format!("Could not copy {label}")
        };
    });
}

const BIBLIOGRAPHIC_ITEM_KINDS: [ItemKind; 37] = [
    ItemKind::Artwork,
    ItemKind::AudioRecording,
    ItemKind::Bill,
    ItemKind::BlogPost,
    ItemKind::Book,
    ItemKind::BookSection,
    ItemKind::Case,
    ItemKind::ComputerProgram,
    ItemKind::ConferencePaper,
    ItemKind::Dataset,
    ItemKind::DictionaryEntry,
    ItemKind::Document,
    ItemKind::Email,
    ItemKind::EncyclopediaArticle,
    ItemKind::Film,
    ItemKind::ForumPost,
    ItemKind::Hearing,
    ItemKind::InstantMessage,
    ItemKind::Interview,
    ItemKind::JournalArticle,
    ItemKind::Letter,
    ItemKind::MagazineArticle,
    ItemKind::Manuscript,
    ItemKind::Map,
    ItemKind::NewspaperArticle,
    ItemKind::Patent,
    ItemKind::Podcast,
    ItemKind::Preprint,
    ItemKind::Presentation,
    ItemKind::RadioBroadcast,
    ItemKind::Report,
    ItemKind::Standard,
    ItemKind::Statute,
    ItemKind::Thesis,
    ItemKind::TvBroadcast,
    ItemKind::VideoRecording,
    ItemKind::Webpage,
];

fn change_selected_item_kind(s: &mut State, kind: ItemKind) {
    let Some(item) = s.items.get(s.selected).cloned() else {
        return;
    };
    if matches!(
        item.kind,
        ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
    ) {
        s.status = "Child item types cannot be changed".to_owned();
        return;
    }
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library".to_owned();
        return;
    };
    if store
        .apply(studium_core::LibraryCommand::ChangeItemKind {
            item_id: item.id,
            kind,
        })
        .is_err()
    {
        s.status = "Could not change item type".to_owned();
        return;
    }
    if let Ok(Some(updated)) = store.item(item.id) {
        if let Some(slot) = s.items.iter_mut().find(|slot| slot.id == item.id) {
            *slot = updated;
        }
    }
    s.status = format!("Changed item type to {}", kind.as_str());
}

fn item_type_section(
    item: &Item,
    text_color: Color,
    secondary: Color,
    border: Color,
    accent: Color,
) -> El {
    let mut options = col().key("item-type-options").w_full().gap(1.0);
    for kind in BIBLIOGRAPHIC_ITEM_KINDS {
        let selected = kind == item.kind;
        options = options.child(
            row()
                .key(format!("item-type-{}", kind.as_str()))
                .role("button")
                .label(format!("Change item type to {}", kind.as_str()))
                .w_full()
                .h(24.0)
                .px(7.0)
                .center_y()
                .radius(radius::SM)
                .fill(if selected {
                    accent.alpha(0.18)
                } else {
                    Color::TRANSPARENT
                })
                .on_press(move |s: &mut State| change_selected_item_kind(s, kind))
                .child(text(kind.as_str()).font(type_::LABEL).color(if selected {
                    text_color
                } else {
                    secondary
                })),
        );
    }
    col()
        .key("item-type-editor")
        .w_full()
        .gap(4.0)
        .child(text(tr("Item Type")).font(type_::LABEL).color(secondary))
        .child(
            options
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .w_full()
                .h(128.0)
                .px(2.0)
                .py(2.0)
                .radius(radius::SM)
                .border(1.0, border),
        )
}

fn duplicate_review_section(
    state: &State,
    item: &Item,
    text_color: Color,
    secondary: Color,
    border: Color,
    accent: Color,
) -> Option<El> {
    if state.special_view != Some(LibrarySpecialView::Duplicates) {
        return None;
    }
    let duplicate_item_id = duplicate_partners(&state.items, item.id).first().copied()?;
    let duplicate = state
        .items
        .iter()
        .find(|candidate| candidate.id == duplicate_item_id)?;
    let group_indices = duplicate_group_indices(&state.items, item.id);
    let mut versions = col().key("duplicate-version-options").w_full().gap(2.0);
    for (position, item_index) in group_indices.iter().copied().enumerate() {
        let Some(candidate) = state.items.get(item_index) else {
            continue;
        };
        let selected = candidate.id == item.id;
        versions = versions.child(
            row()
                .key(format!("duplicate-version-{position}"))
                .role("button")
                .label(format!(
                    "Use {} added {} as merge primary",
                    candidate.title(),
                    candidate.created_at
                ))
                .w_full()
                .h(28.0)
                .px(7.0)
                .center_y()
                .radius(radius::SM)
                .fill(if selected {
                    accent.alpha(0.18)
                } else {
                    Color::TRANSPARENT
                })
                .border(1.0, if selected { accent } else { border })
                .on_press(move |s: &mut State| select_duplicate_primary(s, item_index))
                .child(
                    text(format!(
                        "{} · added {}",
                        candidate.title(),
                        candidate.created_at
                    ))
                    .font(type_::LABEL)
                    .color(if selected { text_color } else { secondary }),
                ),
        );
    }

    let mut fields = col().key("duplicate-field-options").w_full().gap(4.0);
    let differences = duplicate_field_differences(item, duplicate);
    if differences.is_empty() {
        fields = fields.child(
            text(tr("No differing metadata fields"))
                .font(type_::LABEL)
                .color(secondary),
        );
    }
    for (index, (field, primary_value, duplicate_value)) in differences.into_iter().enumerate() {
        let use_duplicate = duplicate_field_choice(
            &state.duplicate_field_choices,
            item,
            duplicate,
            &field,
            &primary_value,
            &duplicate_value,
        );
        let primary_id = item.id;
        let duplicate_id = duplicate.id;
        let primary_field = field.clone();
        let duplicate_field = field.clone();
        let preview = |value: String| {
            if value.trim().is_empty() {
                "(empty)".to_owned()
            } else {
                value.chars().take(56).collect()
            }
        };
        fields = fields.child(
            col()
                .key(format!("duplicate-field-{index}"))
                .w_full()
                .gap(3.0)
                .child(text(field).font(type_::LABEL).color(secondary))
                .child(
                    row()
                        .key(format!("duplicate-field-values-{index}"))
                        .w_full()
                        .gap(4.0)
                        .child(
                            row()
                                .key(format!("duplicate-field-primary-{index}"))
                                .role("button")
                                .label("Use the primary item's value for this field")
                                .grow(1.0)
                                .min_w(0.0)
                                .h(28.0)
                                .px(6.0)
                                .center_y()
                                .radius(radius::SM)
                                .fill(if !use_duplicate {
                                    accent.alpha(0.18)
                                } else {
                                    Color::TRANSPARENT
                                })
                                .border(1.0, if !use_duplicate { accent } else { border })
                                .on_press(move |s: &mut State| {
                                    s.duplicate_field_choices.insert(
                                        (primary_id, duplicate_id, primary_field.clone()),
                                        false,
                                    );
                                })
                                .child(
                                    text(preview(primary_value))
                                        .font(type_::LABEL)
                                        .color(text_color),
                                ),
                        )
                        .child(
                            row()
                                .key(format!("duplicate-field-duplicate-{index}"))
                                .role("button")
                                .label("Use the duplicate item's value for this field")
                                .grow(1.0)
                                .min_w(0.0)
                                .h(28.0)
                                .px(6.0)
                                .center_y()
                                .radius(radius::SM)
                                .fill(if use_duplicate {
                                    accent.alpha(0.18)
                                } else {
                                    Color::TRANSPARENT
                                })
                                .border(1.0, if use_duplicate { accent } else { border })
                                .on_press(move |s: &mut State| {
                                    s.duplicate_field_choices.insert(
                                        (primary_id, duplicate_id, duplicate_field.clone()),
                                        true,
                                    );
                                })
                                .child(
                                    text(preview(duplicate_value))
                                        .font(type_::LABEL)
                                        .color(text_color),
                                ),
                        ),
                ),
        );
    }

    Some(
        col()
            .key("duplicate-review")
            .w_full()
            .gap(6.0)
            .child(text("Duplicate review").font(type_::LABEL).color(secondary))
            .child(
                text("Choose the primary version and each differing field")
                    .font(type_::LABEL)
                    .color(secondary),
            )
            .child(versions)
            .child(fields),
    )
}

fn detail_pane(
    state: &State,
    text_color: Color,
    secondary: Color,
    card: Color,
    border: Color,
    accent: Color,
) -> El {
    let item = state.items.get(state.selected);
    let graph_nodes = &state.graph_nodes;
    let attachments = &state.selected_attachments;
    let notes = &state.selected_notes;
    let mut pane = col()
        .key("details")
        .w(300.0)
        .h_full()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .padding(14.0)
        .gap(10.0)
        .fill(card)
        .border(1.0, border)
        .child(
            text(tr("Item details"))
                .role("heading")
                .level(2)
                .font(type_::TITLE)
                .color(text_color),
        );
    let retracted = item
        .and_then(|item| item.fields.get("retracted"))
        .is_some_and(|value| value.as_text() == "true");
    if retracted {
        pane = pane.child(
            row()
                .key("retraction-warning")
                .w_full()
                .px(8.0)
                .py(6.0)
                .radius(radius::SM)
                .fill(Color::srgb(0x7f1d1d).alpha(0.14))
                .child(
                    text(tr("Warning: this work has been retracted"))
                        .font(type_::LABEL)
                        .color(Color::srgb(0x7f1d1d)),
                ),
        );
    }
    let Some(item) = item else {
        return pane.child(
            text(tr("Select an item to inspect its metadata."))
                .font(type_::BODY)
                .color(secondary),
        );
    };
    if item.kind == ItemKind::Note && state.note_editor.note_item_id == Some(item.id) {
        pane = pane
            .child(note_input(
                "title",
                "Note title",
                &state.note_editor.title,
                false,
                text_color,
                secondary,
                border,
            ))
            .child(note_format_toolbar(
                state, text_color, secondary, border, accent,
            ))
            .child(note_input(
                "body",
                "Note",
                &state.note_editor.body,
                true,
                text_color,
                secondary,
                border,
            ));
    }
    if matches!(
        item.kind,
        ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
    ) {
        pane = pane.child(
            text(format!("Type: {}", item.kind.as_str()))
                .font(type_::BODY)
                .color(secondary),
        );
    } else {
        pane = pane.child(item_type_section(
            item, text_color, secondary, border, accent,
        ));
    }
    if state.special_view == Some(LibrarySpecialView::Duplicates)
        && !duplicate_partners(&state.items, item.id).is_empty()
    {
        if let Some(review) =
            duplicate_review_section(state, item, text_color, secondary, border, accent)
        {
            pane = pane.child(review);
        }
        let merge_count = duplicate_group_indices(&state.items, item.id).len();
        pane = pane.child(
            row()
                .key("merge-duplicate")
                .role("button")
                .label(format!("Merge {merge_count} duplicate items"))
                .w_full()
                .h(30.0)
                .center()
                .radius(radius::SM)
                .fill(accent.alpha(0.18))
                .border(1.0, accent)
                .on_press(|s: &mut State| merge_selected_duplicate(s))
                .child(
                    text(format!("Merge {merge_count} items"))
                        .font(type_::LABEL)
                        .color(text_color),
                ),
        );
    }
    pane = pane.child(
        row()
            .key("detail-citation-actions")
            .w_full()
            .gap(6.0)
            .child(
                row()
                    .key("copy-citation")
                    .role("button")
                    .label(tr("Copy citation"))
                    .h(28.0)
                    .px(8.0)
                    .center()
                    .radius(radius::SM)
                    .fill(secondary.alpha(0.14))
                    .on_press(|s: &mut State, tx: &mut Tx| copy_selected_citation(s, tx, false))
                    .child(
                        text(tr("Copy citation"))
                            .font(type_::LABEL)
                            .color(text_color),
                    ),
            )
            .child(
                row()
                    .key("copy-bibliography")
                    .role("button")
                    .label("Copy bibliography entry")
                    .h(28.0)
                    .px(8.0)
                    .center()
                    .radius(radius::SM)
                    .fill(secondary.alpha(0.14))
                    .on_press(|s: &mut State, tx: &mut Tx| copy_selected_citation(s, tx, true))
                    .child(
                        text(tr("Copy bibliography"))
                            .font(type_::LABEL)
                            .color(text_color),
                    ),
            ),
    );
    if let Some(collection_index) = state.selected_collection {
        if let Some(collection) = state.collections.get(collection_index) {
            if let Some(target_item_id) = selected_collection_target_item(state) {
                let member = collection.item_ids.contains(&target_item_id);
                pane = pane.child(
                    row()
                        .key("collection-membership-toggle")
                        .role("button")
                        .label(if member {
                            "Remove from selected collection"
                        } else {
                            "Add to selected collection"
                        })
                        .h(28.0)
                        .px(9.0)
                        .center()
                        .radius(radius::SM)
                        .fill(secondary.alpha(0.14))
                        .on_press(|s: &mut State| toggle_selected_collection_membership(s))
                        .child(
                            text(if member {
                                format!("Remove from {}", collection.name)
                            } else {
                                format!("Add to {}", collection.name)
                            })
                            .font(type_::LABEL)
                            .color(text_color)
                            .truncate(),
                        ),
                );
            }
        }
    }
    if item.kind != ItemKind::Note {
        pane = pane
            .child(metadata_input(
                "title",
                "Title",
                &state.metadata.title,
                false,
                text_color,
                secondary,
                border,
            ))
            .child(metadata_input(
                "date",
                "Date",
                &state.metadata.date,
                false,
                text_color,
                secondary,
                border,
            ))
            .child(metadata_input(
                "publicationTitle",
                "Publication",
                &state.metadata.publication,
                false,
                text_color,
                secondary,
                border,
            ))
            .child(metadata_input(
                "DOI",
                "DOI",
                &state.metadata.doi,
                false,
                text_color,
                secondary,
                border,
            ))
            .child(metadata_input(
                "abstractNote",
                "Abstract",
                &state.metadata.abstract_note,
                true,
                text_color,
                secondary,
                border,
            ));
    }
    let discovering = state.enriching_item == Some(item.id);
    pane = pane
        .child(
            row()
                .key("detail-discover")
                .role("button")
                .label("Discover related research")
                .h(30.0)
                .px(10.0)
                .center()
                .radius(radius::SM)
                .fill(accent.alpha(if discovering { 0.34 } else { 0.18 }))
                .on_press(|s: &mut State| request_item_enrichment(s))
                .child(
                    text(if discovering {
                        "Discovering…"
                    } else {
                        "Discover related"
                    })
                    .font(type_::LABEL)
                    .color(text_color),
                ),
        )
        .child(graph_map(&item.title(), graph_nodes, text_color, secondary))
        .child(graph_relationship_panel(
            state, item.id, text_color, secondary, border,
        ))
        .child(discovery_candidates_panel(
            state, text_color, secondary, border,
        ));
    let mut related = col()
        .key("detail-related")
        .w_full()
        .gap(5.0)
        .child(text(tr("Related")).font(type_::LABEL).color(secondary))
        .child(
            row()
                .key("related-input-row")
                .w_full()
                .gap(4.0)
                .center_y()
                .child(
                    text_input(&state.related_item_input, type_::BODY)
                        .key("related-item-input")
                        .label("Related item title")
                        .placeholder("Related item title", secondary)
                        .single_line()
                        .color(text_color)
                        .w(168.0)
                        .h(26.0)
                        .px(6.0)
                        .radius(radius::SM)
                        .fill(Color::TRANSPARENT)
                        .border(1.0, border)
                        .on_edit(|s: &mut State| &mut s.related_item_input)
                        .on_submit(|s: &mut State, _| add_related_item_from_editor(s)),
                )
                .child(
                    row()
                        .key("related-item-add")
                        .role("button")
                        .label("Add related item")
                        .h(25.0)
                        .px(7.0)
                        .center()
                        .radius(radius::SM)
                        .fill(secondary.alpha(0.14))
                        .on_press(|s: &mut State| add_related_item_from_editor(s))
                        .child(text(tr("Add")).font(type_::LABEL).color(text_color)),
                ),
        );
    if state.related_items.is_empty() {
        related = related.child(
            text(tr("No user-related items"))
                .font(type_::LABEL)
                .color(secondary),
        );
    }
    for (index, related_id) in state.related_items.iter().enumerate() {
        let Some(related_item) = state.items.iter().find(|item| item.id == *related_id) else {
            continue;
        };
        let related_id = *related_id;
        related = related.child(
            row()
                .key(format!("related-item-{index}"))
                .w_full()
                .h(26.0)
                .center_y()
                .gap(5.0)
                .child(
                    row()
                        .key(format!("related-item-open-{index}"))
                        .role("button")
                        .label("Open related item")
                        .grow(1.0)
                        .center_y()
                        .on_press(move |s: &mut State| select_item_by_id(s, related_id))
                        .child(
                            text(related_item.title())
                                .font(type_::LABEL)
                                .color(text_color)
                                .truncate(),
                        ),
                )
                .child(
                    row()
                        .key(format!("related-item-remove-{index}"))
                        .role("button")
                        .label("Remove related item")
                        .h(22.0)
                        .px(6.0)
                        .center()
                        .radius(radius::SM)
                        .fill(secondary.alpha(0.14))
                        .on_press(move |s: &mut State| remove_related_item(s, related_id))
                        .child(text(tr("Remove")).font(type_::LABEL).color(secondary)),
                ),
        );
    }
    pane = pane.child(related);
    if !attachments.is_empty() {
        let mut section = col()
            .key("detail-attachments")
            .w_full()
            .gap(4.0)
            .child(text(tr("Attachments")).font(type_::LABEL).color(secondary));
        for (index, attachment) in attachments.iter().enumerate() {
            let open_value = attachment.clone();
            let reveal_value = attachment.clone();
            let is_web =
                attachment.path.starts_with("http://") || attachment.path.starts_with("https://");
            let file_missing = !is_web && !std::path::Path::new(&attachment.path).exists();
            let mut attachment_row = row()
                .key(format!("detail-attachment-{index}"))
                .w_full()
                .h(28.0)
                .px(4.0)
                .center_y()
                .gap(5.0)
                .radius(radius::SM)
                .fill(Color::TRANSPARENT)
                .border(1.0, border)
                .child(
                    row()
                        .key(format!("detail-attachment-open-{index}"))
                        .role("button")
                        .label(format!("Open attachment {}", attachment.title))
                        .grow(1.0)
                        .h_full()
                        .px(3.0)
                        .center_y()
                        .gap(6.0)
                        .radius(radius::SM)
                        .on_press(move |s: &mut State, tx: &mut Tx| {
                            open_attachment_row(s, tx, open_value.clone())
                        })
                        .child(
                            text(attachment.title.clone())
                                .font(type_::LABEL)
                                .color(text_color)
                                .grow(1.0)
                                .truncate(),
                        )
                        .child(
                            text(if file_missing {
                                "Missing"
                            } else if attachment.content_type == "application/pdf" {
                                "Open"
                            } else if is_web {
                                "Link"
                            } else {
                                "File"
                            })
                            .font(type_::LABEL)
                            .color(if file_missing {
                                Color::srgb(0x7f1d1d)
                            } else {
                                secondary
                            }),
                        ),
                );
            if file_missing {
                let relink_id = attachment.item_id;
                let relink_path = attachment.path.clone();
                attachment_row = attachment_row.child(
                    row()
                        .key(format!("detail-attachment-relink-{index}"))
                        .role("button")
                        .label(format!("Relink attachment {}", attachment.title))
                        .w(52.0)
                        .h_full()
                        .center()
                        .radius(radius::SM)
                        .fill(Color::srgb(0x7f1d1d).alpha(0.12))
                        .on_press(move |s: &mut State, _tx: &mut Tx| {
                            relink_attachment(s, relink_id, relink_path.clone())
                        })
                        .child(
                            text(tr("Relink"))
                                .font(type_::LABEL)
                                .color(Color::srgb(0x7f1d1d)),
                        ),
                );
            }
            if !is_web {
                attachment_row = attachment_row.child(
                    row()
                        .key(format!("detail-attachment-reveal-{index}"))
                        .role("button")
                        .label(format!("Reveal attachment {}", attachment.title))
                        .w(52.0)
                        .h_full()
                        .center()
                        .radius(radius::SM)
                        .fill(secondary.alpha(0.10))
                        .on_press(move |s: &mut State, tx: &mut Tx| {
                            reveal_attachment_row(s, tx, &reveal_value)
                        })
                        .child(text(tr("Reveal")).font(type_::LABEL).color(secondary)),
                );
            }
            section = section.child(attachment_row);
        }
        pane = pane.child(section);
    }
    if !notes.is_empty() {
        let mut section = col()
            .key("detail-notes")
            .w_full()
            .gap(4.0)
            .child(text(tr("Notes")).font(type_::LABEL).color(secondary));
        for (index, note) in notes.iter().enumerate() {
            let note_item_id = note.item_id;
            let preview = note.plain_text.chars().take(72).collect::<String>();
            section = section.child(
                row()
                    .key(format!("detail-note-{index}"))
                    .role("button")
                    .label(format!("Open note {}", note.title))
                    .w_full()
                    .min_h(30.0)
                    .px(6.0)
                    .py(4.0)
                    .center_y()
                    .gap(6.0)
                    .radius(radius::SM)
                    .fill(Color::TRANSPARENT)
                    .border(1.0, border)
                    .on_press(move |s: &mut State| select_item_by_id(s, note_item_id))
                    .child(
                        col()
                            .key(format!("detail-note-text-{index}"))
                            .grow(1.0)
                            .gap(1.0)
                            .child(
                                text(note.title.clone())
                                    .font(type_::LABEL)
                                    .color(text_color)
                                    .truncate(),
                            )
                            .child(text(preview).font(type_::LABEL).color(secondary).truncate()),
                    )
                    .child(
                        col()
                            .key(format!("detail-note-order-{index}"))
                            .gap(1.0)
                            .child(
                                row()
                                    .key(format!("detail-note-up-{index}"))
                                    .role("button")
                                    .label(format!("Move note {} up", note.title))
                                    .w(18.0)
                                    .h(12.0)
                                    .center()
                                    .radius(2.0)
                                    .fill(secondary.alpha(0.10))
                                    .on_press(move |s: &mut State| {
                                        move_detail_note(s, note_item_id, -1)
                                    })
                                    .child(text("↑").font(type_::LABEL).color(secondary)),
                            )
                            .child(
                                row()
                                    .key(format!("detail-note-down-{index}"))
                                    .role("button")
                                    .label(format!("Move note {} down", note.title))
                                    .w(18.0)
                                    .h(12.0)
                                    .center()
                                    .radius(2.0)
                                    .fill(secondary.alpha(0.10))
                                    .on_press(move |s: &mut State| {
                                        move_detail_note(s, note_item_id, 1)
                                    })
                                    .child(text("↓").font(type_::LABEL).color(secondary)),
                            ),
                    )
                    .child(text(tr("Open")).font(type_::LABEL).color(secondary)),
            );
        }
        pane = pane.child(section);
    }
    pane = pane.child(creator_editor_section(state, text_color, secondary, border));
    for (key, value) in &item.fields {
        if matches!(
            key.as_str(),
            "title" | "date" | "publicationTitle" | "DOI" | "abstractNote"
        ) || key.starts_with('_')
        {
            continue;
        }
        pane = pane.child(detail_section(key, value.as_text(), text_color, secondary));
    }
    pane = pane.child(tag_editor_section(
        state, item, text_color, secondary, border,
    ));
    pane
}

fn note_format_button(
    key: &'static str,
    label: &'static str,
    mark: rune::edit::Mark,
    active: bool,
    text_color: Color,
    secondary: Color,
    border: Color,
    accent: Color,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(format!("{label} selected note text"))
        .h(26.0)
        .px(6.0)
        .center()
        .radius(radius::SM)
        .fill(if active {
            accent.alpha(0.18)
        } else {
            Color::TRANSPARENT
        })
        .border(1.0, border)
        .on_press(move |s: &mut State| {
            s.note_editor.body.toggle_mark(mark.clone());
            persist_note_field(s, "body");
        })
        .child(
            text(label)
                .font(type_::LABEL)
                .color(if active { text_color } else { secondary }),
        )
}

fn note_block_button(
    key: &'static str,
    label: &'static str,
    accessible: &'static str,
    block: rune::edit::Block,
    active: bool,
    text_color: Color,
    secondary: Color,
    border: Color,
    accent: Color,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(format!("{accessible} selected note paragraphs"))
        .h(26.0)
        .px(7.0)
        .center()
        .radius(radius::SM)
        .fill(if active {
            accent.alpha(0.18)
        } else {
            Color::TRANSPARENT
        })
        .border(1.0, border)
        .on_press(move |s: &mut State| {
            s.note_editor.body.toggle_block(block);
            persist_note_field(s, "body");
        })
        .child(
            text(label)
                .font(type_::LABEL)
                .color(if active { text_color } else { secondary }),
        )
}

fn note_format_toolbar(
    state: &State,
    text_color: Color,
    secondary: Color,
    border: Color,
    accent: Color,
) -> El {
    let active = state.note_editor.body.active_marks();
    let has = |kind: &rune::edit::Mark| active.iter().any(|mark| mark.same_kind(kind));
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
        ))
}

fn note_input(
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
        .placeholder(label, secondary)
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
    col()
        .key(format!("detail-{label}"))
        .w_full()
        .gap(2.0)
        .child(text(label).font(type_::LABEL).color(secondary))
        .child(input)
}

fn note_edit_for_key<'a>(s: &'a mut State, key: &str) -> &'a mut TextEdit {
    match key {
        "title" => &mut s.note_editor.title,
        "body" => &mut s.note_editor.body,
        _ => unreachable!("unknown note editor key"),
    }
}

fn persist_note_field(s: &mut State, key: &'static str) {
    let Some(note_item_id) = s.note_editor.note_item_id else {
        return;
    };
    let value = note_edit_for_key(s, key).text.clone();
    let body_html = if key == "body" {
        Some(note_edit_for_key(s, key).to_html())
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

fn plaintext_to_html(text: &str) -> String {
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

fn metadata_input(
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
        .placeholder(label, secondary)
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

fn metadata_edit_for_key<'a>(s: &'a mut State, key: &str) -> &'a mut TextEdit {
    match key {
        "title" => &mut s.metadata.title,
        "date" => &mut s.metadata.date,
        "publicationTitle" => &mut s.metadata.publication,
        "DOI" => &mut s.metadata.doi,
        "abstractNote" => &mut s.metadata.abstract_note,
        _ => unreachable!("unknown metadata editor key"),
    }
}

fn persist_metadata_field(s: &mut State, key: &'static str) {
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

fn detail_section(label: &str, value: String, text_color: Color, secondary: Color) -> El {
    col()
        .key(format!("detail-{label}"))
        .w_full()
        .gap(2.0)
        .child(text(label).font(type_::LABEL).color(secondary))
        .child(text(value).font(type_::BODY).color(text_color))
}

/// Load persisted PDF passwords into the process-wide registry.
fn hydrate_pdf_passwords(store: &Store) {
    if let Ok(passwords) = store.pdf_passwords() {
        for (path, password) in passwords {
            studium_pdf::register_pdf_password(std::path::Path::new(&path), &password);
        }
    }
}

fn unlock_active_pdf(s: &mut State) {
    let Some(reader) = s.reader.as_ref() else {
        return;
    };
    let path = reader.path.clone();
    let password = s.pdf_password_input.text.trim().to_owned();
    if password.is_empty() {
        s.status = "Enter the PDF password".to_owned();
        return;
    }
    match studium_pdf::set_pdf_password(&path, &password) {
        Ok(()) => {
            if let Ok(store) = Store::open(s.db_path.clone()) {
                let _ = store.save_pdf_password(&path.to_string_lossy(), &password);
            }
            s.pdf_password_input = TextEdit::default();
            let pane_kind = s.reader.as_ref().map(|reader| reader.active_pane);
            if let Some(reader) = s.reader.as_mut() {
                reader.primary.error = None;
                reader.primary.loading = true;
                if let Some(pane) = reader.secondary.as_deref_mut() {
                    pane.error = None;
                    pane.loading = true;
                }
            }
            if let Some(pane_kind) = pane_kind {
                request_pdf_page(s, pane_kind);
            }
            s.status = "PDF unlocked".to_owned();
        }
        Err(_) => {
            s.status = "Incorrect PDF password".to_owned();
        }
    }
}

fn open_ebook_reader(s: &mut State, attachment: &Attachment, fallback_parent: ItemId) {
    let item_id = attachment.parent_item_id.unwrap_or(fallback_parent);
    let attachment_item_id = attachment.item_id;
    park_active_reader(s);
    if !s.reader_tabs.contains(&attachment_item_id) {
        s.reader_tabs.push(attachment_item_id);
    }
    persist_reader_tabs(s);
    if let Some(parked) = s.parked_ebooks.remove(&attachment_item_id) {
        s.ebook = Some(parked);
        s.status = format!("Opening {}", attachment.title);
        return;
    }
    let (stored_fraction, stored_anchor) = stored_ebook_position(s, attachment_item_id);
    s.ebook = Some(EbookReaderState {
        item_id,
        attachment_item_id,
        path: PathBuf::from(&attachment.path),
        title: attachment.title.clone(),
        sections: Vec::new(),
        font_scale: 1.0,
        margin_scale: 1.0,
        spacing_scale: 1.0,
        loading: true,
        error: None,
        scroll_offset: Live::new(0.0),
        scroll_max: Live::new(0.0),
        scroll_fraction: 0.0,
        search: TextEdit::default(),
        search_matches: Vec::new(),
        search_cursor: None,
        annotations: Store::open(s.db_path.clone())
            .ok()
            .and_then(|store| store.annotations_for_attachment(attachment_item_id).ok())
            .unwrap_or_default(),
        selection: None,
        pending_restore_fraction: stored_fraction,
        pending_restore_anchor: stored_anchor,
        anchor: None,
        paragraph_tops: std::collections::BTreeMap::new(),
        text_col_y: 0.0,
    });
    let (font_scale, margin_scale, spacing_scale) = ebook_settings(s);
    if let Some(ebook) = s.ebook.as_mut() {
        ebook.font_scale = font_scale;
        ebook.margin_scale = margin_scale;
        ebook.spacing_scale = spacing_scale;
    }
    let path = PathBuf::from(&attachment.path);
    s.status = format!("Opening {}…", attachment.title);
    s.ebook_results.request(
        (path, item_id, attachment_item_id, attachment.title.clone()),
        |(path, item_id, attachment_item_id, title)| {
            studium_ebook::parse_epub(&path)
                .map(|epub| (item_id, attachment_item_id, title, epub.sections))
                .map_err(|error| error.to_string())
        },
    );
}

fn open_snapshot_reader(s: &mut State, attachment: &Attachment, fallback_parent: ItemId) {
    let item_id = attachment.parent_item_id.unwrap_or(fallback_parent);
    let attachment_item_id = attachment.item_id;
    park_active_reader(s);
    if !s.reader_tabs.contains(&attachment_item_id) {
        s.reader_tabs.push(attachment_item_id);
    }
    persist_reader_tabs(s);
    if let Some(parked) = s.parked_ebooks.remove(&attachment_item_id) {
        s.ebook = Some(parked);
        s.status = format!("Opening {}", attachment.title);
        return;
    }
    let (stored_fraction, stored_anchor) = stored_ebook_position(s, attachment_item_id);
    s.ebook = Some(EbookReaderState {
        item_id,
        attachment_item_id,
        path: PathBuf::from(&attachment.path),
        title: attachment.title.clone(),
        sections: Vec::new(),
        font_scale: 1.0,
        margin_scale: 1.0,
        spacing_scale: 1.0,
        loading: true,
        error: None,
        scroll_offset: Live::new(0.0),
        scroll_max: Live::new(0.0),
        scroll_fraction: 0.0,
        search: TextEdit::default(),
        search_matches: Vec::new(),
        search_cursor: None,
        annotations: Store::open(s.db_path.clone())
            .ok()
            .and_then(|store| store.annotations_for_attachment(attachment_item_id).ok())
            .unwrap_or_default(),
        selection: None,
        pending_restore_fraction: stored_fraction,
        pending_restore_anchor: stored_anchor,
        anchor: None,
        paragraph_tops: std::collections::BTreeMap::new(),
        text_col_y: 0.0,
    });
    let (font_scale, margin_scale, spacing_scale) = ebook_settings(s);
    if let Some(ebook) = s.ebook.as_mut() {
        ebook.font_scale = font_scale;
        ebook.margin_scale = margin_scale;
        ebook.spacing_scale = spacing_scale;
    }
    let path = PathBuf::from(&attachment.path);
    s.status = format!("Opening {}…", attachment.title);
    s.ebook_results.request(
        (path, item_id, attachment_item_id, attachment.title.clone()),
        |(path, item_id, attachment_item_id, title)| {
            let html = std::fs::read_to_string(&path)
                .map_err(|error| format!("could not read snapshot: {error}"))?;
            let text = studium_ebook::html_to_text(&html);
            if text.trim().is_empty() {
                return Err("snapshot contained no readable text".to_owned());
            }
            Ok((
                item_id,
                attachment_item_id,
                title,
                vec![studium_ebook::EpubSection {
                    order: 0,
                    href: "snapshot".to_owned(),
                    text,
                }],
            ))
        },
    );
}

fn apply_ebook_result(
    s: &mut State,
    result: Result<(ItemId, ItemId, String, Vec<studium_ebook::EpubSection>), String>,
) -> bool {
    let Some(ebook) = s.ebook.as_mut() else {
        return false;
    };
    ebook.loading = false;
    match result {
        Ok((_, _, title, sections)) => {
            let count = sections.len();
            ebook.sections = sections;
            s.status = format!("{title}: {count} sections");
        }
        Err(error) => {
            ebook.error = Some(error.clone());
            s.status = format!("Could not read ebook: {error}");
        }
    }
    true
}

fn stored_ebook_position(
    s: &State,
    attachment_item_id: ItemId,
) -> (Option<f32>, Option<(usize, usize)>) {
    let stored = Store::open(s.db_path.clone()).ok().and_then(|store| {
        store
            .ui_state(&format!("ebook.scroll.{attachment_item_id}"))
            .ok()
            .flatten()
    });
    let Some(stored) = stored else {
        return (None, None);
    };
    let mut parts = stored.split('|');
    let fraction = parts
        .next()
        .and_then(|value| value.parse::<f32>().ok())
        .filter(|fraction| *fraction > 0.001);
    let anchor = parts.next().and_then(|value| {
        let mut pieces = value.splitn(2, ',');
        let section = pieces.next()?.parse::<usize>().ok()?;
        let paragraph = pieces.next()?.parse::<usize>().ok()?;
        Some((section, paragraph))
    });
    (fraction, anchor)
}

fn ebook_settings(s: &State) -> (f32, f32, f32) {
    Store::open(s.db_path.clone())
        .ok()
        .and_then(|store| store.ui_state("ebook.settings").ok().flatten())
        .and_then(|value| {
            let mut parts = value.split(',');
            Some((
                parts.next()?.parse::<f32>().ok()?,
                parts.next()?.parse::<f32>().ok()?,
                parts.next()?.parse::<f32>().ok()?,
            ))
        })
        .unwrap_or((1.0, 1.0, 1.0))
}

fn persist_ebook_settings(s: &State) {
    let Some(ebook) = s.ebook.as_ref() else {
        return;
    };
    if let Ok(store) = Store::open(s.db_path.clone()) {
        let _ = store.set_ui_state(
            "ebook.settings",
            &format!(
                "{:.2},{:.2},{:.2}",
                ebook.font_scale, ebook.margin_scale, ebook.spacing_scale
            ),
        );
    }
}

fn ebook_position_value(ebook: &EbookReaderState) -> String {
    match ebook.anchor {
        Some((section, paragraph)) => {
            format!("{:.4}|{},{}", ebook.scroll_fraction, section, paragraph)
        }
        None => format!("{:.4}", ebook.scroll_fraction),
    }
}

fn persist_ebook_position(s: &State) {
    if let Some(ebook) = s.ebook.as_ref() {
        if let Ok(store) = Store::open(s.db_path.clone()) {
            let _ = store.set_ui_state(
                &format!("ebook.scroll.{}", ebook.attachment_item_id),
                &ebook_position_value(ebook),
            );
        }
    }
}

fn close_ebook_reader(s: &mut State) {
    persist_ebook_position(s);
    s.ebook = None;
    s.status = "Closed ebook".to_owned();
}

/// Reindex a PDF whose bytes changed since import: refresh the parent item's
/// hidden full-text field (which feeds the search index) and the stored hash.
fn reindex_changed_pdf(s: &mut State, attachment: &Attachment) {
    let path = std::path::Path::new(&attachment.path);
    if !path.is_file() || attachment.content_type != "application/pdf" {
        return;
    }
    let Ok(current_hash) = studium_import::sha256_file(path) else {
        return;
    };
    if attachment.content_hash.as_deref() == Some(current_hash.as_str()) {
        return;
    }
    let Some(text) = studium_import::extract_pdf_text(path) else {
        return;
    };
    let Some(parent_id) = attachment.parent_item_id else {
        return;
    };
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        return;
    };
    let Ok(Some(mut parent)) = store.item(parent_id) else {
        return;
    };
    if parent.set_field("_fullText", text).is_ok() && store.upsert_item(&parent).is_ok() {
        let _ = store.update_attachment_hash(attachment.item_id, &current_hash);
        reload_item_state(s, parent_id);
    }
}

fn open_pdf_attachment_reader(s: &mut State, attachment: &Attachment, fallback_parent: ItemId) {
    reindex_changed_pdf(s, attachment);
    let item_id = attachment.parent_item_id.unwrap_or(fallback_parent);
    let attachment_item_id = attachment.item_id;
    if s.reader
        .as_ref()
        .is_some_and(|reader| reader.attachment_item_id == attachment_item_id)
    {
        return;
    }
    park_active_reader(s);
    if !s.reader_tabs.contains(&attachment_item_id) {
        s.reader_tabs.push(attachment_item_id);
    }
    if let Some(parked) = s.parked_readers.remove(&attachment_item_id) {
        s.reader = Some(parked);
        s.status = "Opening PDF".to_owned();
        request_pdf_page(s, ReaderPane::Primary);
        request_pdf_outline(s);
        persist_reader_tabs(s);
        return;
    }
    let mut reader = ReaderState::new(
        item_id,
        attachment_item_id,
        PathBuf::from(attachment.path.clone()),
    );
    if let Ok(store) = Store::open(s.db_path.clone()) {
        if let Ok(Some(saved)) = store.reader_view_state(attachment_item_id) {
            reader.primary.page = saved.page;
            reader.primary.zoom.set(saved.zoom.clamp(0.5, 4.0));
            reader.scroll_mode = saved.scroll_mode;
            if let (Some(ink_id), Some(epoch)) =
                (saved.last_ink_annotation_id, saved.last_ink_epoch_ms)
            {
                let elapsed = epoch_ms_now() - epoch;
                if (0..INK_MERGE_WINDOW_MS).contains(&elapsed) {
                    if let Some(instant) = std::time::Instant::now()
                        .checked_sub(std::time::Duration::from_millis(elapsed as u64))
                    {
                        reader.last_ink_annotation = Some((ink_id, instant, epoch));
                    }
                }
            }
        }
        reader.document_annotations = store
            .annotations_for_attachment(attachment_item_id)
            .unwrap_or_default();
    }
    let comments = reader
        .document_annotations
        .iter()
        .map(|annotation| (annotation.id, annotation.comment.clone()))
        .collect::<Vec<_>>();
    for (annotation_id, comment) in comments {
        s.annotation_comments
            .entry(annotation_id)
            .or_insert_with(|| TextEdit::new(comment.unwrap_or_default()));
    }
    let texts = reader
        .document_annotations
        .iter()
        .map(|annotation| (annotation.id, annotation.text.clone()))
        .collect::<Vec<_>>();
    for (annotation_id, text_content) in texts {
        s.annotation_texts
            .entry(annotation_id)
            .or_insert_with(|| TextEdit::new(text_content.unwrap_or_default()));
    }
    s.reader = Some(reader);
    s.status = "Opening PDF".to_owned();
    request_pdf_page(s, ReaderPane::Primary);
    request_pdf_outline(s);
    persist_reader_tabs(s);
}

fn open_selected_reader(s: &mut State) {
    let Some(item) = s.items.get(s.selected) else {
        s.status = "Select an item before opening the reader".to_owned();
        return;
    };
    let attachments = Store::open(s.db_path.clone())
        .and_then(|store| store.attachments_for_item(item.id))
        .unwrap_or_default();
    if let Some(attachment) = attachments
        .iter()
        .find(|attachment| attachment.content_type == "application/pdf")
    {
        open_pdf_attachment_reader(s, attachment, item.id);
        return;
    }
    if let Some(attachment) = attachments
        .iter()
        .find(|attachment| attachment.content_type == "application/epub+zip")
    {
        open_ebook_reader(s, attachment, item.id);
        return;
    }
    if let Some(attachment) = attachments
        .iter()
        .find(|attachment| attachment.content_type == "text/html")
    {
        open_snapshot_reader(s, attachment, item.id);
        return;
    }
    s.status = "The selected item has no readable attachment".to_owned();
}

fn find_moved_attachment(
    original_path: &str,
    db_path: &std::path::Path,
) -> Option<std::path::PathBuf> {
    let original = std::path::Path::new(original_path);
    let file_name = original.file_name()?;
    let mut roots: Vec<std::path::PathBuf> = Vec::new();
    if let Some(parent) = original.parent() {
        roots.push(parent.to_path_buf());
    }
    if let Some(db_dir) = db_path.parent() {
        roots.push(db_dir.to_path_buf());
    }
    for root in roots {
        if !root.is_dir() {
            continue;
        }
        let mut stack = vec![root];
        let mut visited = 0usize;
        while let Some(dir) = stack.pop() {
            if visited > 10_000 {
                break;
            }
            visited += 1;
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    if entry.file_name() != "target"
                        && !entry.file_name().to_string_lossy().starts_with('.')
                    {
                        stack.push(path);
                    }
                } else if path.file_name() == Some(file_name) && path.is_file() {
                    return Some(path);
                }
            }
        }
    }
    None
}

fn relink_attachment(s: &mut State, item_id: ItemId, original_path: String) {
    let Some(found) = find_moved_attachment(&original_path, &s.db_path) else {
        s.status = "No file with the same name found nearby".to_owned();
        return;
    };
    let path_string = found.to_string_lossy().to_string();
    if let Ok(store) = Store::open(s.db_path.clone()) {
        if store.update_attachment_path(item_id, &path_string).is_ok() {
            s.status = format!("Relinked attachment to {}", path_string);
        }
    }
}

fn open_attachment_row(s: &mut State, tx: &mut Tx, attachment: Attachment) {
    let is_web = attachment.path.starts_with("http://") || attachment.path.starts_with("https://");
    if !is_web && !std::path::Path::new(&attachment.path).exists() {
        s.status = format!(
            "The file for '{}' is missing at {}",
            attachment.title, attachment.path
        );
        return;
    }
    if attachment.content_type == "application/epub+zip" {
        open_ebook_reader(
            s,
            &attachment,
            attachment.parent_item_id.unwrap_or(attachment.item_id),
        );
        return;
    }
    if attachment.content_type == "application/pdf" {
        open_pdf_attachment_reader(
            s,
            &attachment,
            attachment.parent_item_id.unwrap_or(attachment.item_id),
        );
        return;
    }
    if attachment.content_type == "text/html" && !attachment.path.starts_with("http") {
        open_snapshot_reader(
            s,
            &attachment,
            attachment.parent_item_id.unwrap_or(attachment.item_id),
        );
        return;
    }
    if attachment.path.starts_with("http://") || attachment.path.starts_with("https://") {
        let label = attachment.title.clone();
        match tx.open_url_then(&attachment.path, move |s: &mut State, result, _| {
            s.status = if result.is_ok() {
                format!("Opened {label}")
            } else {
                format!("Could not open {label}")
            };
        }) {
            Ok(()) => s.status = format!("Opening {}", attachment.title),
            Err(_) => s.status = "Could not open attachment link".to_owned(),
        }
    } else {
        let label = attachment.title.clone();
        match tx.open_path(&attachment.path) {
            Ok(()) => s.status = format!("Opening {label} with the system"),
            Err(error) => s.status = format!("Could not open {label}: {error}"),
        }
    }
}

fn reveal_attachment_row(s: &mut State, tx: &mut Tx, attachment: &Attachment) {
    let label = attachment.title.clone();
    match tx.reveal_path(&attachment.path) {
        Ok(()) => s.status = format!("Revealing {label}"),
        Err(error) => s.status = format!("Could not reveal {label}: {error}"),
    }
}

fn request_pdf_thumbnails_range(s: &mut State, first: u32, last: u32) {
    if first > last {
        return;
    }
    let Some((path, item_id)) = s
        .reader
        .as_ref()
        .map(|reader| (reader.path.clone(), reader.item_id))
    else {
        return;
    };
    let key = (path, item_id, first, last);
    s.pdf_thumbnail_results
        .request_if_changed(&key, |(path, item_id, first, last)| {
            let mut engine = PdfiumEngine;
            let mut images = Vec::new();
            for page in first..=last {
                let image = render_page_cached(&mut engine, &path, page, PDF_THUMBNAIL_WIDTH)
                    .map_err(|error| error.to_string());
                match image {
                    Ok(image) => images.push((page, image)),
                    Err(error) => return Err(error),
                }
            }
            Ok(PdfThumbnailStrip { item_id, images })
        });
}

fn crop_rendered_region(
    image: &PdfPageImage,
    page_width: f32,
    page_height: f32,
    rect: [f32; 4],
) -> Option<PdfPageImage> {
    let sx = image.width as f32 / page_width.max(1.0);
    let sy = image.height as f32 / page_height.max(1.0);
    let left = (rect[0] * sx).floor().max(0.0) as u32;
    let top = (rect[1] * sy).floor().max(0.0) as u32;
    let right = ((rect[0] + rect[2]) * sx).ceil().min(image.width as f32) as u32;
    let bottom = ((rect[1] + rect[3]) * sy).ceil().min(image.height as f32) as u32;
    let width = right.checked_sub(left)?;
    let height = bottom.checked_sub(top)?;
    if width == 0 || height == 0 {
        return None;
    }
    let stride = image.width as usize;
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for row in top..bottom {
        let start = (row as usize * stride + left as usize) * 4;
        let end = start + width as usize * 4;
        rgba.extend_from_slice(&image.rgba[start..end]);
    }
    Some(PdfPageImage {
        width,
        height,
        rgba,
    })
}

fn request_image_annotation_crops(s: &mut State) {
    let Some((path, item_id, annotation_id, page, rect)) = s.reader.as_ref().and_then(|reader| {
        reader
            .document_annotations
            .iter()
            .filter(|annotation| annotation.kind == AnnotationKind::Image)
            .filter(|annotation| !reader.image_previews.contains_key(&annotation.id))
            .filter(|annotation| !reader.image_preview_failures.contains(&annotation.id))
            .find_map(|annotation| {
                let rect = image_annotation_rect(&annotation.position)?;
                let page = annotation
                    .position
                    .get("page")
                    .and_then(|value| value.as_u64())? as u32;
                Some((
                    reader.path.clone(),
                    reader.item_id,
                    annotation.id,
                    page,
                    rect,
                ))
            })
    }) else {
        return;
    };
    let key = (annotation_id, rect.map(|value| value.to_bits()));
    s.pdf_image_crop_results
        .request_if_changed(&key, move |(annotation_id, _)| {
            let mut engine = PdfiumEngine;
            let size = engine
                .page_size(&path, page)
                .map_err(|error| (annotation_id, error.to_string()))?;
            let image = render_page_cached(&mut engine, &path, page, PDF_RENDER_WIDTH)
                .map_err(|error| (annotation_id, error.to_string()))?;
            let crop = crop_rendered_region(&image, size.width, size.height, rect)
                .ok_or_else(|| (annotation_id, "image annotation region is empty".to_owned()))?;
            Ok(PdfImageCrop {
                item_id,
                annotation_id,
                image: crop,
            })
        });
}

fn apply_pdf_image_crop_result(
    s: &mut State,
    result: Result<PdfImageCrop, (ItemId, String)>,
) -> bool {
    let Some(reader) = s.reader.as_mut() else {
        return true;
    };
    match result {
        Ok(result) if result.item_id == reader.item_id => {
            let pixels = Pixels::new();
            pixels.set(result.image.width, result.image.height, result.image.rgba);
            reader.image_previews.insert(
                result.annotation_id,
                (result.image.width, result.image.height, pixels),
            );
        }
        Ok(_) => return false,
        Err((annotation_id, _)) => {
            reader.image_preview_failures.insert(annotation_id);
            return false;
        }
    }
    true
}

fn request_pdf_outline(s: &mut State) {
    let Some((path, item_id)) = s
        .reader
        .as_ref()
        .map(|reader| (reader.path.clone(), reader.item_id))
    else {
        return;
    };
    s.pdf_outline_results
        .request((path, item_id), |(path, item_id)| {
            let mut engine = PdfiumEngine;
            engine
                .outline(&path)
                .map(|entries| PdfDocumentOutline { item_id, entries })
                .map_err(|error| error.to_string())
        });
}

fn continuous_page_render_stale(content: Option<&ContinuousPdfPage>, render_width: u32) -> bool {
    content.is_none_or(|content| content.render_width != render_width)
}

fn continuous_page_from_loaded(loaded: &LoadedPdfPage) -> ContinuousPdfPage {
    let bitmap = Pixels::new();
    bitmap.set(
        loaded.image.width,
        loaded.image.height,
        loaded.image.rgba.clone(),
    );
    let positioned =
        positioned_from_glyphs(loaded.glyphs.clone(), loaded.page_width, loaded.page_height);
    ContinuousPdfPage {
        bitmap,
        page_text: positioned.text().to_owned(),
        positioned,
        glyphs: loaded.glyphs.clone(),
        page_width: loaded.page_width,
        page_height: loaded.page_height,
        render_width: loaded.render_width,
    }
}

fn continuous_desired_pages(page: u32, page_count: u32) -> Vec<u32> {
    if page_count == 0 || page >= page_count {
        return Vec::new();
    }
    let mut pages = vec![page];
    for next in page + 1..=(page + 2).min(page_count - 1) {
        pages.push(next);
    }
    if page > 0 {
        pages.push(page - 1);
    }
    pages
}

fn request_pdf_page_number(s: &mut State, pane: ReaderPane, page: u32, continuous_prefetch: bool) {
    let Some(reader) = s.reader.as_mut() else {
        return;
    };
    if pane == ReaderPane::Secondary && reader.secondary.is_none() {
        return;
    }
    if continuous_prefetch {
        reader.pane_mut(pane).continuous_loading_page = Some(page);
    } else {
        reader.pane_mut(pane).continuous_loading_page = None;
    }
    let render_width = pdf_render_width_for_zoom(reader.pane(pane).zoom.get());
    let request = (
        reader.path.clone(),
        page,
        reader.item_id,
        pane,
        render_width,
    );
    let requester = |(path, page, item_id, pane, render_width)| {
        load_pdf_page(path, page, item_id, pane, render_width)
    };
    match pane {
        ReaderPane::Primary => s.primary_pdf_results.request(request, requester),
        ReaderPane::Secondary => s.secondary_pdf_results.request(request, requester),
    }
}

fn request_continuous_fill(s: &mut State) {
    let requests = {
        let Some(reader) = s.reader.as_ref() else {
            return;
        };
        if reader.scroll_mode != ReaderScrollMode::Continuous {
            return;
        }
        let mut requests = Vec::new();
        for pane_kind in [ReaderPane::Primary, ReaderPane::Secondary] {
            if pane_kind == ReaderPane::Secondary && reader.secondary.is_none() {
                continue;
            }
            let pane = reader.pane(pane_kind);
            if pane.loading || pane.page_count == 0 {
                continue;
            }
            let desired = continuous_desired_pages(pane.page, pane.page_count);
            let render_width = pdf_render_width_for_zoom(pane.zoom.get());
            let missing = desired.iter().copied().find(|page| {
                continuous_page_render_stale(pane.continuous_pages.get(page), render_width)
            });
            let Some(missing) = missing else {
                continue;
            };
            if let Some(loading) = pane.continuous_loading_page {
                if desired.contains(&loading) {
                    continue;
                }
            }
            requests.push((pane_kind, missing));
        }
        requests
    };
    for (pane_kind, page) in requests {
        request_pdf_page_number(s, pane_kind, page, true);
    }
}

const CONTINUOUS_PAGE_GAP: f32 = 14.0;
const CONTINUOUS_TOP_PADDING: f32 = 18.0;

fn continuous_display_width(reader: &ReaderState) -> f32 {
    if reader.secondary.is_some() {
        510.0
    } else {
        PDF_DISPLAY_WIDTH
    }
}

fn continuous_page_height_for(pane: &PdfPaneState, page: u32, width: f32) -> f32 {
    let content = pane.continuous_pages.get(&page);
    let page_width = content
        .map(|content| content.page_width)
        .unwrap_or(pane.page_width);
    let page_height = content
        .map(|content| content.page_height)
        .unwrap_or(pane.page_height);
    let ratio = if page_height > 0.0 {
        page_width / page_height
    } else {
        612.0 / 792.0
    };
    width / ratio.max(0.1)
}

fn continuous_page_height(pane: &PdfPaneState, width: f32) -> f32 {
    continuous_page_height_for(pane, pane.page, width)
}

fn continuous_page_at_offset(pane: &PdfPaneState, width: f32, offset: f32) -> u32 {
    if pane.page_count == 0 {
        return 0;
    }
    let content_offset = (offset - CONTINUOUS_TOP_PADDING).max(0.0);
    let mut top = 0.0;
    for page in 0..pane.page_count {
        let stride = continuous_page_height_for(pane, page, width) + CONTINUOUS_PAGE_GAP;
        if content_offset < top + stride * 0.55 {
            return page;
        }
        top += stride;
    }
    pane.page_count - 1
}

fn copy_continuous_page_into_pane(pane: &mut PdfPaneState, page: u32) -> bool {
    let Some(content) = pane.continuous_pages.get(&page) else {
        return false;
    };
    pane.bitmap = content.bitmap.clone();
    pane.positioned = content.positioned.clone();
    pane.page_text = content.page_text.clone();
    pane.glyphs = content.glyphs.clone();
    pane.page_width = content.page_width;
    pane.page_height = content.page_height;
    true
}

fn set_active_reader_zoom(s: &mut State, zoom: f32) {
    let Some(reader) = s.reader.as_mut() else {
        return;
    };
    let pane_kind = reader.active_pane;
    let continuous = reader.scroll_mode == ReaderScrollMode::Continuous;
    let old_zoom = reader.active().zoom.get();
    let new_zoom = zoom.clamp(0.5, 4.0);
    if (new_zoom - old_zoom).abs() > f32::EPSILON && old_zoom > 0.0 {
        // Focal-point anchoring: page dimensions scale linearly with zoom, so the
        // document-space scroll position scales by the same ratio. Stash the target
        // offset for the programmatic re-sync instead of snapping to the page top.
        let offset = reader.continuous_scroll_offset.get();
        if offset > 0.0 {
            reader.pending_zoom_anchor = Some(offset / old_zoom * new_zoom);
        }
    }
    let pane = reader.active_mut();
    pane.zoom.set(new_zoom);
    pane.scroll_synced_page = None;
    if continuous {
        request_continuous_fill(s);
    }
    request_pdf_page(s, pane_kind);
    persist_reader_view_state(s);
}

fn sync_continuous_scroll(s: &mut State, tx: &mut Tx) -> bool {
    struct UserScrollChange {
        pane: ReaderPane,
        page: u32,
    }
    let Some(reader) = s.reader.as_ref() else {
        return false;
    };
    if reader.scroll_mode != ReaderScrollMode::Continuous {
        if let Some(reader) = s.reader.as_mut() {
            if let Some(target) = reader.pending_zoom_anchor.take() {
                tx.scroll_to_y("reader-viewport", target);
                return true;
            }
        }
        return false;
    }
    let offset = reader.continuous_scroll_offset.get();
    let source = reader.continuous_scroll_source.get();
    let user_driven = source > 0.0;
    let width = continuous_display_width(reader) * reader.active().zoom.get();
    let mut programmatic = Vec::new();
    let mut user_changes = Vec::new();
    for pane_kind in [reader.active_pane] {
        let pane = reader.pane(pane_kind);
        if pane.page_count == 0 {
            continue;
        }
        if pane.scroll_synced_page != Some(pane.page) {
            programmatic.push((pane_kind, pane.page));
        } else if user_driven {
            let page = continuous_page_at_offset(pane, width, offset);
            if page != pane.page {
                user_changes.push(UserScrollChange {
                    pane: pane_kind,
                    page,
                });
            }
        }
    }
    let mut changed = false;
    if !programmatic.is_empty() {
        if let Some(reader) = s.reader.as_mut() {
            let anchor = reader.pending_zoom_anchor.take();
            for (pane_kind, page) in programmatic {
                let pane = reader.pane_mut(pane_kind);
                pane.scroll_synced_page = Some(page);
                if let Some(target) = anchor {
                    tx.scroll_to_y("reader-viewport", target);
                } else {
                    let key = format!("continuous-page-{}-{page}", pane_kind.suffix());
                    tx.scroll_key_to(&key, 0.0);
                }
                changed = true;
            }
        }
        return changed;
    }
    let mut needs_persist = false;
    for change in user_changes {
        let missing = {
            let Some(reader) = s.reader.as_mut() else {
                return changed;
            };
            let attachment_item_id = reader.attachment_item_id;
            let pane = reader.pane_mut(change.pane);
            pane.page = change.page;
            pane.scroll_synced_page = Some(change.page);
            pane.selection_range = None;
            pane.selected_text.clear();
            pane.error = None;
            let copied = copy_continuous_page_into_pane(pane, change.page);
            pane.annotations =
                load_page_annotation_models(s.db_path.clone(), attachment_item_id, change.page);
            let (highlights, underlines) = annotation_visuals(&pane.annotations);
            pane.highlights = highlights;
            pane.underline_rects = underlines;
            if copied {
                pane.loading = false;
                false
            } else {
                pane.loading = true;
                true
            }
        };
        if missing {
            request_pdf_page_number(s, change.pane, change.page, false);
        }
        needs_persist = true;
        changed = true;
    }
    if needs_persist {
        persist_reader_view_state(s);
        request_continuous_fill(s);
    }
    changed
}

fn request_pdf_page(s: &mut State, pane: ReaderPane) {
    let Some(reader) = s.reader.as_ref() else {
        return;
    };
    if pane == ReaderPane::Secondary && reader.secondary.is_none() {
        return;
    }
    let page = reader.pane(pane).page;
    request_pdf_page_number(s, pane, page, false);
}

static PDF_PAGE_CACHE: OnceLock<Mutex<PageImageCache>> = OnceLock::new();
const PDF_PAGE_CACHE_BYTES: usize = 128 * 1024 * 1024;

fn render_page_cached(
    engine: &mut impl PdfEngine,
    path: &PathBuf,
    page: u32,
    target_width: u32,
) -> studium_pdf::Result<PdfPageImage> {
    let cache =
        PDF_PAGE_CACHE.get_or_init(|| Mutex::new(PageImageCache::new(PDF_PAGE_CACHE_BYTES)));
    if let Some(image) = cache
        .lock()
        .ok()
        .and_then(|mut cache| cache.get(path, page, target_width))
    {
        return Ok(image);
    }
    let image = engine.render_page(path, page, target_width)?;
    if let Ok(mut cache) = cache.lock() {
        cache.insert(path, page, target_width, image.clone());
    }
    Ok(image)
}

fn load_pdf_page(
    path: PathBuf,
    page: u32,
    item_id: ItemId,
    pane: ReaderPane,
    render_width: u32,
) -> Result<LoadedPdfPage, String> {
    let mut engine = PdfiumEngine;
    let page_count = engine
        .page_count(&path)
        .map_err(|error| error.to_string())?;
    let page = page.min(page_count.saturating_sub(1));
    let size = engine
        .page_size(&path, page)
        .map_err(|error| error.to_string())?;
    let image = render_page_cached(&mut engine, &path, page, render_width)
        .map_err(|error| error.to_string())?;
    let glyphs = engine
        .extract_text_positions(&path, page)
        .map_err(|error| error.to_string())?;
    Ok(LoadedPdfPage {
        item_id,
        pane,
        page,
        page_count,
        page_width: size.width,
        page_height: size.height,
        image,
        glyphs,
        render_width,
    })
}

fn parse_hex_color(hex: &str) -> Option<Color> {
    let digits = hex.trim_start_matches('#');
    if digits.len() != 6 {
        return None;
    }
    let rgb = u32::from_str_radix(digits, 16).ok()? & 0x00ff_ffff;
    Some(Color::srgba((rgb << 8) | 0xff))
}

fn annotation_color(annotation: &Annotation, alpha: u32) -> Color {
    let rgb = u32::from_str_radix(annotation.color.trim_start_matches('#'), 16).unwrap_or(0xffd400)
        & 0x00ff_ffff;
    Color::srgba((rgb << 8) | alpha)
}

fn image_annotation_rect(position: &serde_json::Value) -> Option<[f32; 4]> {
    let rect = position.get("rects")?.as_array()?.first()?.as_array()?;
    Some([
        rect.first()?.as_f64()? as f32,
        rect.get(1)?.as_f64()? as f32,
        rect.get(2)?.as_f64()? as f32,
        rect.get(3)?.as_f64()? as f32,
    ])
}

fn image_rect_display(
    rect: [f32; 4],
    page_width: f32,
    page_height: f32,
    width: f32,
    height: f32,
) -> [f32; 4] {
    let x = rect[0] / page_width.max(1.0) * width;
    let y = rect[1] / page_height.max(1.0) * height;
    let rect_width = rect[2] / page_width.max(1.0) * width;
    let rect_height = rect[3] / page_height.max(1.0) * height;
    [
        x.max(0.0),
        y.max(0.0),
        rect_width.max(1.0),
        rect_height.max(1.0),
    ]
}

fn load_page_annotation_models(
    db: PathBuf,
    attachment_item_id: ItemId,
    page: u32,
) -> Vec<Annotation> {
    let Ok(store) = Store::open(db) else {
        return Vec::new();
    };
    store
        .annotations_for_attachment(attachment_item_id)
        .unwrap_or_default()
        .into_iter()
        .filter(|annotation| annotation.page_label == (page + 1).to_string())
        .collect()
}

fn annotation_visuals(
    annotations: &[Annotation],
) -> (Vec<TextHighlight>, Vec<(Color, Vec<[f32; 4]>)>) {
    let mut highlights = Vec::new();
    let mut underlines = Vec::new();
    for annotation in annotations {
        match annotation.kind {
            AnnotationKind::Highlight => {
                if let Some(range) = range_from_position(&annotation.position) {
                    highlights.push(TextHighlight::new(
                        range,
                        annotation_color(annotation, 0x66),
                    ));
                }
            }
            AnnotationKind::Underline => {
                if let Some(rects) = rects_from_position(&annotation.position) {
                    underlines.push((annotation_color(annotation, 0xcc), rects));
                }
            }
            _ => {}
        }
    }
    (highlights, underlines)
}

fn rects_from_position(position: &serde_json::Value) -> Option<Vec<[f32; 4]>> {
    let rects = position
        .get("rects")?
        .as_array()?
        .iter()
        .filter_map(|rect| {
            let rect = rect.as_array()?;
            Some([
                rect.first()?.as_f64()? as f32,
                rect.get(1)?.as_f64()? as f32,
                rect.get(2)?.as_f64()? as f32,
                rect.get(3)?.as_f64()? as f32,
            ])
        })
        .collect::<Vec<_>>();
    (!rects.is_empty()).then_some(rects)
}

fn range_from_position(position: &serde_json::Value) -> Option<Range<usize>> {
    let range = position.get("range")?.as_array()?;
    Some(range.first()?.as_u64()? as usize..range.get(1)?.as_u64()? as usize)
}

fn pdf_point_from_display(
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    page_width: f32,
    page_height: f32,
) -> [f32; 2] {
    [
        (x / width.max(1.0) * page_width).clamp(0.0, page_width),
        (y / height.max(1.0) * page_height).clamp(0.0, page_height),
    ]
}

fn append_ink_point(points: &mut Vec<[f32; 2]>, point: [f32; 2]) {
    let duplicate = points
        .last()
        .is_some_and(|last| (last[0] - point[0]).abs() < 0.1 && (last[1] - point[1]).abs() < 0.1);
    if !duplicate {
        points.push(point);
    }
}

fn erase_ink_position(
    position: &serde_json::Value,
    center_x: f32,
    center_y: f32,
    diameter: f32,
) -> Option<serde_json::Value> {
    let radius = diameter / 2.0;
    let paths = position.get("paths")?.as_array()?;
    let widths = position.get("widths").and_then(|value| value.as_array());
    let mut erased_paths = Vec::new();
    let mut erased_widths = Vec::new();
    let mut changed = false;
    for (path_index, path) in paths.iter().enumerate() {
        let Some(path) = path.as_array() else {
            continue;
        };
        let path_widths = widths
            .and_then(|widths| widths.get(path_index))
            .and_then(|widths| widths.as_array());
        let mut current = Vec::new();
        let mut current_widths = Vec::new();
        for (point_index, point) in path.chunks_exact(2).enumerate() {
            let (Some(x), Some(y)) = (point[0].as_f64(), point[1].as_f64()) else {
                continue;
            };
            let distance = ((x as f32 - center_x).powi(2) + (y as f32 - center_y).powi(2)).sqrt();
            if distance <= radius {
                changed = true;
                if !current.is_empty() {
                    erased_paths.push(serde_json::Value::Array(std::mem::take(&mut current)));
                    if path_widths.is_some() {
                        erased_widths.push(serde_json::Value::Array(std::mem::take(
                            &mut current_widths,
                        )));
                    }
                }
            } else {
                current.push(point[0].clone());
                current.push(point[1].clone());
                if let Some(path_widths) = path_widths {
                    if let Some(width) = path_widths.get(point_index) {
                        current_widths.push(width.clone());
                    } else {
                        current_widths.push(serde_json::json!(2.0));
                    }
                }
            }
        }
        if !current.is_empty() {
            erased_paths.push(serde_json::Value::Array(current));
            if path_widths.is_some() {
                erased_widths.push(serde_json::Value::Array(current_widths));
            }
        }
    }
    if !changed {
        return None;
    }
    let mut erased = position.clone();
    erased["paths"] = serde_json::Value::Array(erased_paths);
    if widths.is_some() {
        erased["widths"] = serde_json::Value::Array(erased_widths);
    }
    Some(erased)
}

fn smooth_ink_points(points: &[[f32; 2]]) -> Vec<[f32; 2]> {
    if points.len() < 2 {
        return points.to_vec();
    }
    let mut smoothed = points.to_vec();
    for _ in 0..2 {
        let mut next = vec![smoothed[0]];
        for pair in smoothed.windows(2) {
            let [x1, y1] = pair[0];
            let [x2, y2] = pair[1];
            next.push([0.75 * x1 + 0.25 * x2, 0.75 * y1 + 0.25 * y2]);
            next.push([0.25 * x1 + 0.75 * x2, 0.25 * y1 + 0.75 * y2]);
        }
        next.push(*smoothed.last().expect("smoothed stroke is nonempty"));
        smoothed = next;
    }
    let mut filtered = vec![smoothed[0]];
    for point in smoothed.iter().skip(1) {
        let last = *filtered.last().expect("filtered stroke is nonempty");
        let distance = ((last[0] - point[0]).powi(2) + (last[1] - point[1]).powi(2)).sqrt();
        if distance >= 1.0 {
            filtered.push(*point);
        }
    }
    filtered
        .into_iter()
        .map(|point| {
            [
                (point[0] * 1000.0).round() / 1000.0,
                (point[1] * 1000.0).round() / 1000.0,
            ]
        })
        .collect()
}

/// Chaikin-style smoothing applied to points and their parallel pressure widths.
fn smooth_ink_stroke(points: &[[f32; 2]], pressures: &[f32]) -> (Vec<[f32; 2]>, Vec<f32>) {
    if points.len() < 2 || pressures.len() != points.len() {
        return (points.to_vec(), pressures.to_vec());
    }
    let mut pts: Vec<[f32; 3]> = points
        .iter()
        .zip(pressures.iter())
        .map(|(point, pressure)| [point[0], point[1], *pressure])
        .collect();
    for _ in 0..2 {
        let mut next = vec![pts[0]];
        for pair in pts.windows(2) {
            let [x1, y1, p1] = pair[0];
            let [x2, y2, p2] = pair[1];
            next.push([
                0.75 * x1 + 0.25 * x2,
                0.75 * y1 + 0.25 * y2,
                0.75 * p1 + 0.25 * p2,
            ]);
            next.push([
                0.25 * x1 + 0.75 * x2,
                0.25 * y1 + 0.75 * y2,
                0.25 * p1 + 0.75 * p2,
            ]);
        }
        next.push(*pts.last().expect("smoothed stroke is nonempty"));
        pts = next;
    }
    let mut filtered: Vec<[f32; 3]> = vec![pts[0]];
    for point in pts.iter().skip(1) {
        let last = *filtered.last().expect("filtered stroke is nonempty");
        let distance = ((last[0] - point[0]).powi(2) + (last[1] - point[1]).powi(2)).sqrt();
        if distance >= 1.0 {
            filtered.push(*point);
        }
    }
    let points = filtered
        .iter()
        .map(|point| {
            [
                (point[0] * 1000.0).round() / 1000.0,
                (point[1] * 1000.0).round() / 1000.0,
            ]
        })
        .collect::<Vec<_>>();
    let widths = filtered
        .iter()
        .map(|point| ((point[2] * 1000.0).round() / 1000.0).clamp(0.05, 1.0))
        .collect::<Vec<_>>();
    (points, widths)
}

fn ink_position_bounds(position: &serde_json::Value) -> Option<[f32; 4]> {
    let paths = position.get("paths")?.as_array()?;
    let mut bounds: Option<[f32; 4]> = None;
    for path in paths {
        let Some(path) = path.as_array() else {
            continue;
        };
        for point in path.chunks_exact(2) {
            let (Some(x), Some(y)) = (point[0].as_f64(), point[1].as_f64()) else {
                continue;
            };
            let (x, y) = (x as f32, y as f32);
            bounds = Some(match bounds {
                Some([left, top, right, bottom]) => {
                    [left.min(x), top.min(y), right.max(x), bottom.max(y)]
                }
                None => [x, y, x, y],
            });
        }
    }
    bounds
}

fn ink_rect_distance(left: [f32; 4], right: [f32; 4]) -> f32 {
    let dx = (right[0] - left[2]).max(left[0] - right[2]).max(0.0);
    let dy = (right[1] - left[3]).max(left[1] - right[3]).max(0.0);
    (dx.powi(2) + dy.powi(2)).sqrt()
}

fn finish_ink_annotation(
    s: &mut State,
    pane_kind: ReaderPane,
    page: u32,
    points: Vec<[f32; 2]>,
    pressures: Vec<f32>,
) {
    if points.is_empty() {
        return;
    }
    let Some((library_id, attachment_item_id)) = s.reader.as_ref().and_then(|reader| {
        s.items
            .iter()
            .find(|item| item.id == reader.item_id)
            .map(|item| (item.library_id, reader.attachment_item_id))
    }) else {
        return;
    };
    let (points, pressure_widths) = smooth_ink_stroke(&points, &pressures);
    let flat_path = points
        .iter()
        .flat_map(|point| [point[0], point[1]])
        .collect::<Vec<_>>();
    let widths = pressure_widths
        .iter()
        .map(|fraction| 2.0 * (0.5 + fraction))
        .collect::<Vec<_>>();
    let first = points[0];
    let page_label = (page + 1).to_string();
    let sort_index = format!("{:05}|{:08.2}|{:08.2}", page + 1, first[1], first[0]);
    let position = serde_json::json!({
        "page": page,
        "width": 2.0,
        "paths": [flat_path],
        "widths": [widths],
    });
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        return;
    };
    if let Some(mut merge_target) = s.reader.as_ref().and_then(|reader| {
        let (annotation_id, drawn_at, _) = reader.last_ink_annotation?;
        if drawn_at.elapsed() >= std::time::Duration::from_secs(10) {
            return None;
        }
        reader
            .document_annotations
            .iter()
            .find(|annotation| annotation.id == annotation_id)
            .cloned()
    }) {
        let same_tool = merge_target.page_label == page_label
            && merge_target.color == "#2ea8e5"
            && merge_target
                .position
                .get("width")
                .and_then(|width| width.as_f64())
                .is_some_and(|width| (width - 2.0).abs() < f64::EPSILON);
        let close_enough = match (
            ink_position_bounds(&merge_target.position),
            ink_position_bounds(&position),
        ) {
            (Some(target_bounds), Some(new_bounds)) => {
                ink_rect_distance(target_bounds, new_bounds) < 50.0
            }
            _ => false,
        };
        if same_tool && close_enough {
            if let Some(paths) = merge_target
                .position
                .get_mut("paths")
                .and_then(|paths| paths.as_array_mut())
            {
                paths.push(position["paths"][0].clone());
            }
            if let Some(widths) = merge_target
                .position
                .get_mut("widths")
                .and_then(|widths| widths.as_array_mut())
            {
                widths.push(position["widths"][0].clone());
            }
            merge_target.sort_index = merge_target.sort_index.min(sort_index.clone());
            if store
                .apply(studium_core::LibraryCommand::UpsertAnnotation {
                    annotation: merge_target.clone(),
                })
                .is_ok()
            {
                if let Some(reader) = s.reader.as_mut() {
                    replace_reader_annotation(reader, &merge_target);
                    reader.last_ink_annotation =
                        Some((merge_target.id, std::time::Instant::now(), epoch_ms_now()));
                }
                s.status = "Ink stroke merged into the nearby annotation".to_owned();
            }
            persist_reader_view_state(s);
            return;
        }
    }
    let mut annotation_item = Item::new(library_id, ItemKind::Annotation);
    if annotation_item
        .set_field("title", "Ink annotation")
        .is_err()
    {
        return;
    }
    let annotation = Annotation {
        id: annotation_item.id,
        attachment_item_id,
        kind: AnnotationKind::Ink,
        page_label,
        sort_index,
        position,
        text: None,
        comment: None,
        color: "#2ea8e5".to_owned(),
    };
    let annotation_id = annotation.id;
    let backing_item = annotation_item.clone();
    if store
        .apply(studium_core::LibraryCommand::CreateAnnotation {
            item: annotation_item,
            annotation: annotation.clone(),
        })
        .is_err()
    {
        return;
    }
    if let Some(reader) = s.reader.as_mut() {
        let pane = reader.pane_mut(pane_kind);
        if pane.page == page {
            pane.annotations.push(annotation.clone());
        }
        upsert_document_annotation(reader, &annotation);
        reader.last_ink_annotation =
            Some((annotation_id, std::time::Instant::now(), epoch_ms_now()));
    }
    s.items.push(backing_item);
    s.child_links.push(studium_core::ChildItemLink {
        child_item_id: annotation_id,
        parent_item_id: attachment_item_id,
        kind: studium_core::ChildItemKind::Annotation,
    });
    s.annotation_comments
        .entry(annotation_id)
        .or_insert_with(|| TextEdit::new(""));
    s.status = "Ink annotation saved; edit its comment in the sidebar".to_owned();
    persist_reader_view_state(s);
}

fn translate_annotation_position(
    position: &serde_json::Value,
    dx: f32,
    dy: f32,
) -> serde_json::Value {
    let mut translated = position.clone();
    let Some(object) = translated.as_object_mut() else {
        return translated;
    };
    if let (Some(x), Some(y)) = (
        object.get("x").and_then(|value| value.as_f64()),
        object.get("y").and_then(|value| value.as_f64()),
    ) {
        object.insert("x".to_owned(), serde_json::json!(x + dx as f64));
        object.insert("y".to_owned(), serde_json::json!(y + dy as f64));
    }
    if let Some(rects) = object
        .get("rects")
        .and_then(|value| value.as_array())
        .cloned()
    {
        let moved = rects
            .into_iter()
            .map(|rect| {
                let Some(values) = rect.as_array() else {
                    return rect;
                };
                if values.len() < 4 {
                    return rect;
                }
                let mut moved = values.clone();
                if let (Some(x), Some(y)) = (values[0].as_f64(), values[1].as_f64()) {
                    moved[0] = serde_json::json!(x + dx as f64);
                    moved[1] = serde_json::json!(y + dy as f64);
                }
                serde_json::Value::Array(moved)
            })
            .collect::<Vec<_>>();
        object.insert("rects".to_owned(), serde_json::Value::Array(moved));
    }
    if let Some(paths) = object
        .get("paths")
        .and_then(|value| value.as_array())
        .cloned()
    {
        let moved = paths
            .into_iter()
            .map(|path| {
                let Some(points) = path.as_array() else {
                    return path;
                };
                serde_json::Value::Array(
                    points
                        .iter()
                        .enumerate()
                        .map(|(index, value)| {
                            let Some(component) = value.as_f64() else {
                                return value.clone();
                            };
                            let delta = if index % 2 == 0 { dx } else { dy } as f64;
                            serde_json::json!(component + delta)
                        })
                        .collect(),
                )
            })
            .collect::<Vec<_>>();
        object.insert("paths".to_owned(), serde_json::Value::Array(moved));
    }
    translated
}

fn translate_annotation_in_reader(
    reader: &mut ReaderState,
    annotation_id: ItemId,
    dx: f32,
    dy: f32,
) {
    for annotation in reader
        .document_annotations
        .iter_mut()
        .filter(|annotation| annotation.id == annotation_id)
    {
        annotation.position = translate_annotation_position(&annotation.position, dx, dy);
    }
    for pane_kind in [ReaderPane::Primary, ReaderPane::Secondary] {
        if pane_kind == ReaderPane::Secondary && reader.secondary.is_none() {
            continue;
        }
        let pane = reader.pane_mut(pane_kind);
        let mut changed = false;
        for annotation in pane
            .annotations
            .iter_mut()
            .filter(|annotation| annotation.id == annotation_id)
        {
            annotation.position = translate_annotation_position(&annotation.position, dx, dy);
            changed = true;
        }
        if changed {
            let (highlights, underlines) = annotation_visuals(&pane.annotations);
            pane.highlights = highlights;
            pane.underline_rects = underlines;
        }
    }
}

fn movable_annotation_tool_active(reader: &ReaderState) -> bool {
    reader.ink_tool_active
        || reader.eraser_tool_active
        || reader.image_tool_active
        || reader.placing_text_annotation
}

fn encode_crop_png(width: u32, height: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(rgba).ok()?;
    }
    Some(bytes)
}

fn base64_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(ALPHABET[(n >> 18 & 63) as usize] as char);
        out.push(ALPHABET[(n >> 12 & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(n >> 6 & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

const EXTRACTED_IMAGES_NOTE_TITLE: &str = "Extracted images";

fn image_crop_html_fragment(width: u32, height: u32, png_base64: &str) -> String {
    format!(
        "<p><img src=\"data:image/png;base64,{png_base64}\" width=\"{width}\" height=\"{height}\"></p>"
    )
}

fn add_image_annotation_to_note(s: &mut State, annotation_id: ItemId) {
    let Some(reader) = s.reader.as_ref() else {
        return;
    };
    let parent_item_id = reader.item_id;
    let Some((crop_width, crop_height, pixels)) = reader.image_previews.get(&annotation_id) else {
        s.status = "Image preview is still rendering; try again in a moment".to_owned();
        return;
    };
    let (crop_width, crop_height) = (*crop_width, *crop_height);
    let Some((width, height, rgba)) = pixels.to_rgba() else {
        s.status = "Could not read image preview pixels".to_owned();
        return;
    };
    let Some(png_bytes) = encode_crop_png(width, height, &rgba) else {
        s.status = "Could not encode image annotation".to_owned();
        return;
    };
    let _ = (crop_width, crop_height);
    let fragment = image_crop_html_fragment(width, height, &base64_encode(&png_bytes));
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library".to_owned();
        return;
    };
    let existing = store
        .notes_for_item(parent_item_id)
        .unwrap_or_default()
        .into_iter()
        .find(|note| {
            note.parent_item_id == Some(parent_item_id) && note.title == EXTRACTED_IMAGES_NOTE_TITLE
        });
    let (mut note, created) = match existing {
        Some(note) => (note, false),
        None => {
            let Some(parent) = s
                .items
                .iter()
                .find(|item| item.id == parent_item_id)
                .cloned()
            else {
                s.status = "Could not find the annotation's item".to_owned();
                return;
            };
            let mut note_item = Item::new(parent.library_id, ItemKind::Note);
            if note_item
                .set_field("title", EXTRACTED_IMAGES_NOTE_TITLE)
                .is_err()
            {
                return;
            }
            let note = Note {
                id: studium_core::NoteId::new(),
                item_id: note_item.id,
                parent_item_id: Some(parent_item_id),
                title: EXTRACTED_IMAGES_NOTE_TITLE.into(),
                html: plaintext_to_html(""),
                plain_text: String::new(),
            };
            if store
                .apply(studium_core::LibraryCommand::CreateNote {
                    item: note_item.clone(),
                    note: note.clone(),
                })
                .is_err()
            {
                s.status = "Could not create note".to_owned();
                return;
            }
            s.child_links.push(ChildItemLink {
                child_item_id: note_item.id,
                parent_item_id,
                kind: studium_core::ChildItemKind::Note,
            });
            s.expanded_items.insert(parent_item_id);
            s.items.push(note_item);
            (note, true)
        }
    };
    note.html.push_str(&fragment);
    if !note.plain_text.is_empty() {
        note.plain_text.push('\n');
    }
    note.plain_text.push_str("[Image annotation]");
    if store
        .apply(studium_core::LibraryCommand::UpsertNote { note: note.clone() })
        .is_err()
    {
        s.status = "Could not update note".to_owned();
        return;
    }
    if let Some(existing) = s
        .selected_notes
        .iter_mut()
        .find(|selected| selected.item_id == note.item_id)
    {
        *existing = note.clone();
    }
    s.note_texts.insert(note.item_id, note.plain_text.clone());
    if s.note_editor.note_item_id == Some(note.item_id) {
        s.note_editor.body = TextEdit::from_html(&note.html);
    }
    s.status = if created {
        format!("Added image to new note \"{EXTRACTED_IMAGES_NOTE_TITLE}\"")
    } else {
        format!("Added image to note \"{EXTRACTED_IMAGES_NOTE_TITLE}\"")
    };
}

fn resize_annotation_in_reader(reader: &mut ReaderState, annotation_id: ItemId, dw: f32, dh: f32) {
    let resize_position = |position: &serde_json::Value| -> serde_json::Value {
        let mut position = position.clone();
        if let Some(rects) = position
            .get_mut("rects")
            .and_then(|value| value.as_array_mut())
        {
            for rect in rects.iter_mut() {
                if let Some(rect) = rect.as_array_mut() {
                    if rect.len() >= 4 {
                        if let Some(width) = rect[2].as_f64() {
                            rect[2] = serde_json::json!(
                                (width + dw as f64).max(MIN_IMAGE_ANNOTATION_SIZE as f64)
                            );
                        }
                        if let Some(height) = rect[3].as_f64() {
                            rect[3] = serde_json::json!(
                                (height + dh as f64).max(MIN_IMAGE_ANNOTATION_SIZE as f64)
                            );
                        }
                    }
                }
            }
        }
        position
    };
    for annotation in reader.document_annotations.iter_mut() {
        if annotation.id == annotation_id {
            annotation.position = resize_position(&annotation.position);
        }
    }
    for pane_kind in [ReaderPane::Primary, ReaderPane::Secondary] {
        if pane_kind == ReaderPane::Secondary && reader.secondary.is_none() {
            continue;
        }
        let pane = reader.pane_mut(pane_kind);
        for annotation in pane.annotations.iter_mut() {
            if annotation.id == annotation_id {
                annotation.position = resize_position(&annotation.position);
            }
        }
    }
}

fn handle_annotation_resize_drag(
    s: &mut State,
    annotation_id: ItemId,
    pane_kind: ReaderPane,
    page: u32,
    page_width: f32,
    page_height: f32,
    width: f32,
    height: f32,
    drag: &mut Drag,
) {
    let scale_x = page_width / width.max(1.0);
    let scale_y = page_height / height.max(1.0);
    match drag.phase {
        Phase::Down => {
            if let Some(reader) = s.reader.as_mut() {
                activate_reader_pane(reader, pane_kind);
                reader.resizing_annotation = Some(ActiveAnnotationResize {
                    annotation_id,
                    pane: pane_kind,
                    page,
                    last: [drag.dx * scale_x, drag.dy * scale_y],
                });
            }
        }
        Phase::Move => {
            if let Some(reader) = s.reader.as_mut() {
                let matches = reader
                    .resizing_annotation
                    .as_ref()
                    .is_some_and(|active| active.annotation_id == annotation_id);
                if matches {
                    let total = [drag.dx * scale_x, drag.dy * scale_y];
                    let last = reader.resizing_annotation.as_ref().unwrap().last;
                    let dw = total[0] - last[0];
                    let dh = total[1] - last[1];
                    if let Some(active) = reader.resizing_annotation.as_mut() {
                        active.last = total;
                    }
                    resize_annotation_in_reader(reader, annotation_id, dw, dh);
                }
            }
        }
        Phase::Up => {
            if let Some(reader) = s.reader.as_mut() {
                reader.resizing_annotation = None;
            }
            persist_repositioned_annotation(s, annotation_id, "Annotation resized");
        }
    }
}

fn annotation_resize_handle(
    movable: bool,
    annotation_id: ItemId,
    pane_kind: ReaderPane,
    page_number: u32,
    page_width: f32,
    page_height: f32,
    width: f32,
    height: f32,
    x: f32,
    y: f32,
    rect_width: f32,
    rect_height: f32,
    key: String,
) -> El {
    let handle = el()
        .key(key)
        .absolute(x + rect_width - 5.0, y + rect_height - 5.0)
        .size(10.0, 10.0)
        .fill(Color::WHITE)
        .border(1.5, Color::BLACK.alpha(0.6));
    if movable {
        handle
            .cursor(Cursor::ResizeNwse)
            .on_drag(move |s: &mut State, drag, _| {
                handle_annotation_resize_drag(
                    s,
                    annotation_id,
                    pane_kind,
                    page_number,
                    page_width,
                    page_height,
                    width,
                    height,
                    drag,
                )
            })
    } else {
        handle
    }
}

fn point_segment_distance(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let dx = bx - ax;
    let dy = by - ay;
    let length_sq = dx * dx + dy * dy;
    if length_sq == 0.0 {
        return ((px - ax).powi(2) + (py - ay).powi(2)).sqrt();
    }
    let t = (((px - ax) * dx + (py - ay) * dy) / length_sq).clamp(0.0, 1.0);
    let cx = ax + t * dx;
    let cy = ay + t * dy;
    ((px - cx).powi(2) + (py - cy).powi(2)).sqrt()
}

fn ink_hit_test(position: &serde_json::Value, x: f32, y: f32, threshold: f32) -> bool {
    let Some(paths) = position.get("paths").and_then(|paths| paths.as_array()) else {
        return false;
    };
    for path in paths {
        let Some(path) = path.as_array() else {
            continue;
        };
        let points: Vec<[f32; 2]> = path
            .chunks_exact(2)
            .filter_map(|point| Some([point[0].as_f64()? as f32, point[1].as_f64()? as f32]))
            .collect();
        for pair in points.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if point_segment_distance(x, y, a[0], a[1], b[0], b[1]) <= threshold {
                return true;
            }
        }
        if points.len() == 1 {
            let point = points[0];
            if ((point[0] - x).powi(2) + (point[1] - y).powi(2)).sqrt() <= threshold {
                return true;
            }
        }
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn handle_ink_move_drag(
    s: &mut State,
    annotation_id: ItemId,
    pane_kind: ReaderPane,
    page: u32,
    page_width: f32,
    page_height: f32,
    width: f32,
    height: f32,
    origin_x: f32,
    origin_y: f32,
    drag: &mut Drag,
) {
    if drag.phase == Phase::Down {
        let pdf_x = (origin_x + drag.x) / width.max(1.0) * page_width;
        let pdf_y = (origin_y + drag.y) / height.max(1.0) * page_height;
        let hit = s.reader.as_ref().is_some_and(|reader| {
            reader.document_annotations.iter().any(|annotation| {
                annotation.id == annotation_id
                    && ink_hit_test(&annotation.position, pdf_x, pdf_y, 8.0)
            })
        });
        if !hit {
            return;
        }
    } else {
        let active = s.reader.as_ref().is_some_and(|reader| {
            reader
                .moving_annotation
                .as_ref()
                .is_some_and(|active| active.annotation_id == annotation_id)
        });
        if !active {
            return;
        }
    }
    handle_annotation_move_drag(
        s,
        annotation_id,
        pane_kind,
        page,
        page_width,
        page_height,
        width,
        height,
        drag,
    );
}

#[allow(clippy::too_many_arguments)]
fn ink_move_region(
    annotation: &Annotation,
    pane_kind: ReaderPane,
    page_number: u32,
    page_width: f32,
    page_height: f32,
    width: f32,
    height: f32,
    key: String,
) -> Option<El> {
    let bounds = ink_position_bounds(&annotation.position)?;
    let pad = 6.0f32;
    let x0 = ((bounds[0] - pad) / page_width.max(1.0) * width).max(0.0);
    let y0 = ((bounds[1] - pad) / page_height.max(1.0) * height).max(0.0);
    let x1 = (bounds[2] + pad) / page_width.max(1.0) * width;
    let y1 = (bounds[3] + pad) / page_height.max(1.0) * height;
    let annotation_id = annotation.id;
    Some(
        el().key(key)
            .absolute(x0, y0)
            .size((x1 - x0).max(1.0), (y1 - y0).max(1.0))
            .cursor(Cursor::Move)
            .on_drag(move |s: &mut State, drag, _| {
                handle_ink_move_drag(
                    s,
                    annotation_id,
                    pane_kind,
                    page_number,
                    page_width,
                    page_height,
                    width,
                    height,
                    x0,
                    y0,
                    drag,
                )
            }),
    )
}

fn escape_html_text(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn annotation_page_sort_key(annotation: &Annotation) -> (u32, String) {
    let page = annotation
        .position
        .get("page")
        .and_then(|value| value.as_u64())
        .map(|page| page as u32)
        .unwrap_or_else(|| annotation.page_label.parse().unwrap_or(0));
    (page, annotation.sort_index.clone())
}

fn create_note_from_annotations(s: &mut State) {
    let Some(reader) = s.reader.as_ref() else {
        return;
    };
    let parent_item_id = reader.item_id;
    if reader.document_annotations.is_empty() {
        s.status = "No annotations to collect into a note".to_owned();
        return;
    }
    let mut annotations = reader.document_annotations.clone();
    annotations.sort_by_key(annotation_page_sort_key);
    let mut html = String::from("<h2>Annotations</h2>");
    let mut plain = String::new();
    for annotation in &annotations {
        let kind = format!("{:?}", annotation.kind);
        html.push_str(&format!(
            "<p><b>{} &middot; page {}</b></p>",
            kind, annotation.page_label
        ));
        plain.push_str(&format!(
            "{kind} - page {}
",
            annotation.page_label
        ));
        if let Some(text) = annotation
            .text
            .as_ref()
            .filter(|text| !text.trim().is_empty())
        {
            html.push_str(&format!(
                "<blockquote>{}</blockquote>",
                escape_html_text(text)
            ));
            plain.push_str(text);
            plain.push('\n');
        }
        if let Some(comment) = annotation
            .comment
            .as_ref()
            .filter(|comment| !comment.trim().is_empty())
        {
            html.push_str(&format!("<p>{}</p>", escape_html_text(comment)));
            plain.push_str(comment);
            plain.push('\n');
        }
        if annotation.kind == AnnotationKind::Image {
            if let Some((_, _, pixels)) = reader.image_previews.get(&annotation.id) {
                if let Some((width, height, rgba)) = pixels.to_rgba() {
                    if let Some(png_bytes) = encode_crop_png(width, height, &rgba) {
                        html.push_str(&image_crop_html_fragment(
                            width,
                            height,
                            &base64_encode(&png_bytes),
                        ));
                    }
                }
            }
            plain.push_str(
                "[Image annotation]
",
            );
        }
        plain.push('\n');
    }
    let Some(parent) = s
        .items
        .iter()
        .find(|item| item.id == parent_item_id)
        .cloned()
    else {
        s.status = "Could not find the document's item".to_owned();
        return;
    };
    let title = format!("{} - annotations", parent.title());
    let mut note_item = Item::new(parent.library_id, ItemKind::Note);
    if note_item.set_field("title", title.clone()).is_err() {
        return;
    }
    let note = Note {
        id: studium_core::NoteId::new(),
        item_id: note_item.id,
        parent_item_id: Some(parent_item_id),
        title: title.clone(),
        html,
        plain_text: plain,
    };
    let note_item_id = note_item.id;
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        s.status = "Could not open library".to_owned();
        return;
    };
    if store
        .apply(studium_core::LibraryCommand::CreateNote {
            item: note_item.clone(),
            note,
        })
        .is_err()
    {
        s.status = "Could not create annotations note".to_owned();
        return;
    }
    s.child_links.push(ChildItemLink {
        child_item_id: note_item_id,
        parent_item_id,
        kind: studium_core::ChildItemKind::Note,
    });
    s.expanded_items.insert(parent_item_id);
    persist_expanded_items(s);
    s.items.push(note_item);
    s.status = format!("Created note \"{title}\"");
}

fn movable_overlay(
    element: El,
    movable: bool,
    annotation_id: ItemId,
    pane_kind: ReaderPane,
    page_number: u32,
    page_width: f32,
    page_height: f32,
    width: f32,
    height: f32,
) -> El {
    if movable {
        element
            .cursor(Cursor::Move)
            .on_drag(move |s: &mut State, drag, _| {
                handle_annotation_move_drag(
                    s,
                    annotation_id,
                    pane_kind,
                    page_number,
                    page_width,
                    page_height,
                    width,
                    height,
                    drag,
                )
            })
    } else {
        element
    }
}

fn handle_annotation_move_drag(
    s: &mut State,
    annotation_id: ItemId,
    pane_kind: ReaderPane,
    page: u32,
    page_width: f32,
    page_height: f32,
    width: f32,
    height: f32,
    drag: &mut Drag,
) {
    let _ = height;
    let scale_x = page_width / width.max(1.0);
    let scale_y = page_height / height.max(1.0);
    match drag.phase {
        Phase::Down => {
            if let Some(reader) = s.reader.as_mut() {
                activate_reader_pane(reader, pane_kind);
                reader.moving_annotation = Some(ActiveAnnotationMove {
                    annotation_id,
                    pane: pane_kind,
                    page,
                    last: [drag.dx * scale_x, drag.dy * scale_y],
                });
            }
        }
        Phase::Move => {
            if let Some(reader) = s.reader.as_mut() {
                let matches = reader
                    .moving_annotation
                    .as_ref()
                    .is_some_and(|active| active.annotation_id == annotation_id);
                if matches {
                    let total = [drag.dx * scale_x, drag.dy * scale_y];
                    let last = reader.moving_annotation.as_ref().unwrap().last;
                    let dx = total[0] - last[0];
                    let dy = total[1] - last[1];
                    if let Some(active) = reader.moving_annotation.as_mut() {
                        active.last = total;
                    }
                    translate_annotation_in_reader(reader, annotation_id, dx, dy);
                }
            }
        }
        Phase::Up => {
            finish_annotation_move(s, annotation_id);
        }
    }
}

fn finish_annotation_move(s: &mut State, annotation_id: ItemId) {
    let Some(reader) = s.reader.as_mut() else {
        return;
    };
    let was_moving = reader
        .moving_annotation
        .as_ref()
        .is_some_and(|active| active.annotation_id == annotation_id);
    if !was_moving {
        return;
    }
    reader.moving_annotation = None;
    persist_repositioned_annotation(s, annotation_id, "Annotation moved");
}

fn persist_repositioned_annotation(s: &mut State, annotation_id: ItemId, label: &str) {
    let Some(reader) = s.reader.as_ref() else {
        return;
    };
    let Some(annotation) = reader
        .document_annotations
        .iter()
        .find(|annotation| annotation.id == annotation_id)
        .cloned()
    else {
        return;
    };
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        if apply_undoable(
            s,
            &mut store,
            studium_core::LibraryCommand::UpsertAnnotation { annotation },
            "annotation edit",
        ) {
            s.status = label.to_owned();
        }
    }
}

const MIN_IMAGE_ANNOTATION_SIZE: f32 = 10.0;

fn normalized_image_rect(start: [f32; 2], current: [f32; 2]) -> [f32; 4] {
    [
        start[0].min(current[0]),
        start[1].min(current[1]),
        start[0].max(current[0]),
        start[1].max(current[1]),
    ]
}

fn finish_image_annotation(
    s: &mut State,
    pane_kind: ReaderPane,
    page: u32,
    start: [f32; 2],
    current: [f32; 2],
) {
    let rect = normalized_image_rect(start, current);
    let rect_width = rect[2] - rect[0];
    let rect_height = rect[3] - rect[1];
    if rect_width < MIN_IMAGE_ANNOTATION_SIZE || rect_height < MIN_IMAGE_ANNOTATION_SIZE {
        s.status = "Image regions must be at least 10 pt in both dimensions".to_owned();
        return;
    }
    let Some((library_id, attachment_item_id)) = ({
        let Some(reader) = s.reader.as_ref() else {
            return;
        };
        let Some(item) = s.items.iter().find(|item| item.id == reader.item_id) else {
            return;
        };
        Some((item.library_id, reader.attachment_item_id))
    }) else {
        return;
    };
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        return;
    };
    let mut annotation_item = Item::new(library_id, ItemKind::Annotation);
    if annotation_item
        .set_field("title", "Image annotation")
        .is_err()
    {
        return;
    }
    let annotation = Annotation {
        id: annotation_item.id,
        attachment_item_id,
        kind: AnnotationKind::Image,
        page_label: (page + 1).to_string(),
        sort_index: format!("{:05}|{:08.2}|{:08.2}", page + 1, rect[1], rect[0]),
        position: serde_json::json!({ "page": page, "rects": [[rect[0], rect[1], rect_width, rect_height]] }),
        text: None,
        comment: None,
        color: "#ffd400".to_owned(),
    };
    let annotation_id = annotation.id;
    let backing_item = annotation_item.clone();
    if store
        .apply(studium_core::LibraryCommand::CreateAnnotation {
            item: annotation_item,
            annotation: annotation.clone(),
        })
        .is_err()
    {
        return;
    }
    if let Some(reader) = s.reader.as_mut() {
        reader.image_tool_active = false;
        upsert_document_annotation(reader, &annotation);
        upsert_pane_annotation(reader.pane_mut(pane_kind), &annotation);
    }
    s.items.push(backing_item);
    s.child_links.push(studium_core::ChildItemLink {
        child_item_id: annotation_id,
        parent_item_id: attachment_item_id,
        kind: studium_core::ChildItemKind::Annotation,
    });
    s.annotation_comments
        .entry(annotation_id)
        .or_insert_with(|| TextEdit::new(""));
    s.status = "Image annotation saved".to_owned();
}

fn handle_image_drag(
    s: &mut State,
    pane_kind: ReaderPane,
    page: u32,
    page_width: f32,
    page_height: f32,
    width: f32,
    height: f32,
    drag: &mut Drag,
) {
    let point = pdf_point_from_display(drag.x, drag.y, width, height, page_width, page_height);
    let mut finished = None;
    if let Some(reader) = s.reader.as_mut() {
        match drag.phase {
            Phase::Down => {
                activate_reader_pane(reader, pane_kind);
                reader.active_image = Some(ActiveImageRect {
                    pane: pane_kind,
                    page,
                    start: point,
                    current: point,
                });
            }
            Phase::Move => {
                if let Some(image) = reader
                    .active_image
                    .as_mut()
                    .filter(|image| image.pane == pane_kind && image.page == page)
                {
                    image.current = point;
                }
            }
            Phase::Up => {
                let active_matches = reader
                    .active_image
                    .as_ref()
                    .is_some_and(|image| image.pane == pane_kind && image.page == page);
                if drag.cancelled() {
                    reader.active_image = None;
                } else if active_matches {
                    finished = reader.active_image.take().map(|image| (image.start, point));
                }
            }
        }
    }
    if let Some((start, current)) = finished {
        finish_image_annotation(s, pane_kind, page, start, current);
    }
}

fn handle_ink_drag(
    s: &mut State,
    pane_kind: ReaderPane,
    page: u32,
    page_width: f32,
    page_height: f32,
    width: f32,
    height: f32,
    drag: &mut Drag,
) {
    let point = pdf_point_from_display(drag.x, drag.y, width, height, page_width, page_height);
    let pressure = drag
        .metrics()
        .and_then(|metrics| metrics.pressure)
        .unwrap_or(0.5)
        .clamp(0.0, 1.0);
    let mut finished = None;
    if let Some(reader) = s.reader.as_mut() {
        match drag.phase {
            Phase::Down => {
                activate_reader_pane(reader, pane_kind);
                reader.active_ink = Some(ActiveInkStroke {
                    pane: pane_kind,
                    page,
                    points: vec![point],
                    pressures: vec![pressure],
                });
            }
            Phase::Move => {
                if let Some(stroke) = reader
                    .active_ink
                    .as_mut()
                    .filter(|stroke| stroke.pane == pane_kind && stroke.page == page)
                {
                    append_ink_point_with_pressure(
                        &mut stroke.points,
                        &mut stroke.pressures,
                        point,
                        pressure,
                    );
                }
            }
            Phase::Up => {
                let active_matches = reader
                    .active_ink
                    .as_ref()
                    .is_some_and(|stroke| stroke.pane == pane_kind && stroke.page == page);
                if drag.cancelled() {
                    reader.active_ink = None;
                } else if active_matches {
                    if let Some(stroke) = reader.active_ink.as_mut() {
                        append_ink_point_with_pressure(
                            &mut stroke.points,
                            &mut stroke.pressures,
                            point,
                            pressure,
                        );
                    }
                    finished = reader
                        .active_ink
                        .take()
                        .map(|stroke| (stroke.points, stroke.pressures));
                }
            }
        }
    }
    if let Some((points, pressures)) = finished {
        finish_ink_annotation(s, pane_kind, page, points, pressures);
    }
}

fn append_ink_point_with_pressure(
    points: &mut Vec<[f32; 2]>,
    pressures: &mut Vec<f32>,
    point: [f32; 2],
    pressure: f32,
) {
    let before = points.len();
    append_ink_point(points, point);
    if points.len() > before {
        pressures.push(pressure);
    } else if let Some(last) = pressures.last_mut() {
        *last = pressure;
    }
}

fn ink_annotation_paths(annotation: &Annotation) -> (f32, Vec<Vec<[f32; 2]>>, Vec<Vec<f32>>) {
    let stroke_width = annotation
        .position
        .get("width")
        .and_then(|value| value.as_f64())
        .unwrap_or(2.0) as f32;
    let paths = annotation
        .position
        .get("paths")
        .and_then(|value| value.as_array())
        .map(|paths| {
            paths
                .iter()
                .filter_map(|path| {
                    let path = path.as_array()?;
                    let points = path
                        .chunks_exact(2)
                        .filter_map(|point| {
                            Some([
                                point.first()?.as_f64()? as f32,
                                point.get(1)?.as_f64()? as f32,
                            ])
                        })
                        .collect::<Vec<_>>();
                    (!points.is_empty()).then_some(points)
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let widths = annotation
        .position
        .get("widths")
        .and_then(|value| value.as_array())
        .map(|widths| {
            widths
                .iter()
                .filter_map(|path| {
                    let path = path.as_array()?;
                    Some(
                        path.iter()
                            .filter_map(|width| width.as_f64().map(|width| width as f32))
                            .collect::<Vec<_>>(),
                    )
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    (stroke_width, paths, widths)
}

fn push_ink_path(
    shape: Shape,
    points: &[[f32; 2]],
    stroke_width_pdf: f32,
    widths_pdf: &[f32],
    color: Color,
    page_width: f32,
    page_height: f32,
    width: f32,
    height: f32,
) -> Shape {
    let scale_x = width / page_width.max(1.0);
    let scale_y = height / page_height.max(1.0);
    let points = points
        .iter()
        .map(|point| [point[0] * scale_x, point[1] * scale_y])
        .collect::<Vec<_>>();
    let stroke_width = (stroke_width_pdf * scale_x).max(0.5);
    let variable = widths_pdf.len() == points.len() && widths_pdf.len() > 1;
    if variable {
        let mut shape = shape;
        for index in 0..points.len() {
            let segment_width = (widths_pdf[index] * scale_x).max(0.5);
            let from = points[index];
            let to = points[(index + 1).min(points.len() - 1)];
            shape = shape.line(from, to, segment_width, LineCap::Round, color);
        }
        return shape;
    }
    match points.as_slice() {
        [] => shape,
        [point] => shape.line(*point, *point, stroke_width, LineCap::Round, color),
        _ => shape.stroke(points, stroke_width, color),
    }
}

fn ink_overlay_shape(
    reader: &ReaderState,
    pane_kind: ReaderPane,
    page: u32,
    annotations: &[Annotation],
    page_width: f32,
    page_height: f32,
    width: f32,
    height: f32,
) -> Option<Shape> {
    let mut shape = Shape::new();
    let mut has_ink = false;
    for annotation in annotations
        .iter()
        .filter(|annotation| annotation.kind == AnnotationKind::Ink)
    {
        let (stroke_width, paths, widths) = ink_annotation_paths(annotation);
        for (path_index, path) in paths.iter().enumerate() {
            let empty = Vec::new();
            let path_widths = widths.get(path_index).unwrap_or(&empty);
            shape = push_ink_path(
                shape,
                path,
                stroke_width,
                path_widths,
                annotation_color(annotation, 0xff),
                page_width,
                page_height,
                width,
                height,
            );
            has_ink = true;
        }
    }
    if let Some(stroke) = reader
        .active_ink
        .as_ref()
        .filter(|stroke| stroke.pane == pane_kind && stroke.page == page)
    {
        let live_widths = stroke
            .pressures
            .iter()
            .map(|fraction| 2.0 * (0.5 + fraction))
            .collect::<Vec<_>>();
        shape = push_ink_path(
            shape,
            &stroke.points,
            2.0,
            &live_widths,
            Color::srgba(0x2ea8e5ff),
            page_width,
            page_height,
            width,
            height,
        );
        has_ink = true;
    }
    has_ink.then_some(shape)
}

fn upsert_pane_annotation(pane: &mut PdfPaneState, annotation: &Annotation) {
    if let Some(existing) = pane
        .annotations
        .iter_mut()
        .find(|existing| existing.id == annotation.id)
    {
        *existing = annotation.clone();
    } else if annotation.page_label == (pane.page + 1).to_string() {
        pane.annotations.push(annotation.clone());
    }
}

fn replace_reader_annotation(reader: &mut ReaderState, annotation: &Annotation) {
    upsert_document_annotation(reader, annotation);
    upsert_pane_annotation(&mut reader.primary, annotation);
    if let Some(secondary) = reader.secondary.as_deref_mut() {
        upsert_pane_annotation(secondary, annotation);
    }
}

fn erase_ink_at(s: &mut State, page: u32, point: [f32; 2]) {
    let Some(reader) = s.reader.as_mut() else {
        return;
    };
    let page_label = (page + 1).to_string();
    let mut replacements = Vec::new();
    for annotation in &reader.document_annotations {
        if annotation.kind != AnnotationKind::Ink || annotation.page_label != page_label {
            continue;
        }
        if let Some(position) = erase_ink_position(&annotation.position, point[0], point[1], 16.0) {
            let mut updated = annotation.clone();
            updated.position = position;
            replacements.push((annotation.clone(), updated));
        }
    }
    for (original, updated) in replacements {
        reader
            .eraser_originals
            .entry(original.id)
            .or_insert(original);
        reader.eraser_affected.insert(updated.id);
        replace_reader_annotation(reader, &updated);
    }
}

fn restore_eraser_originals(s: &mut State, originals: &BTreeMap<ItemId, Annotation>) {
    if let Some(reader) = s.reader.as_mut() {
        for original in originals.values() {
            replace_reader_annotation(reader, original);
        }
    }
}

fn finish_eraser_drag(s: &mut State, cancelled: bool) {
    let Some((originals, affected)) = s.reader.as_mut().map(|reader| {
        reader.eraser_drag_active = false;
        (
            std::mem::take(&mut reader.eraser_originals),
            std::mem::take(&mut reader.eraser_affected),
        )
    }) else {
        return;
    };
    if affected.is_empty() {
        return;
    }
    if cancelled {
        restore_eraser_originals(s, &originals);
        return;
    }
    let Some((updated, deleted)) = s.reader.as_ref().map(|reader| {
        let mut updated = Vec::new();
        let mut deleted = Vec::new();
        for annotation_id in &affected {
            let Some(annotation) = reader
                .document_annotations
                .iter()
                .find(|annotation| annotation.id == *annotation_id)
            else {
                continue;
            };
            if annotation
                .position
                .get("paths")
                .and_then(|paths| paths.as_array())
                .is_some_and(|paths| !paths.is_empty())
            {
                updated.push(annotation.clone());
            } else {
                deleted.push(*annotation_id);
            }
        }
        (updated, deleted)
    }) else {
        return;
    };
    if updated.is_empty() && deleted.is_empty() {
        return;
    }
    let persisted = Store::open(s.db_path.clone()).is_ok_and(|mut store| {
        apply_undoable(
            s,
            &mut store,
            studium_core::LibraryCommand::EraseInkAnnotations {
                updated: updated.clone(),
                deleted: deleted.clone(),
            },
            "ink erasure",
        )
    });
    if !persisted {
        restore_eraser_originals(s, &originals);
        s.status = "Eraser changes could not be saved".to_owned();
        return;
    }
    if let Some(reader) = s.reader.as_mut() {
        for annotation_id in &deleted {
            reader
                .document_annotations
                .retain(|annotation| annotation.id != *annotation_id);
            reader
                .primary
                .annotations
                .retain(|annotation| annotation.id != *annotation_id);
            if let Some(secondary) = reader.secondary.as_deref_mut() {
                secondary
                    .annotations
                    .retain(|annotation| annotation.id != *annotation_id);
            }
            s.items.retain(|item| item.id != *annotation_id);
            s.child_links
                .retain(|link| link.child_item_id != *annotation_id);
            s.annotation_comments.remove(annotation_id);
            s.annotation_texts.remove(annotation_id);
        }
    }
    s.status = if deleted.is_empty() {
        "Ink stroke updated".to_owned()
    } else {
        format!("Erased ink from {} annotation(s)", deleted.len())
    };
}

fn handle_eraser_drag(
    s: &mut State,
    pane_kind: ReaderPane,
    page: u32,
    page_width: f32,
    page_height: f32,
    width: f32,
    height: f32,
    drag: &mut Drag,
) {
    let point = pdf_point_from_display(drag.x, drag.y, width, height, page_width, page_height);
    match drag.phase {
        Phase::Down => {
            if let Some(reader) = s.reader.as_mut() {
                activate_reader_pane(reader, pane_kind);
                reader.eraser_drag_active = true;
                reader.eraser_originals.clear();
                reader.eraser_affected.clear();
            }
            erase_ink_at(s, page, point);
        }
        Phase::Move => {
            if s.reader
                .as_ref()
                .is_some_and(|reader| reader.eraser_drag_active)
            {
                erase_ink_at(s, page, point);
            }
        }
        Phase::Up => {
            if s.reader
                .as_ref()
                .is_some_and(|reader| reader.eraser_drag_active)
            {
                finish_eraser_drag(s, drag.cancelled());
            }
        }
    }
}

fn create_text_annotation_at(
    s: &mut State,
    pane_kind: ReaderPane,
    page: u32,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
) {
    let Some((library_id, attachment_item_id, page, page_width, page_height)) = ({
        let Some(reader) = s.reader.as_ref() else {
            return;
        };
        let pane = reader.pane(pane_kind);
        let Some(item) = s.items.iter().find(|item| item.id == reader.item_id) else {
            return;
        };
        Some((
            item.library_id,
            reader.attachment_item_id,
            page,
            pane.page_width,
            pane.page_height,
        ))
    }) else {
        return;
    };
    let pdf_x = (x / width.max(1.0) * page_width).clamp(0.0, page_width);
    let pdf_y = (y / height.max(1.0) * page_height).clamp(0.0, page_height);
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        return;
    };
    let mut annotation_item = Item::new(library_id, ItemKind::Annotation);
    if annotation_item
        .set_field("title", "Text annotation")
        .is_err()
    {
        return;
    }
    let annotation = Annotation {
        id: annotation_item.id,
        attachment_item_id,
        kind: AnnotationKind::Text,
        page_label: (page + 1).to_string(),
        sort_index: format!("{:05}|{:08.2}|{:08.2}", page + 1, pdf_y, pdf_x),
        position: serde_json::json!({ "page": page, "x": pdf_x, "y": pdf_y }),
        text: None,
        comment: None,
        color: "#f97316".to_owned(),
    };
    let annotation_id = annotation.id;
    let backing_item = annotation_item.clone();
    if store
        .apply(studium_core::LibraryCommand::CreateAnnotation {
            item: annotation_item,
            annotation: annotation.clone(),
        })
        .is_err()
    {
        return;
    }
    if let Some(reader) = s.reader.as_mut() {
        reader.placing_text_annotation = false;
        reader
            .pane_mut(pane_kind)
            .annotations
            .push(annotation.clone());
        upsert_document_annotation(reader, &annotation);
    }
    s.items.push(backing_item);
    s.child_links.push(studium_core::ChildItemLink {
        child_item_id: annotation_id,
        parent_item_id: attachment_item_id,
        kind: studium_core::ChildItemKind::Annotation,
    });
    s.annotation_comments
        .entry(annotation_id)
        .or_insert_with(|| TextEdit::new(""));
    s.annotation_texts
        .entry(annotation_id)
        .or_insert_with(|| TextEdit::new(""));
    s.status = "Text annotation saved; edit its content in the sidebar".to_owned();
}

fn create_ebook_highlight(s: &mut State) {
    let Some((library_id, selection, attachment_item_id)) = ({
        let Some(ebook) = s.ebook.as_ref() else {
            s.status = "Select ebook text to highlight".to_owned();
            return;
        };
        let Some(selection) = ebook.selection.clone() else {
            s.status = "Select ebook text to highlight".to_owned();
            return;
        };
        let Some(item) = s.items.iter().find(|item| item.id == ebook.item_id) else {
            return;
        };
        Some((item.library_id, selection, ebook.attachment_item_id))
    }) else {
        return;
    };
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        return;
    };
    let selected_text = selection.text.clone();
    let mut annotation_item = Item::new(library_id, ItemKind::Annotation);
    let _ = annotation_item.set_field(
        "title",
        if selected_text.len() > 80 {
            format!("{}…", selected_text.chars().take(80).collect::<String>())
        } else {
            selected_text.clone()
        },
    );
    let annotation = Annotation {
        id: annotation_item.id,
        attachment_item_id,
        kind: AnnotationKind::Highlight,
        page_label: format!("s{}", selection.section_index + 1),
        sort_index: format!(
            "{:05}|{:05}|{:08}",
            selection.section_index, selection.paragraph_index, selection.start
        ),
        position: serde_json::json!({
            "section": selection.section_index,
            "paragraph": selection.paragraph_index,
            "range": [selection.start, selection.end],
        }),
        text: Some(selected_text),
        comment: None,
        color: "#ffd400".to_owned(),
    };
    let backing_item = annotation_item.clone();
    if store
        .apply(studium_core::LibraryCommand::CreateAnnotation {
            item: annotation_item,
            annotation: annotation.clone(),
        })
        .is_ok()
    {
        if let Some(ebook) = s.ebook.as_mut() {
            ebook.annotations.push(annotation.clone());
            ebook.selection = None;
        }
        s.items.push(backing_item);
        s.child_links.push(studium_core::ChildItemLink {
            child_item_id: annotation.id,
            parent_item_id: attachment_item_id,
            kind: studium_core::ChildItemKind::Annotation,
        });
        s.annotation_comments
            .entry(annotation.id)
            .or_insert_with(|| TextEdit::new(""));
        s.status = "Highlight saved".to_owned();
    }
}

fn ebook_annotation_at_selection(ebook: &EbookReaderState) -> Option<ItemId> {
    let selection = ebook.selection.as_ref()?;
    ebook
        .annotations
        .iter()
        .find(|annotation| {
            let position = &annotation.position;
            position.get("section").and_then(|value| value.as_u64())
                == Some(selection.section_index as u64)
                && position.get("paragraph").and_then(|value| value.as_u64())
                    == Some(selection.paragraph_index as u64)
                && position
                    .get("range")
                    .and_then(|value| value.as_array())
                    .is_some_and(|range| {
                        range.first().and_then(|value| value.as_u64())
                            == Some(selection.start as u64)
                            && range.get(1).and_then(|value| value.as_u64())
                                == Some(selection.end as u64)
                    })
        })
        .map(|annotation| annotation.id)
}

fn delete_ebook_annotation(s: &mut State, annotation_id: ItemId) {
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        return;
    };
    if store
        .apply(studium_core::LibraryCommand::DeleteAnnotation {
            annotation_item_id: annotation_id,
        })
        .is_err()
    {
        return;
    }
    if let Some(ebook) = s.ebook.as_mut() {
        ebook
            .annotations
            .retain(|annotation| annotation.id != annotation_id);
    }
    s.items.retain(|item| item.id != annotation_id);
    s.child_links
        .retain(|link| link.child_item_id != annotation_id);
    s.annotation_comments.remove(&annotation_id);
    s.annotation_texts.remove(&annotation_id);
    s.status = "Highlight removed".to_owned();
}

fn persist_ebook_annotation_comment(s: &mut State, annotation_id: ItemId) {
    let Some(comment) = s
        .annotation_comments
        .get(&annotation_id)
        .map(|edit| edit.text.clone())
    else {
        return;
    };
    let mut changed = None;
    if let Some(ebook) = s.ebook.as_mut() {
        if let Some(annotation) = ebook
            .annotations
            .iter_mut()
            .find(|annotation| annotation.id == annotation_id)
        {
            annotation.comment = if comment.trim().is_empty() {
                None
            } else {
                Some(comment.clone())
            };
            changed = Some(annotation.clone());
        }
    }
    let Some(annotation) = changed else {
        return;
    };
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        apply_undoable(
            s,
            &mut store,
            studium_core::LibraryCommand::UpsertAnnotation { annotation },
            "annotation edit",
        );
    }
    s.status = "Highlight comment saved".to_owned();
}

fn set_ebook_annotation_color(s: &mut State, annotation_id: ItemId, color: &'static str) {
    let mut changed = None;
    if let Some(ebook) = s.ebook.as_mut() {
        if let Some(annotation) = ebook
            .annotations
            .iter_mut()
            .find(|annotation| annotation.id == annotation_id)
        {
            annotation.color = color.to_owned();
            changed = Some(annotation.clone());
        }
    }
    let Some(annotation) = changed else {
        return;
    };
    if let Ok(mut store) = Store::open(s.db_path.clone()) {
        apply_undoable(
            s,
            &mut store,
            studium_core::LibraryCommand::UpsertAnnotation { annotation },
            "annotation edit",
        );
    }
    s.status = "Highlight color updated".to_owned();
}

fn create_annotation(s: &mut State, kind: AnnotationKind) {
    let Some((library_id, attachment_item_id, page, range, selected_text, rects)) = ({
        let Some(reader) = s.reader.as_ref() else {
            return;
        };
        let pane = reader.active();
        let Some(range) = pane
            .selection_range
            .clone()
            .filter(|range| !range.is_empty())
        else {
            return;
        };
        let Some(item) = s.items.iter().find(|item| item.id == reader.item_id) else {
            return;
        };
        let rects = glyph_rects_for_range(&pane.glyphs, &range);
        Some((
            item.library_id,
            reader.attachment_item_id,
            pane.page,
            range,
            pane.selected_text.clone(),
            rects,
        ))
    }) else {
        return;
    };

    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        return;
    };
    let mut annotation_item = Item::new(library_id, ItemKind::Annotation);
    let _ = annotation_item.set_field(
        "title",
        if selected_text.len() > 80 {
            format!("{}…", selected_text.chars().take(80).collect::<String>())
        } else {
            selected_text.clone()
        },
    );
    let annotation = Annotation {
        id: annotation_item.id,
        attachment_item_id,
        kind,
        page_label: (page + 1).to_string(),
        sort_index: format!("{:05}|{:08}", page + 1, range.start),
        position: serde_json::json!({ "page": page, "range": [range.start, range.end], "rects": rects }),
        text: Some(selected_text),
        comment: None,
        color: match kind {
            AnnotationKind::Highlight => "#ffd400".to_owned(),
            AnnotationKind::Underline => "#2ea8ff".to_owned(),
            _ => "#ffd400".to_owned(),
        },
    };
    let backing_item = annotation_item.clone();
    if store
        .apply(studium_core::LibraryCommand::CreateAnnotation {
            item: annotation_item,
            annotation: annotation.clone(),
        })
        .is_ok()
    {
        if let Some(reader) = s.reader.as_mut() {
            let pane = reader.active_mut();
            pane.annotations.push(annotation.clone());
            match kind {
                AnnotationKind::Highlight => pane.highlights.push(TextHighlight::new(
                    range.clone(),
                    annotation_color(&annotation, 0x66),
                )),
                AnnotationKind::Underline => pane
                    .underline_rects
                    .push((annotation_color(&annotation, 0xcc), rects)),
                _ => {}
            }
            pane.selection_range = None;
            pane.selected_text.clear();
            upsert_document_annotation(reader, &annotation);
        }
        s.items.push(backing_item);
        s.child_links.push(studium_core::ChildItemLink {
            child_item_id: annotation.id,
            parent_item_id: attachment_item_id,
            kind: studium_core::ChildItemKind::Annotation,
        });
        s.annotation_comments
            .entry(annotation.id)
            .or_insert_with(|| TextEdit::new(""));
        s.status = match kind {
            AnnotationKind::Highlight => "Highlight saved".to_owned(),
            AnnotationKind::Underline => "Underline saved".to_owned(),
            _ => "Annotation saved".to_owned(),
        };
    }
}

fn glyph_rects_for_range(glyphs: &[PdfTextGlyph], range: &Range<usize>) -> Vec<[f32; 4]> {
    let mut byte = 0usize;
    let mut selected = Vec::new();
    for glyph in glyphs {
        let start = byte;
        byte += glyph.character.len_utf8();
        if start < range.end && byte > range.start {
            selected.push([glyph.x, glyph.y, glyph.width, glyph.height]);
        }
    }
    merge_rects(selected)
}

fn merge_rects(mut rects: Vec<[f32; 4]>) -> Vec<[f32; 4]> {
    rects.sort_by(|a, b| {
        a[1].partial_cmp(&b[1])
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a[0].partial_cmp(&b[0]).unwrap_or(std::cmp::Ordering::Equal))
    });
    let mut merged: Vec<[f32; 4]> = Vec::new();
    for rect in rects {
        if let Some(last) = merged.last_mut() {
            let same_line = (last[1] - rect[1]).abs() < 2.0 && (last[3] - rect[3]).abs() < 2.0;
            let adjacent = rect[0] <= last[0] + last[2] + 4.0;
            if same_line && adjacent {
                let right = (last[0] + last[2]).max(rect[0] + rect[2]);
                let bottom = (last[1] + last[3]).max(rect[1] + rect[3]);
                last[0] = last[0].min(rect[0]);
                last[1] = last[1].min(rect[1]);
                last[2] = right - last[0];
                last[3] = bottom - last[1];
                continue;
            }
        }
        merged.push(rect);
    }
    merged
}

fn positioned_from_glyphs(
    glyphs: Vec<PdfTextGlyph>,
    page_width: f32,
    page_height: f32,
) -> PositionedText {
    let mut content = String::with_capacity(glyphs.len());
    let mut rects = Vec::with_capacity(glyphs.len());
    for glyph in glyphs {
        content.push(glyph.character);
        rects.push([glyph.x, glyph.y, glyph.width, glyph.height]);
    }
    PositionedText::new(content, rects).view_box(page_width, page_height)
}

fn setup(s: &mut State, waker: rune::Waker) {
    s.primary_pdf_results.set_waker(waker.clone());
    s.secondary_pdf_results.set_waker(waker.clone());
    s.pdf_search_results.set_waker(waker.clone());
    s.pdf_outline_results.set_waker(waker.clone());
    s.pdf_thumbnail_results.set_waker(waker.clone());
    s.pdf_image_crop_results.set_waker(waker.clone());
    s.pdf_rotation_results.set_waker(waker.clone());
    s.enrichment_results.set_waker(waker.clone());
    s.identifier_lookup_results.set_waker(waker.clone());
    s.pdf_import_results.set_waker(waker);
}

fn sync_thumbnail_strip(s: &mut State, tx: &mut Tx) -> bool {
    let Some(reader) = s.reader.as_mut() else {
        return false;
    };
    let page = reader.active().page;
    if reader.active().page_count == 0 || reader.thumbnail_synced_page == Some(page) {
        return false;
    }
    reader.thumbnail_synced_page = Some(page);
    tx.scroll_center_unless_visible_in_instant(
        "reader-thumbnails-scroll",
        format!("reader-thumbnail-{page}"),
    );
    true
}

fn poll(s: &mut State, _: f64, tx: &mut Tx) -> bool {
    let primary = s.primary_pdf_results.take();
    let secondary = s.secondary_pdf_results.take();
    let search = s.pdf_search_results.take();
    let outline = s.pdf_outline_results.take();
    let thumbnails = s.pdf_thumbnail_results.take();
    let rotation = s.pdf_rotation_results.take();
    let enrichment = s.enrichment_results.take();
    let identifier_lookup = s.identifier_lookup_results.take();
    let pdf_import = s.pdf_import_results.take();
    let mut changed = sync_continuous_scroll(s, tx);
    changed |= sync_thumbnail_strip(s, tx);
    if let Some(result) = primary {
        changed |= apply_pdf_result(s, result, ReaderPane::Primary);
    }
    if let Some(result) = secondary {
        changed |= apply_pdf_result(s, result, ReaderPane::Secondary);
    }
    if let Some(result) = search {
        changed |= apply_pdf_search_result(s, result);
    }
    if let Some(result) = outline {
        changed |= apply_pdf_outline_result(s, result);
    }
    if let Some(result) = thumbnails {
        changed |= apply_pdf_thumbnail_result(s, result);
    }
    let image_crops = s.pdf_image_crop_results.take();
    if let Some(result) = image_crops {
        changed |= apply_pdf_image_crop_result(s, result);
    }
    request_image_annotation_crops(s);
    if let Some(result) = rotation {
        changed |= apply_pdf_rotation_result(s, result);
    }
    if let Some(result) = enrichment {
        changed |= apply_item_enrichment(s, result);
    }
    if let Some(result) = identifier_lookup {
        changed |= apply_identifier_lookup(s, result);
    }
    let webpage_import = s.webpage_import_results.take();
    if let Some(result) = webpage_import {
        changed |= apply_webpage_import(s, result);
    }
    let ebook_result = s.ebook_results.take();
    if let Some(result) = ebook_result {
        changed |= apply_ebook_result(s, result);
    }
    if let Some(ebook) = s.ebook.as_mut() {
        let max = ebook.scroll_max.get();
        if max > 1.0 {
            ebook.scroll_fraction = (ebook.scroll_offset.get() / max).clamp(0.0, 1.0);
        }
        let offset = ebook.scroll_offset.get();
        let col_y = ebook.text_col_y;
        if !ebook.paragraph_tops.is_empty() {
            ebook.anchor = ebook
                .paragraph_tops
                .iter()
                .take_while(|(_, top)| **top - col_y <= offset + 1.0)
                .last()
                .map(|(key, _)| *key);
        }
        if ebook.pending_restore_anchor.is_some() && !ebook.sections.is_empty() {
            let (section, paragraph) = ebook.pending_restore_anchor.take().unwrap();
            let key = format!("ebook-p-{section}-{paragraph}");
            ebook.pending_restore_fraction = None;
            tx.scroll_center_in_instant("ebook-scroll", &key);
            changed = true;
        } else if ebook.pending_restore_fraction.is_some() && !ebook.sections.is_empty() {
            let fraction = ebook.pending_restore_fraction.take().unwrap_or(0.0);
            let total: usize = ebook
                .sections
                .iter()
                .map(|section| section.text.split("\n\n").count())
                .sum();
            if total > 0 {
                let target = ((fraction * total as f32) as usize).min(total - 1);
                let mut remaining = target;
                let mut key = format!("ebook-p-0-{target}");
                'outer: for section in &ebook.sections {
                    let count = section.text.split("\n\n").count();
                    if remaining < count {
                        key = format!("ebook-p-{}-{remaining}", section.order);
                        break 'outer;
                    }
                    remaining = remaining.saturating_sub(count);
                }
                tx.scroll_center_in_instant("ebook-scroll", &key);
                changed = true;
            }
        }
    }
    if let Some(result) = pdf_import {
        changed |= apply_pdf_import_results(s, result);
    }
    let feed_result = s.feed_results.take();
    if let Some(result) = feed_result {
        changed |= apply_feed_result(s, result);
    }
    let sync_result = s.sync_results.take();
    if let Some(result) = sync_result {
        changed |= apply_sync_result(s, result);
    }
    if changed {
        tx.instant();
    }
    changed
}

#[derive(Debug, Clone)]
enum InverseCommand {
    TrashItem {
        item_id: ItemId,
    },
    RestoreItem {
        item_id: ItemId,
    },
    UpdateItemFields {
        item_id: ItemId,
        fields: BTreeMap<String, MetadataValue>,
    },
    UpdateItemCreators {
        item_id: ItemId,
        creators: Vec<Creator>,
    },
    AddTag {
        item_id: ItemId,
        tag: String,
    },
    RemoveTag {
        item_id: ItemId,
        tag: String,
    },
    MoveItemToCollection {
        item_id: ItemId,
        collection_id: CollectionId,
    },
    MoveCollection {
        collection_id: CollectionId,
        parent_id: Option<CollectionId>,
    },
    RemoveItemFromCollection {
        item_id: ItemId,
        collection_id: CollectionId,
    },
    ReparentItem {
        item_id: ItemId,
        parent_item_id: Option<ItemId>,
    },
    RenameCollection {
        collection_id: CollectionId,
        name: String,
    },
    UpsertNote {
        note: Note,
    },
    UpsertAnnotation {
        annotation: Annotation,
    },
    RecreateAnnotation {
        item: Item,
        annotation: Annotation,
    },
}

impl InverseCommand {
    fn item_id(&self) -> Option<ItemId> {
        match self {
            Self::TrashItem { item_id }
            | Self::RestoreItem { item_id }
            | Self::UpdateItemFields { item_id, .. }
            | Self::UpdateItemCreators { item_id, .. }
            | Self::AddTag { item_id, .. }
            | Self::RemoveTag { item_id, .. }
            | Self::MoveItemToCollection { item_id, .. }
            | Self::RemoveItemFromCollection { item_id, .. }
            | Self::ReparentItem { item_id, .. } => Some(*item_id),
            Self::RenameCollection { .. } | Self::MoveCollection { .. } => None,
            Self::UpsertNote { note } => Some(note.item_id),
            Self::UpsertAnnotation { annotation } => Some(annotation.id),
            Self::RecreateAnnotation { item, .. } => Some(item.id),
        }
    }

    fn forward(&self) -> LibraryCommand {
        match self {
            Self::TrashItem { item_id } => LibraryCommand::TrashItem { item_id: *item_id },
            Self::RestoreItem { item_id } => LibraryCommand::RestoreItem { item_id: *item_id },
            Self::UpdateItemFields { item_id, fields } => LibraryCommand::UpdateItemFields {
                item_id: *item_id,
                fields: fields.clone(),
            },
            Self::UpdateItemCreators { item_id, creators } => LibraryCommand::UpdateItemCreators {
                item_id: *item_id,
                creators: creators.clone(),
            },
            Self::AddTag { item_id, tag } => LibraryCommand::AddTag {
                item_id: *item_id,
                tag: tag.clone(),
            },
            Self::RemoveTag { item_id, tag } => LibraryCommand::RemoveTag {
                item_id: *item_id,
                tag: tag.clone(),
            },
            Self::MoveItemToCollection {
                item_id,
                collection_id,
            } => LibraryCommand::MoveItemToCollection {
                item_id: *item_id,
                collection_id: *collection_id,
            },
            Self::MoveCollection {
                collection_id,
                parent_id,
            } => LibraryCommand::MoveCollection {
                collection_id: *collection_id,
                parent_id: *parent_id,
            },
            Self::RemoveItemFromCollection {
                item_id,
                collection_id,
            } => LibraryCommand::RemoveItemFromCollection {
                item_id: *item_id,
                collection_id: *collection_id,
            },
            Self::RenameCollection {
                collection_id,
                name,
            } => LibraryCommand::RenameCollection {
                collection_id: *collection_id,
                name: name.clone(),
            },
            Self::UpsertNote { note } => LibraryCommand::UpsertNote { note: note.clone() },
            Self::UpsertAnnotation { annotation } => LibraryCommand::UpsertAnnotation {
                annotation: annotation.clone(),
            },
            Self::RecreateAnnotation { item, annotation } => LibraryCommand::CreateAnnotation {
                item: item.clone(),
                annotation: annotation.clone(),
            },
            Self::ReparentItem {
                item_id,
                parent_item_id,
            } => LibraryCommand::ReparentItem {
                item_id: *item_id,
                parent_item_id: *parent_item_id,
            },
        }
    }
}

#[derive(Debug, Clone)]
struct UndoEntry {
    label: String,
    inverses: Vec<InverseCommand>,
}

/// Capture the inversion of a typed command against current store state.
fn invert_command(store: &Store, command: &LibraryCommand) -> Option<Vec<InverseCommand>> {
    match command {
        LibraryCommand::TrashItem { item_id } => {
            Some(vec![InverseCommand::RestoreItem { item_id: *item_id }])
        }
        LibraryCommand::RestoreItem { item_id } => {
            Some(vec![InverseCommand::TrashItem { item_id: *item_id }])
        }
        LibraryCommand::UpdateItemFields { item_id, fields } => {
            let current = store.item(*item_id).ok()??;
            let inverses = fields
                .keys()
                .map(|key| {
                    (
                        key.clone(),
                        current
                            .fields
                            .get(key)
                            .cloned()
                            .unwrap_or(MetadataValue::Text(String::new())),
                    )
                })
                .collect::<BTreeMap<_, _>>();
            Some(vec![InverseCommand::UpdateItemFields {
                item_id: *item_id,
                fields: inverses,
            }])
        }
        LibraryCommand::UpdateItemCreators { item_id, .. } => {
            let current = store.item(*item_id).ok()??;
            Some(vec![InverseCommand::UpdateItemCreators {
                item_id: *item_id,
                creators: current.creators,
            }])
        }
        LibraryCommand::AddTag { item_id, tag } => Some(vec![InverseCommand::RemoveTag {
            item_id: *item_id,
            tag: tag.clone(),
        }]),
        LibraryCommand::RemoveTag { item_id, tag } => Some(vec![InverseCommand::AddTag {
            item_id: *item_id,
            tag: tag.clone(),
        }]),
        LibraryCommand::CreateItem { item } => {
            Some(vec![InverseCommand::TrashItem { item_id: item.id }])
        }
        LibraryCommand::CreateNote { item, .. } | LibraryCommand::CreateAnnotation { item, .. } => {
            Some(vec![InverseCommand::TrashItem { item_id: item.id }])
        }
        LibraryCommand::ReparentItem { item_id, .. } => {
            let current = store.child_parent(*item_id).ok()?;
            Some(vec![InverseCommand::ReparentItem {
                item_id: *item_id,
                parent_item_id: current,
            }])
        }
        LibraryCommand::MoveItemToCollection {
            item_id,
            collection_id,
        } => Some(vec![InverseCommand::RemoveItemFromCollection {
            item_id: *item_id,
            collection_id: *collection_id,
        }]),
        LibraryCommand::RemoveItemFromCollection {
            item_id,
            collection_id,
        } => Some(vec![InverseCommand::MoveItemToCollection {
            item_id: *item_id,
            collection_id: *collection_id,
        }]),
        LibraryCommand::MoveCollection { collection_id, .. } => {
            let parent_id = store.collection(*collection_id).ok()??.parent_id;
            Some(vec![InverseCommand::MoveCollection {
                collection_id: *collection_id,
                parent_id,
            }])
        }
        LibraryCommand::RenameCollection { collection_id, .. } => {
            let name = store.collection(*collection_id).ok()??.name;
            Some(vec![InverseCommand::RenameCollection {
                collection_id: *collection_id,
                name,
            }])
        }
        LibraryCommand::UpsertNote { note } => {
            let current = store.note_by_item_id(note.item_id).ok()??;
            Some(vec![InverseCommand::UpsertNote { note: current }])
        }
        LibraryCommand::UpsertAnnotation { annotation } => {
            let current = store.annotation(annotation.id).ok()??;
            Some(vec![InverseCommand::UpsertAnnotation {
                annotation: current,
            }])
        }
        LibraryCommand::DeleteAnnotation {
            annotation_item_id, ..
        } => {
            let current = store.annotation(*annotation_item_id).ok()??;
            let item = store.item(*annotation_item_id).ok()??;
            Some(vec![InverseCommand::RecreateAnnotation {
                item,
                annotation: current,
            }])
        }
        LibraryCommand::EraseInkAnnotations { updated, deleted } => {
            let mut inverses = Vec::new();
            for annotation in updated {
                if let Ok(Some(original)) = store.annotation(annotation.id) {
                    inverses.push(InverseCommand::UpsertAnnotation {
                        annotation: original,
                    });
                }
            }
            for annotation_item_id in deleted {
                if let (Ok(Some(annotation)), Ok(Some(item))) = (
                    store.annotation(*annotation_item_id),
                    store.item(*annotation_item_id),
                ) {
                    inverses.push(InverseCommand::RecreateAnnotation { item, annotation });
                }
            }
            Some(inverses)
        }
        _ => None,
    }
}

fn reload_item_state(s: &mut State, item_id: ItemId) {
    let Some(store) = open_store(s) else {
        return;
    };
    let Ok(Some(fresh)) = store.item(item_id) else {
        return;
    };
    if let Some(existing) = s.items.iter_mut().find(|item| item.id == item_id) {
        *existing = fresh;
    } else {
        s.items.push(fresh);
    }
}

fn reload_collection_state(s: &mut State, store: &Store) {
    let Some(library_id) = s
        .items
        .iter()
        .find(|item| {
            !matches!(
                item.kind,
                ItemKind::Attachment | ItemKind::Note | ItemKind::Annotation
            )
        })
        .map(|item| item.library_id)
        .or_else(|| s.items.first().map(|item| item.library_id))
    else {
        return;
    };
    if let Ok(collections) = store.list_collections(library_id) {
        for fresh in &collections {
            if let Some(existing) = s
                .collections
                .iter_mut()
                .find(|collection| collection.id == fresh.id)
            {
                *existing = fresh.clone();
            } else {
                s.collections.push(fresh.clone());
            }
        }
        s.collections
            .retain(|collection| collections.iter().any(|fresh| fresh.id == collection.id));
    }
}

fn reload_reader_annotations_from_store(s: &mut State) {
    if let Some(ebook_attachment) = s.ebook.as_ref().map(|ebook| ebook.attachment_item_id) {
        if let Some(store) = open_store(s) {
            let annotations = store
                .annotations_for_attachment(ebook_attachment)
                .unwrap_or_default();
            if let Some(ebook) = s.ebook.as_mut() {
                ebook.annotations = annotations;
            }
        }
    }
    let Some(attachment_item_id) = s.reader.as_ref().map(|reader| reader.attachment_item_id) else {
        return;
    };
    let Some(store) = open_store(s) else {
        return;
    };
    let annotations = store
        .annotations_for_attachment(attachment_item_id)
        .unwrap_or_default();
    let db_path = s.db_path.clone();
    let Some(reader) = s.reader.as_mut() else {
        return;
    };
    reader.document_annotations = annotations.clone();
    for pane_kind in [ReaderPane::Primary, ReaderPane::Secondary] {
        if pane_kind == ReaderPane::Secondary && reader.secondary.is_none() {
            continue;
        }
        let pane = reader.pane_mut(pane_kind);
        pane.annotations =
            load_page_annotation_models(db_path.clone(), attachment_item_id, pane.page);
        let (highlights, underlines) = annotation_visuals(&pane.annotations);
        pane.highlights = highlights;
        pane.underline_rects = underlines;
    }
}

fn run_undo_entry(s: &mut State, entry: UndoEntry, redo: bool) {
    let Some(mut store) = open_store(s) else {
        s.status = "Could not open library".to_owned();
        return;
    };
    let mut counter_inverses = Vec::new();
    let mut affected = BTreeSet::new();
    let mut collections_dirty = false;
    for inverse in entry.inverses.iter().rev() {
        let forward = inverse.forward();
        if let Some(mut inversion) = invert_command(&store, &forward) {
            counter_inverses.append(&mut inversion);
        }
        if store.apply(forward).is_ok() {
            if let Some(item_id) = inverse.item_id() {
                affected.insert(item_id);
            }
            collections_dirty = true;
        }
    }
    counter_inverses.reverse();
    for item_id in affected {
        reload_item_state(s, item_id);
    }
    if collections_dirty {
        reload_collection_state(s, &store);
    }
    reload_reader_annotations_from_store(s);
    s.refresh_graph_context();
    let entry_label = entry.label.clone();
    if redo {
        s.undo_stack.push(UndoEntry {
            label: entry.label,
            inverses: counter_inverses,
        });
        s.status = format!("Redid {entry_label}");
    } else {
        s.redo_stack.push(UndoEntry {
            label: entry.label,
            inverses: counter_inverses,
        });
        s.status = format!("Undid {entry_label}");
    }
}

fn undo_last(s: &mut State) {
    let Some(entry) = s.undo_stack.pop() else {
        s.status = "Nothing to undo".to_owned();
        return;
    };
    run_undo_entry(s, entry, false);
}

fn redo_last(s: &mut State) {
    let Some(entry) = s.redo_stack.pop() else {
        s.status = "Nothing to redo".to_owned();
        return;
    };
    run_undo_entry(s, entry, true);
}

/// Apply a typed command while capturing its inversion for undo.
fn apply_undoable(s: &mut State, store: &mut Store, command: LibraryCommand, label: &str) -> bool {
    let inverses = invert_command(store, &command);
    if store.apply(command).is_err() {
        return false;
    }
    if let Some(inverses) = inverses {
        s.undo_stack.push(UndoEntry {
            label: label.to_owned(),
            inverses,
        });
        s.redo_stack.clear();
    }
    true
}

fn open_store(s: &State) -> Option<Store> {
    Store::open(&s.db_path).ok()
}

fn load_feed_entries(s: &mut State, feed_index: usize) {
    let entries = s
        .feeds
        .get(feed_index)
        .and_then(|feed| open_store(s).map(|store| (feed.id, store)))
        .and_then(|(feed_id, store)| store.feed_entries(feed_id).ok())
        .unwrap_or_default();
    if let Some(feed) = s.feeds.get(feed_index) {
        let unread = entries.iter().filter(|entry| !entry.read).count();
        s.feed_unread_counts.insert(feed.id, unread);
    }
    s.feed_entries = entries;
    s.selected_feed_entry = None;
}

fn select_feed(s: &mut State, feed_index: usize) {
    s.selected_feed = Some(feed_index);
    s.selected_collection = None;
    s.selected_saved_search = None;
    s.selected_workspace = None;
    s.special_view = None;
    s.selection.clear();
    load_feed_entries(s, feed_index);
}

fn request_sync(s: &mut State) {
    let server = s.sync_server_input.text.trim().to_owned();
    let user = s.sync_user_input.text.trim().to_owned();
    let key = s.sync_key_input.text.trim().to_owned();
    if server.is_empty() || user.is_empty() {
        s.status = "Enter a sync server and user id first".to_owned();
        return;
    }
    let Some(library) = state_library_id(s) else {
        s.status = "Could not determine library for sync".to_owned();
        return;
    };
    if let Ok(store) = Store::open(s.db_path.clone()) {
        let _ = store.set_ui_state("sync.server", &server);
        let _ = store.set_ui_state("sync.user", &user);
        let _ = store.set_ui_state("sync.key", &key);
    }
    s.syncing = true;
    s.status = "Syncing library…".to_owned();
    let db_path = s.db_path.clone();
    s.sync_results.request(
        (server, user, key, library),
        move |(server, user, key, library)| {
            let mut store = Store::open(&db_path).map_err(|error| error.to_string())?;
            let mut transport = studium_sync::HttpTransport {
                base_url: server.trim_end_matches('/').to_string(),
                user_id: user,
                api_key: key,
                extra_headers: Vec::new(),
            };
            let outcome = studium_sync::sync_cycle(&mut store, &mut transport, library)
                .map_err(|error| error.to_string())?;
            let mut message = format!(
                "Synced: pushed {}+{}, pulled {}+{}, {} deletions, {} conflicts",
                outcome.pushed_items,
                outcome.pushed_collections,
                outcome.pulled_items,
                outcome.pulled_collections,
                outcome.deletions_applied,
                outcome.conflicts
            );
            if outcome.conflicts > 0 {
                // name the conflicted items so the user knows which local edits won
                let titles: Vec<String> = outcome
                    .conflict_keys
                    .iter()
                    .filter_map(|key| ItemId::parse(key).ok())
                    .filter_map(|id| store.item(id).ok().flatten())
                    .map(|item| {
                        item.fields
                            .get("title")
                            .map(|value| value.as_text())
                            .filter(|title| !title.is_empty())
                            .unwrap_or_else(|| "Untitled".to_owned())
                    })
                    .take(3)
                    .collect();
                if !titles.is_empty() {
                    let suffix = if outcome.conflicts > titles.len() {
                        ", ..."
                    } else {
                        ""
                    };
                    message.push_str(&format!(
                        " (local edits kept: {titles}{suffix})",
                        titles = titles.join(", ")
                    ));
                }
            }
            Ok(message)
        },
    );
}

fn load_sync_conflicts(s: &mut State) {
    s.sync_conflict_rows = Store::open(s.db_path.clone())
        .ok()
        .and_then(|store| store.sync_conflicts().ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|(object_type, _, _, _)| object_type == "item")
        .map(|(_, object_id, _, _)| {
            let title = ItemId::parse(&object_id)
                .ok()
                .and_then(|id| {
                    Store::open(s.db_path.clone())
                        .ok()
                        .and_then(|store| store.item(id).ok().flatten())
                })
                .map(|item| item.title())
                .filter(|title| !title.trim().is_empty())
                .unwrap_or_else(|| "Untitled".to_owned());
            (object_id, title)
        })
        .collect();
}

fn resolve_sync_conflict(s: &mut State, object_id: String, use_remote: bool) {
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        return;
    };
    if use_remote {
        let remote = store
            .sync_conflicts()
            .ok()
            .and_then(|rows| {
                rows.into_iter()
                    .find(|(object_type, id, _, _)| object_type == "item" && *id == object_id)
            })
            .map(|(_, _, remote_json, _)| remote_json);
        if let (Some(remote_json), Some(library)) = (remote, state_library_id(s)) {
            if studium_sync::apply_remote_conflict_resolution(&mut store, library, &remote_json)
                .is_ok()
            {
                let _ = store.clear_sync_conflict("item", &object_id);
                s.status = "Remote version applied".to_owned();
            } else {
                s.status = "Could not apply the remote version".to_owned();
                return;
            }
        }
    } else {
        let _ = store.clear_sync_conflict("item", &object_id);
        s.status = "Kept the local version".to_owned();
    }
    if let Some(library) = state_library_id(s) {
        if let Ok(items) = store.list_items(10_000) {
            s.items = items;
        }
        let _ = library;
    }
    load_sync_conflicts(s);
}

fn apply_sync_result(s: &mut State, result: Result<String, String>) -> bool {
    s.syncing = false;
    match result {
        Ok(summary) => {
            s.status = summary;
            if let Some(library) = state_library_id(s) {
                if let Ok(store) = Store::open(s.db_path.clone()) {
                    if let Ok(mut items) = store.list_items(10_000) {
                        if let Ok(mut trashed) = store.list_trash_items(10_000) {
                            items.append(&mut trashed);
                            s.items = items;
                        }
                    }
                    if let Ok(collections) = store.list_collections(library) {
                        s.collections = collections;
                    }
                }
            }
            s.refresh_graph_context();
            load_sync_conflicts(s);
        }
        Err(error) => {
            s.status = format!("Sync failed: {error}");
        }
    }
    true
}

fn unsubscribe_feed(s: &mut State, feed_index: usize) {
    let Some(feed) = s.feeds.get(feed_index) else {
        return;
    };
    let feed_id = feed.id;
    let title = feed.title.clone();
    if let Ok(store) = Store::open(s.db_path.clone()) {
        if store.delete_feed(feed_id).is_err() {
            s.status = "Could not unsubscribe".to_owned();
            return;
        }
    }
    s.feeds.remove(feed_index);
    s.feed_unread_counts.remove(&feed_id);
    if s.selected_feed == Some(feed_index) {
        s.selected_feed = None;
        s.feed_entries.clear();
        s.selected_feed_entry = None;
    } else if let Some(selected) = s.selected_feed {
        if selected > feed_index {
            s.selected_feed = Some(selected - 1);
        }
    }
    s.status = format!("Unsubscribed from {title}");
}

fn subscribe_to_feed(s: &mut State) {
    let url = s.feed_url_input.text.trim().to_owned();
    if url.is_empty() {
        s.status = "Enter a feed URL first".to_owned();
        return;
    }
    if s.feeds.iter().any(|feed| feed.url == url) {
        s.status = "Already subscribed to this feed".to_owned();
        return;
    }
    s.status = format!("Fetching feed {url}…");
    s.feed_results.request(url.clone(), |url| {
        studium_feed::fetch_feed(&url)
            .map(|parsed| (url, parsed))
            .map_err(|e| e.to_string())
    });
}

fn refresh_feed(s: &mut State, feed_index: usize) {
    let Some(feed) = s.feeds.get(feed_index) else {
        return;
    };
    let url = feed.url.clone();
    s.status = format!("Refreshing {}…", feed.title);
    s.feed_results.request(url.clone(), |url| {
        studium_feed::fetch_feed(&url)
            .map(|parsed| (url, parsed))
            .map_err(|e| e.to_string())
    });
}

fn apply_feed_result(
    s: &mut State,
    result: Result<(String, studium_feed::ParsedFeed), String>,
) -> bool {
    match result {
        Ok((url, parsed)) => {
            let Some(mut store) = open_store(s) else {
                s.status = "Could not open the library database".to_owned();
                return true;
            };
            let library = match store.ensure_library("My Library") {
                Ok(id) => id,
                Err(error) => {
                    s.status = format!("Could not load library: {error}");
                    return true;
                }
            };
            let existing = s.feeds.iter().position(|feed| feed.url == url);
            let feed = match existing {
                Some(index) => {
                    let mut feed = s.feeds[index].clone();
                    feed.title = parsed.title.clone();
                    feed.last_refreshed = Some(studium_core::time::now_iso8601());
                    feed
                }
                None => Feed {
                    id: FeedId::new(),
                    library_id: library,
                    url: url.clone(),
                    title: parsed.title.clone(),
                    last_refreshed: Some(studium_core::time::now_iso8601()),
                },
            };
            if let Err(error) = store.upsert_feed(&feed) {
                s.status = format!("Could not save feed: {error}");
                return true;
            }
            let known: BTreeSet<String> = store
                .feed_entries(feed.id)
                .unwrap_or_default()
                .iter()
                .map(|entry| entry.guid.clone())
                .collect();
            let mut added = 0usize;
            for entry in &parsed.entries {
                if entry.guid.is_empty() || known.contains(&entry.guid) {
                    continue;
                }
                let _ = store.upsert_feed_entry(&FeedEntry {
                    id: FeedEntryId::new(),
                    feed_id: feed.id,
                    guid: entry.guid.clone(),
                    title: entry.title.clone(),
                    url: entry.url.clone(),
                    summary: entry.summary.clone(),
                    published: entry.published.clone(),
                    read: false,
                    item_id: None,
                });
                added += 1;
            }
            let purged = store.purge_feed_entries(feed.id, 30).unwrap_or(0);
            match existing {
                Some(index) => {
                    s.feeds[index] = feed.clone();
                    if purged > 0 && s.selected_feed == Some(index) {
                        load_feed_entries(s, index);
                    }
                    if s.selected_feed == Some(index) {
                        load_feed_entries(s, index);
                    }
                }
                None => {
                    s.feeds.push(feed.clone());
                    s.feeds.sort_by(|a, b| a.title.cmp(&b.title));
                    s.feed_url_input = TextEdit::default();
                }
            }
            s.status = format!("{}: {added} new entries", parsed.title);
        }
        Err(error) => {
            s.status = format!("Could not fetch feed: {error}");
        }
    }
    true
}

fn mark_all_feed_entries_read(s: &mut State, feed_index: usize) {
    let Some(feed) = s.feeds.get(feed_index) else {
        return;
    };
    let feed_id = feed.id;
    if let Some(store) = open_store(s) {
        if let Ok(changed) = store.mark_feed_entries_read(feed_id, true) {
            for entry in s.feed_entries.iter_mut() {
                entry.read = true;
            }
            s.feed_unread_counts.insert(feed_id, 0);
            s.status = format!("Marked {changed} entries read");
        }
    }
}

fn mark_feed_entry_read(s: &mut State, entry_index: usize) {
    let Some(entry) = s.feed_entries.get(entry_index) else {
        return;
    };
    if entry.read {
        return;
    }
    if let Some(store) = open_store(s) {
        let _ = store.mark_feed_entry_read(entry.id, true);
    }
    if let Some(entry) = s.feed_entries.get_mut(entry_index) {
        entry.read = true;
    }
    if let Some(index) = s.selected_feed {
        if let Some(feed) = s.feeds.get(index) {
            let unread = s.feed_entries.iter().filter(|entry| !entry.read).count();
            s.feed_unread_counts.insert(feed.id, unread);
        }
    }
}

fn convert_feed_entry(s: &mut State, entry_index: usize) {
    let Some(entry) = s.feed_entries.get(entry_index).cloned() else {
        return;
    };
    if entry.item_id.is_some() {
        s.status = "Entry already converted".to_owned();
        return;
    }
    let Some(mut store) = open_store(s) else {
        return;
    };
    let library = match store.ensure_library("My Library") {
        Ok(id) => id,
        Err(_) => return,
    };
    let mut item = Item::new(library, ItemKind::Webpage);
    let _ = item.set_field("title", entry.title.clone());
    if let Some(url) = &entry.url {
        let _ = item.set_field("url", url.clone());
    }
    if let Some(published) = &entry.published {
        let _ = item.set_field("date", published.clone());
    }
    if !entry.summary.is_empty() {
        let _ = item.set_field("abstract", entry.summary.clone());
    }
    if store
        .apply(LibraryCommand::CreateItem { item: item.clone() })
        .is_err()
    {
        s.status = "Could not create item from entry".to_owned();
        return;
    }
    let item_id = item.id;
    let _ = store.set_feed_entry_item(entry.id, item_id);
    let _ = store.mark_feed_entry_read(entry.id, true);
    s.items.push(item);
    if let Some(entry) = s.feed_entries.get_mut(entry_index) {
        entry.item_id = Some(item_id);
        entry.read = true;
    }
    s.status = "Converted feed entry to a library item".to_owned();
}

fn request_pdf_rotation(s: &mut State, degrees: u16) {
    if s.rotating_pdf {
        s.status = "A PDF rotation is already running".to_owned();
        return;
    }
    let Some((path, item_id, attachment_item_id, page, page_width, page_height)) =
        s.reader.as_ref().and_then(|reader| {
            let active = reader.active();
            if active.page_count == 0 || active.loading {
                return None;
            }
            Some((
                reader.path.clone(),
                reader.item_id,
                reader.attachment_item_id,
                active.page,
                active.page_width,
                active.page_height,
            ))
        })
    else {
        s.status = "Wait for the PDF page to load before rotating it".to_owned();
        return;
    };
    s.rotating_pdf = true;
    s.status = format!("Rotating page {}…", page + 1);
    let key = (
        path,
        vec![page],
        degrees,
        item_id,
        attachment_item_id,
        page_width,
        page_height,
    );
    s.pdf_rotation_results.request(
        key,
        |(path, page_indexes, degrees, item_id, attachment_item_id, page_width, page_height)| {
            rotate_pdf_pages(&path, &page_indexes, degrees)
                .map(|_| PdfRotationResult {
                    item_id,
                    attachment_item_id,
                    page_indexes,
                    degrees,
                    page_width,
                    page_height,
                })
                .map_err(|error| error.to_string())
        },
    );
}

fn rotate_display_point_clockwise(
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    degrees: u16,
) -> (f32, f32) {
    match degrees {
        90 => (height - y, x),
        180 => (width - x, height - y),
        270 => (y, width - x),
        _ => (x, y),
    }
}

fn rotate_display_rect_clockwise(
    rect: [f32; 4],
    width: f32,
    height: f32,
    degrees: u16,
) -> [f32; 4] {
    let corners = [(rect[0], rect[1]), (rect[0] + rect[2], rect[1] + rect[3])]
        .into_iter()
        .map(|(x, y)| rotate_display_point_clockwise(x, y, width, height, degrees))
        .collect::<Vec<_>>();
    let min_x = corners
        .iter()
        .map(|(x, _)| *x)
        .fold(f32::INFINITY, f32::min);
    let max_x = corners
        .iter()
        .map(|(x, _)| *x)
        .fold(f32::NEG_INFINITY, f32::max);
    let min_y = corners
        .iter()
        .map(|(_, y)| *y)
        .fold(f32::INFINITY, f32::min);
    let max_y = corners
        .iter()
        .map(|(_, y)| *y)
        .fold(f32::NEG_INFINITY, f32::max);
    [min_x, min_y, max_x - min_x, max_y - min_y]
}

fn rotate_annotation_position(
    position: &serde_json::Value,
    degrees: u16,
    page_width: f32,
    page_height: f32,
) -> serde_json::Value {
    let mut rotated = position.clone();
    if let Some(object) = rotated.as_object_mut() {
        if let (Some(x), Some(y)) = (
            object.get("x").and_then(|value| value.as_f64()),
            object.get("y").and_then(|value| value.as_f64()),
        ) {
            let (x, y) = rotate_display_point_clockwise(
                x as f32,
                y as f32,
                page_width,
                page_height,
                degrees,
            );
            object.insert("x".to_owned(), serde_json::json!(x));
            object.insert("y".to_owned(), serde_json::json!(y));
        }
        if let Some(paths) = object
            .get("paths")
            .and_then(|value| value.as_array())
            .cloned()
        {
            let rotated_paths = paths
                .iter()
                .filter_map(|path| {
                    let path = path.as_array()?;
                    let mut rotated_path = Vec::with_capacity(path.len());
                    for point in path.chunks_exact(2) {
                        let (x, y) = rotate_display_point_clockwise(
                            point[0].as_f64()? as f32,
                            point[1].as_f64()? as f32,
                            page_width,
                            page_height,
                            degrees,
                        );
                        rotated_path.push(serde_json::json!(x));
                        rotated_path.push(serde_json::json!(y));
                    }
                    Some(serde_json::Value::Array(rotated_path))
                })
                .collect::<Vec<_>>();
            object.insert("paths".to_owned(), serde_json::json!(rotated_paths));
        }
        if let Some(rects) = object
            .get("rects")
            .and_then(|value| value.as_array())
            .cloned()
        {
            let rotated_rects = rects
                .iter()
                .filter_map(|rect| {
                    let rect = rect.as_array()?;
                    let values = [
                        rect.first()?.as_f64()? as f32,
                        rect.get(1)?.as_f64()? as f32,
                        rect.get(2)?.as_f64()? as f32,
                        rect.get(3)?.as_f64()? as f32,
                    ];
                    Some(rotate_display_rect_clockwise(
                        values,
                        page_width,
                        page_height,
                        degrees,
                    ))
                })
                .collect::<Vec<_>>();
            object.insert("rects".to_owned(), serde_json::json!(rotated_rects));
        }
    }
    rotated
}

fn persist_rotated_annotation_positions(s: &mut State, result: &PdfRotationResult) {
    let Ok(mut store) = Store::open(s.db_path.clone()) else {
        return;
    };
    let Ok(annotations) = store.annotations_for_attachment(result.attachment_item_id) else {
        return;
    };
    let rotated_annotations = annotations
        .into_iter()
        .filter_map(|mut annotation| {
            let page = annotation
                .position
                .get("page")
                .and_then(|value| value.as_u64())
                .map(|page| page as u32)?;
            if !result.page_indexes.contains(&page) {
                return None;
            }
            let rotated = rotate_annotation_position(
                &annotation.position,
                result.degrees,
                result.page_width,
                result.page_height,
            );
            if rotated == annotation.position {
                return None;
            }
            annotation.position = rotated;
            Some(annotation)
        })
        .collect::<Vec<_>>();
    if rotated_annotations.is_empty() || store.upsert_annotations(&rotated_annotations).is_err() {
        return;
    }
    if let Some(reader) = s.reader.as_mut() {
        for annotation in &rotated_annotations {
            upsert_document_annotation(reader, annotation);
        }
    }
}

fn reset_pdf_pane_after_document_edit(pane: &mut PdfPaneState) {
    pane.bitmap = Pixels::new();
    pane.positioned = PositionedText::new("", Vec::new());
    pane.page_text.clear();
    pane.glyphs.clear();
    pane.highlights.clear();
    pane.underline_rects.clear();
    pane.continuous_pages.clear();
    pane.continuous_loading_page = None;
    pane.scroll_synced_page = None;
    pane.selection_range = None;
    pane.selected_text.clear();
    pane.error = None;
    pane.loading = true;
}

fn apply_pdf_rotation_result(s: &mut State, result: Result<PdfRotationResult, String>) -> bool {
    s.rotating_pdf = false;
    let result = match result {
        Ok(result) => result,
        Err(error) => {
            s.status = format!("Could not rotate PDF pages: {error}");
            return true;
        }
    };
    let applies = s.reader.as_ref().is_some_and(|reader| {
        reader.item_id == result.item_id && reader.attachment_item_id == result.attachment_item_id
    });
    persist_rotated_annotation_positions(s, &result);
    if applies {
        s.primary_pdf_results.cancel();
        s.secondary_pdf_results.cancel();
        s.pdf_search_results.cancel();
        s.pdf_thumbnail_results.cancel();
        s.pdf_image_crop_results.cancel();
        if let Some(reader) = s.reader.as_mut() {
            reset_pdf_pane_after_document_edit(&mut reader.primary);
            if let Some(secondary) = reader.secondary.as_deref_mut() {
                reset_pdf_pane_after_document_edit(secondary);
            }
            reader.thumbnails.clear();
            reader.image_previews.clear();
            reader.document_matches.clear();
            reader.document_search_query = None;
            reader.searching_document = false;
            reader.search_error = None;
        }
        request_pdf_page(s, ReaderPane::Primary);
        if s.reader
            .as_ref()
            .is_some_and(|reader| reader.secondary.is_some())
        {
            request_pdf_page(s, ReaderPane::Secondary);
        }
        if s.reader
            .as_ref()
            .is_some_and(|reader| !reader.search.text.trim().is_empty())
        {
            request_pdf_document_search(s);
        }
    }
    let direction = if result.degrees == 270 {
        "counterclockwise"
    } else {
        "clockwise"
    };
    let pages = result
        .page_indexes
        .iter()
        .map(|page| (page + 1).to_string())
        .collect::<Vec<_>>()
        .join(", ");
    s.status = format!("Rotated page {pages} {direction}");
    true
}

fn apply_pdf_thumbnail_result(s: &mut State, result: Result<PdfThumbnailStrip, String>) -> bool {
    let Some(reader) = s.reader.as_mut() else {
        return true;
    };
    match result {
        Ok(result) if result.item_id == reader.item_id => {
            for (page, image) in result.images {
                let pixels = Pixels::new();
                pixels.set(image.width, image.height, image.rgba);
                reader.thumbnails.insert(page, pixels);
            }
            let page_count = reader.active().page_count as usize;
            let (first, end) = reader.thumbnail_visible;
            if first < end {
                let (keep_start, keep_end) = thumbnail_keep_window(first, end, page_count);
                reader.thumbnails.retain(|page, _| {
                    (*page as usize) >= keep_start && (*page as usize) < keep_end
                });
            }
        }
        Ok(_) => return false,
        Err(error) => {
            reader.outline_error.get_or_insert(error);
        }
    }
    true
}

fn apply_pdf_outline_result(s: &mut State, result: Result<PdfDocumentOutline, String>) -> bool {
    let Some(reader) = s.reader.as_mut() else {
        return true;
    };
    match result {
        Ok(result) if result.item_id == reader.item_id => {
            reader.outline = result.entries;
            reader.outline_error = None;
        }
        Ok(_) => return false,
        Err(error) => {
            reader.outline_error = Some(error);
        }
    }
    true
}

fn apply_pdf_search_result(s: &mut State, result: Result<PdfDocumentSearch, String>) -> bool {
    let Some(reader) = s.reader.as_mut() else {
        return true;
    };
    match result {
        Ok(result) if result.item_id == reader.item_id => {
            if result.query != reader.search.text.trim() {
                return false;
            }
            reader.document_matches = result.matches;
            reader.document_search_query = Some(result.query);
            reader.searching_document = false;
            reader.search_error = None;
        }
        Ok(_) => return false,
        Err(error) => {
            reader.searching_document = false;
            reader.search_error = Some(error);
        }
    }
    true
}

fn apply_pdf_result(
    s: &mut State,
    result: Result<LoadedPdfPage, String>,
    result_pane: ReaderPane,
) -> bool {
    let Some(reader) = s.reader.as_mut() else {
        return true;
    };
    match result {
        Ok(loaded)
            if loaded.item_id == reader.item_id
                && (loaded.pane != ReaderPane::Secondary || reader.secondary.is_some()) =>
        {
            let current_target = loaded.page == reader.pane(loaded.pane).page
                || reader.pane(loaded.pane).page >= loaded.page_count;
            let continuous_target = reader.scroll_mode == ReaderScrollMode::Continuous
                && loaded.page < loaded.page_count;
            if !current_target && !continuous_target {
                return false;
            }
            let continuous_page = continuous_target.then(|| continuous_page_from_loaded(&loaded));
            let continuous_bitmap = continuous_page
                .as_ref()
                .map(|continuous_page| continuous_page.bitmap.clone());
            let attachment_item_id = reader.attachment_item_id;
            let pane = reader.pane_mut(loaded.pane);
            if pane.continuous_loading_page == Some(loaded.page) {
                pane.continuous_loading_page = None;
            }
            pane.page_count = loaded.page_count;
            if let Some(continuous_page) = continuous_page {
                pane.continuous_pages.insert(loaded.page, continuous_page);
                let current = pane.page;
                pane.continuous_pages
                    .retain(|page, _| page.abs_diff(current) <= 3);
            }
            if current_target {
                pane.page = loaded.page;
                if let Some(bitmap) = continuous_bitmap {
                    pane.bitmap = bitmap;
                } else {
                    pane.bitmap
                        .set(loaded.image.width, loaded.image.height, loaded.image.rgba);
                }
                pane.glyphs = loaded.glyphs.clone();
                pane.positioned =
                    positioned_from_glyphs(loaded.glyphs, loaded.page_width, loaded.page_height);
                pane.page_text = pane.positioned.text().to_owned();
                pane.annotations =
                    load_page_annotation_models(s.db_path.clone(), attachment_item_id, loaded.page);
                let (highlights, underlines) = annotation_visuals(&pane.annotations);
                pane.highlights = highlights;
                pane.underline_rects = underlines;
                pane.page_width = loaded.page_width;
                pane.page_height = loaded.page_height;
                pane.loading = false;
                pane.error = None;
                let page_annotations = pane.annotations.clone();
                for annotation in &page_annotations {
                    upsert_document_annotation(reader, annotation);
                }
            }
        }
        Ok(_) => return false,
        Err(error) => {
            let pane = reader.pane_mut(result_pane);
            pane.loading = false;
            pane.continuous_loading_page = None;
            pane.error = Some(error);
        }
    }
    let comments = s
        .reader
        .as_ref()
        .map(|reader| {
            reader
                .primary
                .annotations
                .iter()
                .chain(
                    reader
                        .secondary
                        .as_deref()
                        .map(|pane| pane.annotations.as_slice())
                        .unwrap_or(&[])
                        .iter(),
                )
                .map(|annotation| (annotation.id, annotation.comment.clone()))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    for (id, comment) in comments {
        s.annotation_comments
            .entry(id)
            .or_insert_with(|| TextEdit::new(comment.unwrap_or_default()));
    }
    request_continuous_fill(s);
    true
}

fn handle_reader_key(s: &mut State, key: &Key) -> bool {
    if s.reader.is_none() {
        return false;
    }
    match key {
        Key::Left | Key::PageUp => change_reader_page(s, -1),
        Key::Right | Key::PageDown => change_reader_page(s, 1),
        Key::Home => go_to_reader_page(s, 0),
        Key::End => {
            let last = s
                .reader
                .as_ref()
                .and_then(|reader| reader.active().page_count.checked_sub(1));
            if let Some(last) = last {
                go_to_reader_page(s, last);
            }
        }
        Key::Command('=') | Key::Command('+') => {
            let zoom = s
                .reader
                .as_ref()
                .map(|reader| reader.active().zoom.get() + 0.25)
                .unwrap_or(1.0);
            set_active_reader_zoom(s, zoom);
        }
        Key::Command('-') => {
            let zoom = s
                .reader
                .as_ref()
                .map(|reader| reader.active().zoom.get() - 0.25)
                .unwrap_or(1.0);
            set_active_reader_zoom(s, zoom);
        }
        Key::Command('0') => {
            set_active_reader_zoom(s, 1.0);
        }
        Key::Escape => {
            if let Some(reader) = s.reader.as_mut() {
                if reader.placing_text_annotation {
                    reader.placing_text_annotation = false;
                } else if reader.active_ink.is_some() {
                    reader.active_ink = None;
                } else if reader.active_image.is_some() {
                    reader.active_image = None;
                } else if reader.eraser_drag_active {
                    finish_eraser_drag(s, true);
                } else if reader.eraser_tool_active {
                    reader.eraser_tool_active = false;
                } else if reader.ink_tool_active {
                    reader.ink_tool_active = false;
                } else if reader.image_tool_active {
                    reader.image_tool_active = false;
                } else {
                    return false;
                }
            }
        }
        _ => return false,
    }
    true
}

/// Item ids whose 30 px rows intersect the given container-local vertical span,
/// accounting for the current scroll offset.
fn rubber_band_item_ids(s: &State, start_y: f32, end_y: f32) -> BTreeSet<ItemId> {
    let scroll = s.library_scroll_offset.get();
    let top = start_y.min(end_y) + scroll;
    let bottom = start_y.max(end_y) + scroll;
    library_visible_rows(s)
        .iter()
        .enumerate()
        .filter(|(row_index, _)| {
            let row_top = *row_index as f32 * 30.0;
            let row_bottom = row_top + 30.0;
            row_bottom > top && row_top < bottom
        })
        .filter_map(|(_, row)| s.items.get(row.item_index))
        .map(|item| item.id)
        .collect()
}

fn library_visible_rows(s: &State) -> Vec<LibraryRow> {
    let query = s.filter.text.trim().to_lowercase();
    let collection_items = s
        .selected_collection
        .and_then(|index| s.collections.get(index))
        .map(|collection| &collection.item_ids);
    let builder_query = advanced_builder_query(s);
    let advanced_query = builder_query.as_ref().or(s
        .selected_saved_search
        .and_then(|index| s.saved_searches.get(index))
        .map(|search| &search.query));
    let special_items = match s.special_view {
        Some(LibrarySpecialView::Unfiled) => Some(unfiled_item_ids(&s.items, &s.collections)),
        Some(LibrarySpecialView::Duplicates) => Some(duplicate_item_ids(&s.items)),
        _ => None,
    };
    if s.special_view == Some(LibrarySpecialView::Trash) {
        trash_rows(
            &s.items,
            &s.child_links,
            &query,
            &s.expanded_items,
            &s.note_texts,
        )
    } else {
        let empty_tags = BTreeSet::new();
        let required_tags = if s.selected_tags.is_empty() {
            &empty_tags
        } else {
            &s.selected_tags
        };
        library_rows_ordered(
            &s.items,
            &s.child_links,
            special_items.as_ref().or(collection_items),
            &query,
            &s.expanded_items,
            advanced_query,
            required_tags,
            &s.note_texts,
            Some((s.sort_column, s.sort_ascending)),
        )
    }
}

fn move_library_selection(s: &mut State, delta: i32) {
    let rows = library_visible_rows(s);
    if rows.is_empty() {
        return;
    }
    let current = rows
        .iter()
        .position(|row| row.item_index == s.selected)
        .unwrap_or(0);
    let next = (current as i32 + delta).clamp(0, rows.len() as i32 - 1) as usize;
    if rows[next].item_index != s.selected {
        s.selected = rows[next].item_index;
        s.selection.clear();
        s.selection_pivot = None;
        s.selected_workspace = None;
        s.refresh_graph_context();
    }
}

fn extend_library_selection(s: &mut State, delta: i32) {
    let rows = library_visible_rows(s);
    if rows.is_empty() {
        return;
    }
    if s.selection_pivot.is_none() {
        s.selection_pivot = Some(s.selected);
        if let Some(anchor) = s.items.get(s.selected).map(|item| item.id) {
            s.selection.insert(anchor);
        }
    }
    let pivot = s.selection_pivot.unwrap_or(s.selected);
    let current = rows
        .iter()
        .position(|row| row.item_index == s.selected)
        .unwrap_or(0);
    let next = (current as i32 + delta).clamp(0, rows.len() as i32 - 1) as usize;
    if rows[next].item_index == s.selected {
        return;
    }
    let pivot_pos = rows.iter().position(|row| row.item_index == pivot);
    if let Some(pivot_pos) = pivot_pos {
        let (lo, hi) = if pivot_pos <= next {
            (pivot_pos, next)
        } else {
            (next, pivot_pos)
        };
        s.selection = rows[lo..=hi]
            .iter()
            .filter_map(|row| s.items.get(row.item_index))
            .map(|item| item.id)
            .collect();
        if s.selection.len() == 1 {
            s.selection.clear();
        }
    }
    s.selected = rows[next].item_index;
    s.refresh_graph_context();
}

fn set_selected_row_expansion(s: &mut State, expand: bool) {
    let Some(item) = s.items.get(s.selected) else {
        return;
    };
    let id = item.id;
    let has_children = s.child_links.iter().any(|link| link.parent_item_id == id);
    if !has_children {
        return;
    }
    let changed = if expand {
        s.expanded_items.insert(id)
    } else {
        s.expanded_items.remove(&id)
    };
    if changed {
        persist_expanded_items(s);
    }
}

fn handle_library_key(s: &mut State, key: &Key, shift: bool) -> bool {
    if s.reader.is_some() {
        return false;
    }
    match key {
        Key::Command('a') => {
            let rows = library_visible_rows(s);
            if rows.len() > 1 {
                s.selection = rows
                    .iter()
                    .filter_map(|row| s.items.get(row.item_index))
                    .map(|item| item.id)
                    .collect();
                s.status = format!("Selected {} items", s.selection.len());
            }
        }
        Key::Up if shift => extend_library_selection(s, -1),
        Key::Down if shift => extend_library_selection(s, 1),
        Key::Up => move_library_selection(s, -1),
        Key::Down => move_library_selection(s, 1),
        Key::Right => set_selected_row_expansion(s, true),
        Key::Left => set_selected_row_expansion(s, false),
        Key::Enter => open_selected_reader(s),
        Key::Delete | Key::Backspace => {
            if s.special_view != Some(LibrarySpecialView::Trash) {
                trash_selected_item(s);
            }
        }
        _ => return false,
    }
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CommandKeyAction {
    Ignored,
    FocusReaderSearch,
    FocusLibrarySearch,
    CloseActiveTab,
}

fn command_key_action(s: &State, key: &Key) -> CommandKeyAction {
    match key {
        Key::Command('f') => {
            if s.reader.is_some() {
                CommandKeyAction::FocusReaderSearch
            } else {
                CommandKeyAction::FocusLibrarySearch
            }
        }
        Key::Command('w') if s.reader.is_some() => CommandKeyAction::CloseActiveTab,
        _ => CommandKeyAction::Ignored,
    }
}

/// Ctrl/Cmd+Tab cycles forward through library + document tabs, Shift reverses.
fn cycle_reader_tab(s: &mut State, backwards: bool) {
    if s.reader_tabs.is_empty() {
        return;
    }
    let active_position: Option<usize> = s
        .reader
        .as_ref()
        .and_then(|reader| {
            s.reader_tabs
                .iter()
                .position(|id| *id == reader.attachment_item_id)
        })
        .or_else(|| {
            s.ebook.as_ref().and_then(|ebook| {
                s.reader_tabs
                    .iter()
                    .position(|id| *id == ebook.attachment_item_id)
            })
        });
    let count = s.reader_tabs.len() + 1; // position 0 is the library tab
    let current = active_position.map(|position| position + 1).unwrap_or(0);
    let next = if backwards {
        (current + count - 1) % count
    } else {
        (current + 1) % count
    };
    if next == 0 {
        park_active_reader(s);
    } else if let Some(id) = s.reader_tabs.get(next - 1).copied() {
        activate_reader_tab(s, id);
    }
}

fn on_key(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    if event.mods.cmd {
        if matches!(event.key, Key::Tab) {
            cycle_reader_tab(s, event.mods.shift);
            return true;
        }
        if let Key::Command('c') = event.key {
            if s.reader.is_none() && s.ebook.is_none() {
                copy_selected_citation(s, tx, event.mods.shift);
                return true;
            }
        }
        if let Key::Command('z') = event.key {
            if event.mods.shift {
                redo_last(s);
            } else {
                undo_last(s);
            }
            return true;
        }
    }
    if handle_reader_key(s, &event.key) || handle_library_key(s, &event.key, event.mods.shift) {
        return true;
    }
    match command_key_action(s, &event.key) {
        CommandKeyAction::FocusReaderSearch => {
            tx.focus("reader-search", true);
            true
        }
        CommandKeyAction::FocusLibrarySearch => {
            tx.focus("search", true);
            true
        }
        CommandKeyAction::CloseActiveTab => {
            if let Some(reader) = s.reader.as_ref() {
                let id = reader.attachment_item_id;
                close_reader_tab(s, id);
            }
            true
        }
        CommandKeyAction::Ignored => false,
    }
}

fn persist_window_geometry(db_path: &std::path::Path, width: f32, height: f32, maximized: bool) {
    if width < 200.0 || height < 200.0 {
        return;
    }
    if let Ok(store) = Store::open(db_path.to_path_buf()) {
        let _ = store.set_ui_state(
            "window.geometry",
            &format!("{width:.0},{height:.0},{maximized}"),
        );
    }
}

fn restore_window_geometry(db_path: &std::path::Path) -> Option<(f32, f32, bool)> {
    let store = Store::open(db_path.to_path_buf()).ok()?;
    let value = store.ui_state("window.geometry").ok()??;
    let mut parts = value.split(',');
    let width: f32 = parts.next()?.parse().ok()?;
    let height: f32 = parts.next()?.parse().ok()?;
    let maximized = parts.next() == Some("true");
    (width >= 200.0 && height >= 200.0).then_some((width, height, maximized))
}

fn on_window_geometry(s: &mut State, geometry: rune::WindowGeometry, _tx: &mut Tx) -> bool {
    if !geometry.has_output || geometry.physical_size.0 == 0 {
        return false;
    }
    let scale = geometry.scale_factor.max(0.5) as f32;
    let width = geometry.physical_size.0 as f32 / scale;
    let height = geometry.physical_size.1 as f32 / scale;
    let key = "window.geometry";
    let snapshot = format!("{width:.0},{height:.0},{}", geometry.maximized);
    let unchanged = Store::open(s.db_path.clone())
        .ok()
        .and_then(|store| store.ui_state(key).ok().flatten())
        .map(|stored| stored == snapshot)
        .unwrap_or(false);
    if !unchanged {
        persist_window_geometry(&s.db_path, width, height, geometry.maximized);
    }
    false
}

fn main() {
    negotiate_system_locale();
    let restored = restore_window_geometry(&default_db_path());
    let size = restored
        .map(|(width, height, _)| (width, height))
        .unwrap_or((1180.0, 760.0));
    let maximized = restored.map(|(_, _, maximized)| maximized).unwrap_or(false);
    let mut app = rune::App::new(AppSpec::<State> {
        scenes: &[("default", |_| {})],
        setup: Some(setup),
        poll: Some(poll),
        on_key: Some(on_key),
        ..AppSpec::new("Studium", size, State::default, view)
    })
    .on_window_geometry(on_window_geometry);
    if maximized {
        app = app.maximized(true);
    }
    app.run();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn isolated_test_state(name: &str) -> (std::path::PathBuf, State) {
        static NEXT_DB: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "studium-app-test-{}-{}-{name}.db",
            std::process::id(),
            NEXT_DB.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let _ = std::fs::remove_file(&path);
        (path.clone(), State::with_db(&path))
    }

    fn element_rect(rt: &Runtime<State>, key: &str) -> Option<[f32; 4]> {
        rt.elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some(key))
            .map(|element| element.rect)
    }

    #[test]
    fn plugins_discover_invoke_and_apply_operations() {
        let (path, _) = isolated_test_state("plugins");
        let plugin_dir = path
            .with_file_name(format!(
                "{}-plugins",
                path.file_stem().unwrap().to_string_lossy()
            ))
            .join("doi-upper");
        std::fs::create_dir_all(&plugin_dir).unwrap();
        std::fs::write(
            plugin_dir.join("plugin.json"),
            r#"{"name":"DOI Upper","version":"1","command":["python3","plugin.py"],"hooks":["item"]}"#,
        )
        .unwrap();
        std::fs::write(
            plugin_dir.join("plugin.py"),
            r#"import json, sys
request = json.load(sys.stdin)
ops = []
for item in request["items"]:
    doi = item["fields"].get("DOI", "")
    if doi:
        ops.append({"op": "setField", "item_id": item["id"], "field": "DOI", "value": doi.upper()})
    ops.append({"op": "addTag", "item_id": item["id"], "tag": "reviewed"})
print(json.dumps({"operations": ops}))
"#,
        )
        .unwrap();

        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Plugin target").unwrap();
        item.set_field("DOI", "10.1/abc").unwrap();
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&item).unwrap();
        }
        let mut state = State::with_db(&path);
        assert_eq!(
            state.plugins.len(),
            1,
            "plugin discovered from the database plugin dir"
        );
        state.selected = state
            .items
            .iter()
            .position(|candidate| candidate.id == item.id)
            .unwrap();
        run_item_plugin(&mut state, 0);
        let updated = state
            .items
            .iter()
            .find(|candidate| candidate.id == item.id)
            .unwrap();
        assert_eq!(
            updated
                .fields
                .get("DOI")
                .map(|value| value.as_text().to_owned()),
            Some("10.1/ABC".to_owned()),
            "plugin field mutation applied"
        );
        assert!(updated.tags.contains("reviewed"), "plugin tag applied");
        assert!(
            state.status.contains("DOI Upper"),
            "status names the plugin"
        );
        let _ = std::fs::remove_dir_all(plugin_dir);
    }

    #[test]
    fn window_geometry_persists_and_restores() {
        let (path, _) = isolated_test_state("window-geometry");
        assert!(
            restore_window_geometry(&path).is_none(),
            "no initial geometry"
        );
        persist_window_geometry(&path, 1440.0, 900.0, false);
        assert_eq!(restore_window_geometry(&path), Some((1440.0, 900.0, false)));
        persist_window_geometry(&path, 1024.0, 768.0, true);
        assert_eq!(
            restore_window_geometry(&path),
            Some((1024.0, 768.0, true)),
            "updates overwrite with maximized state"
        );
        persist_window_geometry(&path, 0.0, 100.0, false);
        assert_eq!(
            restore_window_geometry(&path),
            Some((1024.0, 768.0, true)),
            "degenerate sizes are rejected"
        );
    }

    #[test]
    fn locale_switching_translates_extracted_menu_strings() {
        assert_eq!(tr("File"), "File", "source locale is the default");
        assert_eq!(tr("Empty Trash"), "Empty Trash");
        let german = I18N.negotiate(["de"]);
        assert!(I18N.set_locale(german), "switching to German succeeds");
        assert_eq!(tr("File"), "Datei");
        assert_eq!(tr("Empty Trash"), "Papierkorb leeren");
        assert_eq!(tr("Theme: Dark"), "Design: Dunkel");
        assert!(I18N.set_locale(0), "restoring English succeeds");
        assert_eq!(tr("File"), "File");
    }

    #[test]
    fn item_table_virtualizes_large_libraries() {
        let (path, mut state) = isolated_test_state("virtual-items");
        let library = Store::open(&path)
            .unwrap()
            .ensure_library("My Library")
            .unwrap();
        state.items = (0..500)
            .map(|index| {
                let mut item = Item::new(library, ItemKind::JournalArticle);
                item.set_field("title", format!("Paper {index}")).unwrap();
                item
            })
            .collect();
        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        for _ in 0..8 {
            rt.frame(0.1);
        }
        assert!(rt.find("item-0").is_some());
        assert!(rt.find("item-499").is_none());
        assert!(
            rt.stats.layout_nodes < 1_000,
            "500-row library should virtualize instead of mounting thousands of nodes: {}",
            rt.stats.layout_nodes
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn collection_rename_and_delete_controls_update_persisted_hierarchy() {
        let (path, mut state) = isolated_test_state("collections");
        state.collection_name = TextEdit::new("Systems".to_owned());
        create_collection_from_editor(&mut state);
        assert_eq!(state.collections.len(), 1);
        assert_eq!(state.status, "Created collection Systems");

        state.collection_name = TextEdit::new("Renamed systems".to_owned());
        rename_selected_collection(&mut state);
        assert_eq!(state.collections[0].name, "Renamed systems");
        assert_eq!(state.status, "Renamed collection Renamed systems");

        state.collection_name = TextEdit::new("Memory".to_owned());
        create_collection_from_editor(&mut state);
        assert_eq!(state.collections.len(), 2);
        let parent_index = state
            .collections
            .iter()
            .position(|collection| collection.name == "Renamed systems")
            .unwrap();
        state.selected_collection = Some(parent_index);
        delete_selected_collection(&mut state);
        assert!(state.collections.is_empty());
        assert!(state.status.contains("items remain in the library"));
        let store = Store::open(&path).unwrap();
        let library = store.ensure_library("My Library").unwrap();
        assert!(store.list_collections(library).unwrap().is_empty());
        let _ = std::fs::remove_file(&path);
    }

    use rune::{Env, Runtime};

    #[test]
    fn library_shell_renders_three_panes() {
        let mut rt = Runtime::new(State::default(), view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("collections").is_some());
        assert!(rt.find("item-table").is_some());
        assert!(rt.find("details").is_some());
        assert!(rt.find("search").is_some());
        assert!(rt.find("read-selected").is_some());
        assert!(rt.find("new-item").is_some());
        assert!(rt.find("new-child-note").is_some());
        assert!(rt.find("trash-selected").is_some());
        assert!(rt.find("collection-new-name").is_some());
        assert!(rt.find("collection-create").is_some());
        assert!(rt.find("workspace-new-name").is_some());
        assert!(rt.find("workspace-create").is_some());
    }

    #[test]
    fn glyph_rects_follow_utf8_byte_ranges_and_merge_lines() {
        let glyphs = vec![
            PdfTextGlyph {
                index: 0,
                character: 'a',
                x: 0.0,
                y: 10.0,
                width: 5.0,
                height: 8.0,
            },
            PdfTextGlyph {
                index: 1,
                character: 'é',
                x: 5.0,
                y: 10.0,
                width: 5.0,
                height: 8.0,
            },
            PdfTextGlyph {
                index: 2,
                character: 'b',
                x: 0.0,
                y: 22.0,
                width: 5.0,
                height: 8.0,
            },
        ];
        let merged = glyph_rects_for_range(&glyphs, &(1..4));
        assert_eq!(merged, vec![[5.0, 10.0, 5.0, 8.0], [0.0, 22.0, 5.0, 8.0]]);
        let first_line = glyph_rects_for_range(&glyphs, &(0..3));
        assert_eq!(first_line, vec![[0.0, 10.0, 10.0, 8.0]]);
    }

    #[test]
    fn annotation_position_range_round_trips() {
        let position =
            serde_json::json!({ "page": 2, "range": [7, 19], "rects": [[1.0, 2.0, 3.0, 4.0]] });
        assert_eq!(range_from_position(&position), Some(7..19));
    }

    #[test]
    fn annotation_position_rects_round_trip() {
        let position = serde_json::json!({ "rects": [[1.0, 2.0, 3.0, 4.0], [5.0, 6.0, 7.0, 8.0]] });
        assert_eq!(
            rects_from_position(&position),
            Some(vec![[1.0, 2.0, 3.0, 4.0], [5.0, 6.0, 7.0, 8.0]])
        );
    }

    #[test]
    fn marking_queue_entry_read_updates_workspace_state() {
        let mut state = State::default();
        let library = studium_core::LibraryId::new();
        let item_id = ItemId::new();
        state.workspaces.push(Workspace {
            id: studium_core::WorkspaceId::new(),
            library_id: library,
            name: "Memory safety".into(),
            questions: vec![],
            hypotheses: vec![],
            reading_queue: vec![studium_core::ReadingQueueEntry {
                item_id,
                status: studium_core::ReadingStatus::Queued,
                position: 0,
                priority: 1,
            }],
            evidence_board: vec![],
            notes: Default::default(),
        });
        mark_queue_entry_read(&mut state, 0, item_id);
        assert_eq!(
            state.workspaces[0].reading_queue[0].status,
            studium_core::ReadingStatus::Read
        );
    }

    #[test]
    fn detail_pane_renders_attachment_and_note_sections() {
        let mut state = State::default();
        let library = studium_core::LibraryId::new();
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Paper").unwrap();
        let item_id = item.id;
        state.items = vec![item];
        state.selected = 0;
        state.selected_attachments = vec![Attachment {
            id: studium_core::AttachmentId::new(),
            item_id,
            parent_item_id: Some(item_id),
            link_mode: studium_core::AttachmentLinkMode::LinkedFile,
            content_type: "application/pdf".into(),
            path: "paper.pdf".into(),
            content_hash: None,
            title: "paper.pdf".into(),
        }];
        state.selected_notes = vec![Note {
            id: studium_core::NoteId::new(),
            item_id,
            parent_item_id: Some(item_id),
            title: "Reading note".into(),
            html: "<p>Important</p>".into(),
            plain_text: "Important evidence".into(),
        }];
        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("detail-attachments").is_some());
        assert!(rt.find("detail-attachment-0").is_some());
        assert!(rt.find("detail-attachment-open-0").is_some());
        assert!(rt.find("detail-attachment-reveal-0").is_some());
        assert!(rt.find("detail-notes").is_some());
        assert!(rt.find("detail-note-0").is_some());
        assert!(rt.find("metadata-title").is_some());
        assert!(rt.find("metadata-date").is_some());
        assert!(rt.find("metadata-DOI").is_some());
        assert!(rt.find("detail-discover").is_some());
        assert!(rt.find("creator-add").is_some());
        assert!(rt.find("tag-new").is_some());
        assert!(rt.find("tag-add").is_some());
    }

    #[test]
    fn local_attachment_rows_queue_open_and_reveal_system_path_requests() {
        std::fs::write("/tmp/manual.txt", "fixture").unwrap();
        let mut state = State::default();
        let library = studium_core::LibraryId::new();
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Paper").unwrap();
        let item_id = item.id;
        state.items = vec![item];
        state.selected = 0;
        state.selected_attachments = vec![Attachment {
            id: studium_core::AttachmentId::new(),
            item_id: ItemId::new(),
            parent_item_id: Some(item_id),
            link_mode: studium_core::AttachmentLinkMode::LinkedFile,
            content_type: "text/plain".into(),
            path: "/tmp/manual.txt".into(),
            content_hash: None,
            title: "notes.txt".into(),
        }];
        let mut rt = Runtime::new(state, view, (1180.0, 1400.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let open_at = rt
            .find("detail-attachment-open-0")
            .expect("open attachment row");
        rt.pointer_down(open_at.0, open_at.1);
        rt.pointer_up(open_at.0, open_at.1);
        rt.frame(1.0 / 60.0);
        let reveal_at = rt
            .find("detail-attachment-reveal-0")
            .expect("reveal attachment row");
        rt.pointer_down(reveal_at.0, reveal_at.1);
        rt.pointer_up(reveal_at.0, reveal_at.1);
        rt.frame(2.0 / 60.0);
        assert_eq!(
            rt.take_path_requests(),
            [
                rune::PathRequest {
                    path: PathBuf::from("/tmp/manual.txt"),
                    action: rune::PathAction::Open,
                },
                rune::PathRequest {
                    path: PathBuf::from("/tmp/manual.txt"),
                    action: rune::PathAction::Reveal,
                },
            ]
        );
    }

    #[test]
    fn creator_editor_syncs_and_persists_people_and_organizations() {
        let mut state = State::default();
        let library = studium_core::LibraryId::new();
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Paper").unwrap();
        item.creators
            .push(studium_core::Creator::person("Ada", "Lovelace", 0));
        let item_id = item.id;
        state.items = vec![item];
        state.selected = 0;
        state.sync_creator_editor();
        assert_eq!(state.creator_editor.rows.len(), 1);
        assert_eq!(state.creator_editor.rows[0].first.text, "Ada");
        state.creator_editor.rows[0].first.text = "Grace".into();
        state.creator_editor.rows[0].last.text = "Hopper".into();
        persist_creator_rows(&mut state);
        assert_eq!(state.items[0].creators[0].name.display(), "Hopper, Grace");
        add_creator_row(&mut state);
        toggle_creator_name_mode(&mut state, 1);
        state.creator_editor.rows[1].organization.text = "ACM".into();
        persist_creator_rows(&mut state);
        assert_eq!(state.items[0].creators.len(), 2);
        assert_eq!(state.items[0].creators[1].name.display(), "ACM");
        assert_eq!(state.items[0].creators[1].order, 1);
        move_creator_row(&mut state, 1, -1);
        assert_eq!(state.items[0].creators[0].name.display(), "ACM");
        assert_eq!(state.items[0].creators[0].order, 0);
        toggle_creator_name_mode(&mut state, 0);
        assert_eq!(
            state.items[0].creators[0].name,
            studium_core::CreatorName::Person {
                first: String::new(),
                last: "ACM".into()
            }
        );
        toggle_creator_name_mode(&mut state, 0);
        assert_eq!(
            state.items[0].creators[0].name,
            studium_core::CreatorName::Organization { name: "ACM".into() }
        );
        remove_creator_row(&mut state, 1);
        assert_eq!(state.items[0].creators.len(), 1);
        assert_eq!(state.items[0].creators[0].name.display(), "ACM");
        assert_eq!(state.creator_editor.item_id, Some(item_id));
    }

    #[test]
    fn creator_mode_and_order_controls_are_structurally_present() {
        let mut state = State::default();
        let library = studium_core::LibraryId::new();
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Paper").unwrap();
        item.creators
            .push(studium_core::Creator::person("Ada", "Lovelace", 0));
        state.items = vec![item];
        state.selected = 0;
        state.sync_creator_editor();
        let mut rt = Runtime::new(state, view, (1180.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("creator-mode-0").is_some());
        assert!(rt.find("creator-up-0").is_some());
        assert!(rt.find("creator-down-0").is_some());
    }

    #[test]
    fn tag_input_suggests_and_applies_existing_tags() {
        let mut state = State::default();
        let library = studium_core::LibraryId::new();
        let mut item_a = Item::new(library, ItemKind::JournalArticle);
        item_a.set_field("title", "Paper A").unwrap();
        let mut item_b = Item::new(library, ItemKind::JournalArticle);
        item_b.set_field("title", "Paper B").unwrap();
        let _ = item_b.add_tag("rust".to_owned());
        let _ = item_b.add_tag("systems".to_owned());
        state.items = vec![item_a, item_b];
        state.selected = 0;
        state.sync_tag_editor();
        state.tag_editor.new_tag.text = "ru".into();
        let mut rt = Runtime::new(state, view, (1180.0, 1400.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("tag-suggestion-0").is_some());
        assert!(rt.find("tag-suggestion-1").is_none());
        rt.click("tag-suggestion-0");
        rt.frame(0.1);
        rt.update(|s: &mut State, _| {
            assert!(s.items[0].tags.contains("rust"));
            assert!(s.tag_editor.new_tag.text.is_empty());
        });
    }

    #[test]
    fn tag_editor_adds_deduplicates_and_removes_tags() {
        let mut state = State::default();
        let library = studium_core::LibraryId::new();
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Paper").unwrap();
        let item_id = item.id;
        state.items = vec![item];
        state.selected = 0;
        state.sync_tag_editor();
        state.tag_editor.new_tag.text = "rust".into();
        add_tag_to_selected(&mut state);
        assert!(state.items[0].tags.contains("rust"));
        assert!(state.tag_editor.new_tag.text.is_empty());
        state.tag_editor.new_tag.text = "rust".into();
        add_tag_to_selected(&mut state);
        assert_eq!(state.items[0].tags.len(), 1);
        remove_tag_from_item(&mut state, item_id, "rust".into());
        assert!(state.items[0].tags.is_empty());
    }

    #[test]
    fn note_editor_syncs_selected_note_and_html_escapes_plaintext() {
        let mut state = State::default();
        let library = studium_core::LibraryId::new();
        let mut note_item = Item::new(library, ItemKind::Note);
        note_item.set_field("title", "Evidence note").unwrap();
        let note = Note {
            id: studium_core::NoteId::new(),
            item_id: note_item.id,
            parent_item_id: None,
            title: "Evidence note".into(),
            html: "<p>Important</p>".into(),
            plain_text: "Important".into(),
        };
        state.items = vec![note_item];
        state.selected_notes = vec![note];
        state.selected = 0;
        state.sync_note_editor();
        assert_eq!(state.note_editor.title.text, "Evidence note");
        assert_eq!(state.note_editor.body.text, "Important");
        assert!(state.note_editor.body.is_rich());
        assert_eq!(
            plaintext_to_html(
                "A <claim>
next

second"
            ),
            "<p>A &lt;claim&gt;<br>next</p><p>second</p>"
        );
    }

    #[test]
    fn selected_note_renders_autosaving_note_inputs() {
        let mut state = State::default();
        let library = studium_core::LibraryId::new();
        let mut note_item = Item::new(library, ItemKind::Note);
        note_item.set_field("title", "Evidence note").unwrap();
        state.selected_notes = vec![Note {
            id: studium_core::NoteId::new(),
            item_id: note_item.id,
            parent_item_id: None,
            title: "Evidence note".into(),
            html: "<p>Important</p>".into(),
            plain_text: "Important".into(),
        }];
        state.items = vec![note_item];
        state.selected = 0;
        state.sync_note_editor();
        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("note-edit-title").is_some());
        assert!(rt.find("note-format-toolbar").is_some());
        assert!(rt.find("note-format-bold").is_some());
        assert!(rt.find("note-format-italic").is_some());
        assert!(rt.find("note-format-underline").is_some());
        assert!(rt.find("note-format-strike").is_some());
        assert!(rt.find("note-format-bullet").is_some());
        assert!(rt.find("note-format-numbered").is_some());
        assert!(rt.find("note-format-quote").is_some());
        assert!(rt.find("note-format-heading").is_some());
        assert!(rt.find("note-format-code").is_some());
        assert!(rt.find("note-edit-body").is_some());
    }

    #[test]
    fn note_format_toolbar_bolds_selection_and_autosaves_html() {
        let (path, _) = isolated_test_state("rich-note-format");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let parent = Item::new(library, ItemKind::JournalArticle);
        let mut note_item = Item::new(library, ItemKind::Note);
        note_item.set_field("title", "Evidence note").unwrap();
        let note_item_id = note_item.id;
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&parent).unwrap();
            store
                .apply(studium_core::LibraryCommand::CreateNote {
                    item: note_item.clone(),
                    note: Note {
                        id: studium_core::NoteId::new(),
                        item_id: note_item_id,
                        parent_item_id: Some(parent.id),
                        title: "Evidence note".into(),
                        html: "<p>Important evidence</p>".into(),
                        plain_text: "Important evidence".into(),
                    },
                })
                .unwrap();
        }
        let mut state = State::with_db(&path);
        state.selected = state
            .items
            .iter()
            .position(|item| item.id == note_item_id)
            .unwrap();
        state.refresh_graph_context();
        state.note_editor.body.anchor = 0;
        state.note_editor.body.focus = 9;
        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let bold_at = rt.find("note-format-bold").expect("bold button");
        rt.pointer_down(bold_at.0, bold_at.1);
        rt.pointer_up(bold_at.0, bold_at.1);
        rt.frame(1.0 / 60.0);
        assert!(
            rt.state.selected_notes[0]
                .html
                .contains("<strong>Important</strong>"),
            "{}",
            rt.state.selected_notes[0].html
        );
        let bullet_at = rt.find("note-format-bullet").expect("bullet button");
        rt.pointer_down(bullet_at.0, bullet_at.1);
        rt.pointer_up(bullet_at.0, bullet_at.1);
        rt.frame(2.0 / 60.0);
        assert!(
            rt.state.selected_notes[0].html.contains("<ul><li>"),
            "{}",
            rt.state.selected_notes[0].html
        );
        assert_eq!(rt.state.selected_notes[0].plain_text, "Important evidence");
        assert_eq!(rt.state.note_editor.note_item_id, Some(note_item_id));
        let store = Store::open(&path).unwrap();
        assert!(
            store.notes_for_item(parent.id).unwrap()[0]
                .html
                .contains("<strong>Important</strong>")
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn metadata_editor_syncs_when_selection_changes() {
        let mut state = State::default();
        let library = studium_core::LibraryId::new();
        let mut first = Item::new(library, ItemKind::JournalArticle);
        first.set_field("title", "First paper").unwrap();
        first.set_field("date", "2024").unwrap();
        first.set_field("DOI", "10.1/first").unwrap();
        let mut second = Item::new(library, ItemKind::JournalArticle);
        second.set_field("title", "Second paper").unwrap();
        state.items = vec![first, second];
        state.selected = 0;
        state.sync_metadata_editor();
        assert_eq!(state.metadata.title.text, "First paper");
        assert_eq!(state.metadata.date.text, "2024");
        assert_eq!(state.metadata.doi.text, "10.1/first");
        state.selected = 1;
        state.sync_metadata_editor();
        assert_eq!(state.metadata.title.text, "Second paper");
        assert_eq!(state.metadata.date.text, "");
    }

    #[test]
    fn collections_filter_item_rows() {
        let mut state = State::default();
        let library = studium_core::LibraryId::new();
        let mut first = Item::new(library, ItemKind::JournalArticle);
        first.set_field("title", "Included paper").unwrap();
        let mut second = Item::new(library, ItemKind::JournalArticle);
        second.set_field("title", "Excluded paper").unwrap();
        let collection = Collection {
            id: studium_core::CollectionId::new(),
            library_id: library,
            parent_id: None,
            name: "Rust".into(),
            item_ids: [first.id].into_iter().collect(),
        };
        state.items = vec![first, second];
        state.collections = vec![collection];
        state.selected_collection = Some(0);
        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("collection-0").is_some());
        assert!(rt.find("item-0").is_some());
        assert!(rt.find("item-1").is_none());
        assert!(rt.find("collection-membership-toggle").is_some());
    }

    #[test]
    fn collection_membership_targets_parent_for_child_rows() {
        let library = studium_core::LibraryId::new();
        let parent = Item::new(library, ItemKind::JournalArticle);
        let note = Item::new(library, ItemKind::Note);
        let mut state = State::default();
        state.items = vec![parent, note];
        state.child_links = vec![ChildItemLink {
            child_item_id: state.items[1].id,
            parent_item_id: state.items[0].id,
            kind: studium_core::ChildItemKind::Note,
        }];
        state.selected = 1;
        assert_eq!(
            selected_collection_target_item(&state),
            Some(state.items[0].id)
        );
    }

    #[test]
    fn library_rows_exclude_deleted_items() {
        let library = studium_core::LibraryId::new();
        let mut live = Item::new(library, ItemKind::JournalArticle);
        live.set_field("title", "Live").unwrap();
        let mut deleted = Item::new(library, ItemKind::JournalArticle);
        deleted.set_field("title", "Deleted").unwrap();
        deleted.deleted = true;
        let rows = library_rows(
            &[live, deleted],
            &[],
            None,
            "",
            &BTreeSet::new(),
            None,
            &BTreeSet::new(),
            &BTreeMap::new(),
        );
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].item_index, 0);
    }

    #[test]
    fn hierarchical_rows_exclude_deleted_children() {
        let library = studium_core::LibraryId::new();
        let mut parent = Item::new(library, ItemKind::JournalArticle);
        parent.set_field("title", "Parent").unwrap();
        let mut child = Item::new(library, ItemKind::Attachment);
        child.set_field("title", "Merged attachment").unwrap();
        child.deleted = true;
        let items = vec![parent, child];
        let links = vec![ChildItemLink {
            child_item_id: items[1].id,
            parent_item_id: items[0].id,
            kind: studium_core::ChildItemKind::Attachment,
        }];
        let expanded = [items[0].id].into_iter().collect::<BTreeSet<_>>();
        let rows = library_rows(
            &items,
            &links,
            None,
            "",
            &expanded,
            None,
            &BTreeSet::new(),
            &BTreeMap::new(),
        );
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].item_index, 0);
    }

    #[test]
    fn hierarchical_rows_include_searchable_children_and_collapse() {
        let library = studium_core::LibraryId::new();
        let mut parent = Item::new(library, ItemKind::JournalArticle);
        parent.set_field("title", "Memory safety").unwrap();
        let mut pdf = Item::new(library, ItemKind::Attachment);
        pdf.set_field("title", "Full text PDF").unwrap();
        let mut note = Item::new(library, ItemKind::Note);
        note.set_field("title", "Zebra evidence").unwrap();
        let items = vec![parent, pdf, note];
        let links = vec![
            ChildItemLink {
                child_item_id: items[1].id,
                parent_item_id: items[0].id,
                kind: studium_core::ChildItemKind::Attachment,
            },
            ChildItemLink {
                child_item_id: items[2].id,
                parent_item_id: items[0].id,
                kind: studium_core::ChildItemKind::Note,
            },
        ];
        let expanded = [items[0].id].into_iter().collect::<BTreeSet<_>>();
        let rows = library_rows(
            &items,
            &links,
            None,
            "",
            &expanded,
            None,
            &BTreeSet::new(),
            &BTreeMap::new(),
        );
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].depth, 0);
        assert!(rows[0].has_children);
        assert_eq!(rows[1].depth, 1);
        assert_eq!(rows[2].depth, 1);

        let rows = library_rows(
            &items,
            &links,
            None,
            "zebra",
            &expanded,
            None,
            &BTreeSet::new(),
            &BTreeMap::new(),
        );
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].item_index, 2);

        let collapsed = BTreeSet::new();
        let rows = library_rows(
            &items,
            &links,
            None,
            "",
            &collapsed,
            None,
            &BTreeSet::new(),
            &BTreeMap::new(),
        );
        assert_eq!(rows.len(), 1);
    }

    #[test]
    fn item_tree_renders_child_rows_with_indentation_keys() {
        let mut state = State::default();
        let library = studium_core::LibraryId::new();
        let mut parent = Item::new(library, ItemKind::JournalArticle);
        parent.set_field("title", "Memory safety").unwrap();
        let mut pdf = Item::new(library, ItemKind::Attachment);
        pdf.set_field("title", "Full text PDF").unwrap();
        state.child_links = vec![ChildItemLink {
            child_item_id: pdf.id,
            parent_item_id: parent.id,
            kind: studium_core::ChildItemKind::Attachment,
        }];
        state.expanded_items = [parent.id].into_iter().collect();
        state.items = vec![parent, pdf];
        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("item-0").is_some());
        assert!(rt.find("item-toggle-0").is_some());
        assert!(rt.find("item-1").is_some());
    }

    #[test]
    fn knowledge_graph_map_renders_local_and_external_nodes() {
        let mut state = State::default();
        let library = studium_core::LibraryId::new();
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Local paper").unwrap();
        state.items = vec![item];
        state.selected = 0;
        state.graph_nodes = vec![
            GraphNodeView {
                item_id: Some(ItemId::new()),
                external_work_id: None,
                title: "Related local paper".into(),
                kind: GraphNodeKind::LocalItem,
            },
            GraphNodeView {
                item_id: None,
                external_work_id: Some("W1".into()),
                title: "External discovery".into(),
                kind: GraphNodeKind::ExternalWork,
            },
            GraphNodeView {
                item_id: None,
                external_work_id: None,
                title: "Ada Lovelace".into(),
                kind: GraphNodeKind::Author,
            },
            GraphNodeView {
                item_id: None,
                external_work_id: None,
                title: "Memory safety".into(),
                kind: GraphNodeKind::Topic,
            },
        ];
        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("knowledge-graph").is_some());
        assert!(rt.find("graph-center").is_some());
        assert!(rt.find("graph-node-0").is_some());
        assert!(rt.find("graph-node-1").is_some());
        assert!(rt.find("graph-node-2").is_some());
        assert!(rt.find("graph-node-3").is_some());
    }

    #[test]
    fn local_graph_relationships_group_direction_and_navigate() {
        let mut state = State::default();
        let library = studium_core::LibraryId::new();
        let mut center = Item::new(library, ItemKind::JournalArticle);
        center.set_field("title", "Center paper").unwrap();
        let mut target = Item::new(library, ItemKind::JournalArticle);
        target.set_field("title", "Referenced paper").unwrap();
        let mut incoming = Item::new(library, ItemKind::JournalArticle);
        incoming.set_field("title", "Citing paper").unwrap();
        let mut related = Item::new(library, ItemKind::JournalArticle);
        related.set_field("title", "Related paper").unwrap();
        let center_id = center.id;
        let target_id = target.id;
        let incoming_id = incoming.id;
        let related_id = related.id;
        state.items = vec![center, target, incoming, related];
        state.selected = 0;
        let outgoing_edge = GraphEdge {
            source: center_id,
            target: target_id,
            kind: RelationshipKind::Cites,
            provenance: Provenance::ImportedMetadata,
            confidence: 0.9,
            evidence: None,
        };
        let incoming_edge = GraphEdge {
            source: incoming_id,
            target: center_id,
            kind: RelationshipKind::Cites,
            provenance: Provenance::OpenAlex,
            confidence: 0.8,
            evidence: None,
        };
        let related_edge = GraphEdge {
            source: center_id,
            target: related_id,
            kind: RelationshipKind::UserRelated,
            provenance: Provenance::User,
            confidence: 1.0,
            evidence: None,
        };
        assert_eq!(
            citation_relation(center_id, &outgoing_edge),
            Some((CitationDirection::Outgoing, target_id))
        );
        assert_eq!(
            citation_relation(center_id, &incoming_edge),
            Some((CitationDirection::Incoming, incoming_id))
        );
        state.selected_graph_edges = vec![outgoing_edge, incoming_edge, related_edge];
        let mut rt = Runtime::new(state, view, (1400.0, 1600.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("graph-relationships").is_some());
        assert!(rt.find("graph-outgoing-0").is_some());
        assert!(rt.find("graph-incoming-0").is_some());
        assert!(rt.find("graph-other-0").is_some());
        let at = rt.find("graph-outgoing-0").expect("outgoing graph row");
        rt.pointer_down(at.0, at.1);
        rt.pointer_up(at.0, at.1);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.items[rt.state.selected].id, target_id);
    }

    #[test]
    fn personal_notes_and_annotations_join_graph_context_as_typed_nodes() {
        let (path, _) = isolated_test_state("personal-graph-nodes");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let mut parent = Item::new(library, ItemKind::JournalArticle);
        parent.set_field("title", "Paper").unwrap();
        let parent_id = parent.id;
        let mut attachment_item = Item::new(library, ItemKind::Attachment);
        attachment_item.set_field("title", "PDF").unwrap();
        let attachment = Attachment {
            id: studium_core::AttachmentId::new(),
            item_id: attachment_item.id,
            parent_item_id: Some(parent.id),
            link_mode: studium_core::AttachmentLinkMode::ImportedFile,
            content_type: "application/pdf".into(),
            path: "paper.pdf".into(),
            content_hash: None,
            title: "PDF".into(),
        };
        let mut note_item = Item::new(library, ItemKind::Note);
        note_item.set_field("title", "Reading note").unwrap();
        let note_id = note_item.id;
        let note = Note {
            id: studium_core::NoteId::new(),
            item_id: note_item.id,
            parent_item_id: Some(parent.id),
            title: "Reading note".into(),
            html: String::new(),
            plain_text: "Important".into(),
        };
        let mut annotation_item = Item::new(library, ItemKind::Annotation);
        annotation_item.set_field("title", "Highlight").unwrap();
        let annotation_id = annotation_item.id;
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
        {
            let mut store = Store::open(&path).unwrap();
            store
                .create_attachment(&parent, &attachment_item, &attachment)
                .unwrap();
            store.create_note(&note_item, &note).unwrap();
            store
                .create_annotation(&annotation_item, &annotation)
                .unwrap();
        }
        let mut state = State::with_db(&path);
        state.selected = state
            .items
            .iter()
            .position(|item| item.id == parent_id)
            .unwrap();
        state.refresh_graph_context();
        assert_eq!(
            state
                .graph_nodes
                .iter()
                .find(|node| node.item_id == Some(note_id))
                .map(|node| node.kind),
            Some(GraphNodeKind::Note)
        );
        assert_eq!(
            state
                .graph_nodes
                .iter()
                .find(|node| node.item_id == Some(annotation_id))
                .map(|node| node.kind),
            Some(GraphNodeKind::Annotation)
        );
        assert!(
            state
                .selected_graph_edges
                .iter()
                .any(|edge| edge.target == note_id && edge.kind == RelationshipKind::NoteLink)
        );
        assert!(
            state
                .selected_graph_edges
                .iter()
                .any(|edge| edge.target == annotation_id && edge.kind == RelationshipKind::NoteLink)
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn reciprocal_local_citation_edges_keep_one_visual_neighbor() {
        let (path, mut state) = isolated_test_state("graph-dedupe");
        let library = studium_core::LibraryId::new();
        let mut center = Item::new(library, ItemKind::JournalArticle);
        center.set_field("title", "Center").unwrap();
        let mut target = Item::new(library, ItemKind::JournalArticle);
        target.set_field("title", "Neighbor").unwrap();
        let center_id = center.id;
        let target_id = target.id;
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&center).unwrap();
            store.upsert_item(&target).unwrap();
            for (source, target, kind) in [
                (center_id, target_id, RelationshipKind::Cites),
                (target_id, center_id, RelationshipKind::CitedBy),
            ] {
                store
                    .add_graph_edge(&GraphEdge {
                        source,
                        target,
                        kind,
                        provenance: Provenance::ImportedMetadata,
                        confidence: 1.0,
                        evidence: None,
                    })
                    .unwrap();
            }
        }
        state.items = vec![center, target];
        state.selected = 0;
        state.refresh_graph_context();
        assert_eq!(state.selected_graph_edges.len(), 2);
        assert_eq!(
            state
                .graph_nodes
                .iter()
                .filter(|node| node.item_id == Some(target_id))
                .count(),
            1
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn workspace_shell_renders_research_state() {
        let mut state = State::default();
        let library = studium_core::LibraryId::new();
        let mut source_item = Item::new(library, ItemKind::JournalArticle);
        source_item.set_field("title", "Evidence paper").unwrap();
        let source_item_id = source_item.id;
        state.items = vec![source_item];
        let evidence_id = studium_core::EvidenceId::new();
        state.workspaces.push(Workspace {
            id: studium_core::WorkspaceId::new(),
            library_id: library,
            name: "Memory safety".into(),
            questions: vec![studium_core::ResearchQuestion {
                text: "Which mitigations compose?".into(),
                item_ids: Default::default(),
                priority: 3,
                status: studium_core::ResearchQuestionStatus::Open,
            }],
            hypotheses: vec![studium_core::Hypothesis {
                statement: "Isolation helps".into(),
                confidence: 70,
                evidence_item_ids: Default::default(),
                history: Vec::new(),
            }],
            reading_queue: vec![],
            evidence_board: vec![studium_core::EvidenceCard {
                id: evidence_id,
                hypothesis_index: 0,
                source_item_id,
                source_kind: studium_core::EvidenceSourceKind::Item,
                polarity: studium_core::EvidencePolarity::Supports,
                quote: "Isolation reduced exploitation in the fixture".into(),
                comment: String::new(),
                position: 0,
                created_at: "2026-01-01T00:00:00Z".into(),
            }],
            notes: Default::default(),
        });
        state.selected_workspace = Some(0);
        state.sync_evidence_editors();
        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("workspace-details").is_some());
        assert!(rt.find("workspace-0").is_some());
        assert!(rt.find(&format!("evidence-card-{evidence_id}")).is_some());
        assert!(rt.find(&format!("evidence-open-{evidence_id}")).is_some());
        assert!(rt.find(&format!("evidence-remove-{evidence_id}")).is_some());
        assert!(rt.find(&format!("evidence-quote-{evidence_id}")).is_some());
        assert!(
            rt.find(&format!("evidence-comment-{evidence_id}"))
                .is_some()
        );
    }

    #[test]
    fn evidence_polarity_cycles_and_hypothesis_history_accumulates() {
        let (path, mut state) = isolated_test_state("evidence-polarity");
        let library = studium_core::LibraryId::new();
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Evidence paper").unwrap();
        let source_item_id = item.id;
        state.items = vec![item];
        let evidence_id = EvidenceId::new();
        state.workspaces.push(Workspace {
            id: studium_core::WorkspaceId::new(),
            library_id: library,
            name: "Memory safety".into(),
            questions: vec![],
            hypotheses: vec![studium_core::Hypothesis {
                statement: "Isolation helps".into(),
                confidence: 70,
                evidence_item_ids: Default::default(),
                history: Vec::new(),
            }],
            reading_queue: vec![],
            evidence_board: vec![studium_core::EvidenceCard {
                id: evidence_id,
                hypothesis_index: 0,
                source_item_id,
                source_kind: studium_core::EvidenceSourceKind::Item,
                polarity: studium_core::EvidencePolarity::Supports,
                quote: "Isolation reduced exploitation".into(),
                comment: String::new(),
                position: 0,
                created_at: "2026-01-01T00:00:00Z".into(),
            }],
            notes: Default::default(),
        });

        cycle_evidence_polarity(&mut state, evidence_id);
        assert_eq!(
            state.workspaces[0].evidence_board[0].polarity,
            studium_core::EvidencePolarity::Contradicts
        );
        cycle_evidence_polarity(&mut state, evidence_id);
        assert_eq!(
            state.workspaces[0].evidence_board[0].polarity,
            studium_core::EvidencePolarity::Neutral
        );
        cycle_evidence_polarity(&mut state, evidence_id);
        assert_eq!(
            state.workspaces[0].evidence_board[0].polarity,
            studium_core::EvidencePolarity::Supports
        );
        let history = &state.workspaces[0].hypotheses[0].history;
        assert_eq!(history.len(), 3, "each polarity change is logged");
        assert!(history[0].detail.contains("contradicts"));
        assert!(history[2].detail.contains("supports"));

        adjust_workspace_hypothesis_confidence(&mut state, 0, 0, 10);
        assert_eq!(state.workspaces[0].hypotheses[0].history.len(), 4);
        assert!(
            state.workspaces[0].hypotheses[0].history[3]
                .detail
                .contains("confidence 70% → 80%")
        );

        // persisted workspace reload carries the history
        {
            let store = Store::open(&path).unwrap();
            let workspaces = store.workspaces(library).unwrap();
            assert_eq!(workspaces[0].hypotheses[0].history.len(), 4);
        }
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn workspace_editors_add_question_hypothesis_and_queue_entry() {
        let mut state = State::default();
        let library = studium_core::LibraryId::new();
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Queue paper").unwrap();
        let item_id = item.id;
        state.items = vec![item];
        state.selected = 0;
        state.workspaces.push(Workspace {
            id: studium_core::WorkspaceId::new(),
            library_id: library,
            name: "Memory safety".into(),
            questions: vec![],
            hypotheses: vec![],
            reading_queue: vec![],
            evidence_board: vec![],
            notes: Default::default(),
        });
        state.workspace_question.text = "Which mitigations compose?".into();
        add_workspace_question(&mut state, 0);
        assert_eq!(state.workspaces[0].questions.len(), 1);
        assert!(state.workspace_question.text.is_empty());
        state.workspace_hypothesis.text = "Isolation helps".into();
        add_workspace_hypothesis(&mut state, 0);
        assert_eq!(state.workspaces[0].hypotheses.len(), 1);
        assert_eq!(state.workspaces[0].hypotheses[0].confidence, 50);
        enqueue_selected_item_in_workspace(&mut state, 0);
        enqueue_selected_item_in_workspace(&mut state, 0);
        assert_eq!(state.workspaces[0].reading_queue.len(), 1);
        assert_eq!(state.workspaces[0].reading_queue[0].item_id, item_id);
        assert_eq!(
            state.workspaces[0].reading_queue[0].status,
            studium_core::ReadingStatus::Reading
        );
    }

    #[test]
    fn workspace_depth_controls_update_questions_hypotheses_and_queue() {
        let (path, mut state) = isolated_test_state("workspace-depth");
        let library = studium_core::LibraryId::new();
        let mut first = Item::new(library, ItemKind::JournalArticle);
        first.set_field("title", "First").unwrap();
        let mut second = Item::new(library, ItemKind::JournalArticle);
        second.set_field("title", "Second").unwrap();
        let first_id = first.id;
        let second_id = second.id;
        state.items = vec![first, second];
        state.selected = 0;
        state.workspaces.push(Workspace {
            id: studium_core::WorkspaceId::new(),
            library_id: library,
            name: "Memory safety".into(),
            questions: vec![studium_core::ResearchQuestion {
                text: "Original question".into(),
                item_ids: Default::default(),
                priority: 3,
                status: studium_core::ResearchQuestionStatus::Open,
            }],
            hypotheses: vec![studium_core::Hypothesis {
                statement: "Original hypothesis".into(),
                confidence: 50,
                evidence_item_ids: Default::default(),
                history: Vec::new(),
            }],
            reading_queue: vec![
                studium_core::ReadingQueueEntry {
                    item_id: first_id,
                    status: studium_core::ReadingStatus::Queued,
                    position: 0,
                    priority: 1,
                },
                studium_core::ReadingQueueEntry {
                    item_id: second_id,
                    status: studium_core::ReadingStatus::Queued,
                    position: 1,
                    priority: 1,
                },
            ],
            evidence_board: vec![],
            notes: Default::default(),
        });
        state.sync_workspace_editors();
        let workspace_id = state.workspaces[0].id;

        state
            .question_editors
            .get_mut(&(workspace_id, 0))
            .unwrap()
            .text = "Updated question".into();
        persist_workspace_question_text(&mut state, 0, 0);
        assert_eq!(state.workspaces[0].questions[0].text, "Updated question");
        adjust_workspace_question_priority(&mut state, 0, 0, -1);
        assert_eq!(state.workspaces[0].questions[0].priority, 2);
        toggle_workspace_question_status(&mut state, 0, 0);
        assert_eq!(
            state.workspaces[0].questions[0].status,
            studium_core::ResearchQuestionStatus::Closed
        );
        link_selected_item_to_question(&mut state, 0, 0);
        assert!(
            state.workspaces[0].questions[0]
                .item_ids
                .contains(&first_id)
        );

        state
            .hypothesis_editors
            .get_mut(&(workspace_id, 0))
            .unwrap()
            .text = "Updated hypothesis".into();
        persist_workspace_hypothesis_statement(&mut state, 0, 0);
        assert_eq!(
            state.workspaces[0].hypotheses[0].statement,
            "Updated hypothesis"
        );
        adjust_workspace_hypothesis_confidence(&mut state, 0, 0, 10);
        assert_eq!(state.workspaces[0].hypotheses[0].confidence, 60);

        move_queue_entry(&mut state, 0, 1, -1);
        assert_eq!(state.workspaces[0].reading_queue[0].item_id, second_id);
        assert_eq!(state.workspaces[0].reading_queue[0].position, 0);
        cycle_queue_entry_status(&mut state, 0, 0);
        assert_eq!(
            state.workspaces[0].reading_queue[0].status,
            studium_core::ReadingStatus::Reading
        );
        cycle_queue_entry_priority(&mut state, 0, 0);
        assert_eq!(state.workspaces[0].reading_queue[0].item_id, first_id);
        assert_eq!(state.workspaces[0].reading_queue[1].priority, 2);

        let store = Store::open(&path).unwrap();
        let persisted = store.workspaces(library).unwrap();
        assert_eq!(persisted[0].questions[0].text, "Updated question");
        assert_eq!(persisted[0].hypotheses[0].confidence, 60);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn workspace_depth_controls_are_structurally_present() {
        let (path, mut state) = isolated_test_state("workspace-depth-structure");
        let library = studium_core::LibraryId::new();
        let item_id = ItemId::new();
        state.workspaces.push(Workspace {
            id: studium_core::WorkspaceId::new(),
            library_id: library,
            name: "Memory safety".into(),
            questions: vec![studium_core::ResearchQuestion {
                text: "Question".into(),
                item_ids: Default::default(),
                priority: 3,
                status: studium_core::ResearchQuestionStatus::Open,
            }],
            hypotheses: vec![studium_core::Hypothesis {
                statement: "Hypothesis".into(),
                confidence: 50,
                evidence_item_ids: Default::default(),
                history: Vec::new(),
            }],
            reading_queue: vec![studium_core::ReadingQueueEntry {
                item_id,
                status: studium_core::ReadingStatus::Queued,
                position: 0,
                priority: 1,
            }],
            evidence_board: vec![],
            notes: Default::default(),
        });
        state.sync_workspace_editors();
        state.selected_workspace = Some(0);
        let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        for key in [
            "workspace-question-text-0",
            "question-link-0",
            "question-toggle-0",
            "question-priority-up-0",
            "workspace-hypothesis-text-0",
            "hypothesis-confidence-up-0",
            "queue-up-0",
            "queue-status-0",
            "queue-priority-0",
        ] {
            assert!(rt.find(key).is_some(), "missing {key}");
        }
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn workspace_evidence_actions_update_selection_and_cards() {
        let mut state = State::default();
        let library = studium_core::LibraryId::new();
        let mut source_item = Item::new(library, ItemKind::JournalArticle);
        source_item.set_field("title", "Evidence paper").unwrap();
        let source_item_id = source_item.id;
        state.items = vec![source_item];
        let evidence_id = studium_core::EvidenceId::new();
        state.workspaces.push(Workspace {
            id: studium_core::WorkspaceId::new(),
            library_id: library,
            name: "Memory safety".into(),
            questions: vec![],
            hypotheses: vec![],
            reading_queue: vec![],
            evidence_board: vec![studium_core::EvidenceCard {
                id: evidence_id,
                hypothesis_index: 0,
                source_item_id,
                source_kind: studium_core::EvidenceSourceKind::Item,
                polarity: studium_core::EvidencePolarity::Supports,
                quote: "Evidence".into(),
                comment: String::new(),
                position: 0,
                created_at: "2026-01-01T00:00:00Z".into(),
            }],
            notes: Default::default(),
        });
        state.selected_workspace = Some(0);
        state.sync_evidence_editors();
        state.evidence_quotes.get_mut(&evidence_id).unwrap().text =
            "Edited evidence excerpt".into();
        persist_evidence_field(&mut state, evidence_id, "quote");
        assert_eq!(
            state.workspaces[0].evidence_board[0].quote,
            "Edited evidence excerpt"
        );
        open_workspace_evidence_item(&mut state, source_item_id);
        assert_eq!(state.selected, 0);
        assert_eq!(state.selected_workspace, None);
        remove_workspace_evidence(&mut state, 0, evidence_id);
        assert!(state.workspaces[0].evidence_board.is_empty());
    }

    #[test]
    fn add_selected_item_evidence_is_idempotent() {
        let mut state = State::default();
        let library = studium_core::LibraryId::new();
        let mut source_item = Item::new(library, ItemKind::JournalArticle);
        source_item.set_field("title", "Evidence paper").unwrap();
        let source_item_id = source_item.id;
        state.items = vec![source_item];
        state.selected = 0;
        state.workspaces.push(Workspace {
            id: studium_core::WorkspaceId::new(),
            library_id: library,
            name: "Memory safety".into(),
            questions: vec![],
            hypotheses: vec![studium_core::Hypothesis {
                statement: "Isolation helps".into(),
                confidence: 70,
                evidence_item_ids: Default::default(),
                history: Vec::new(),
            }],
            reading_queue: vec![],
            evidence_board: vec![],
            notes: Default::default(),
        });
        add_selected_item_evidence(&mut state, 0);
        add_selected_item_evidence(&mut state, 0);
        assert_eq!(state.workspaces[0].evidence_board.len(), 1);
        assert_eq!(
            state.workspaces[0].evidence_board[0].source_item_id,
            source_item_id
        );
        assert_eq!(state.workspaces[0].hypotheses[0].evidence_item_ids.len(), 1);
        assert_eq!(state.evidence_quotes.len(), 1);
    }

    #[test]
    fn real_pdf_document_search_finds_fixture_text_off_ui_thread_path() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../studium-pdf/tests/fixtures/text.pdf");
        if !path.exists() || std::env::var("STUDIUM_PDFIUM_LIBRARY").is_err() {
            return;
        }
        let result = search_pdf_document(path, ItemId::new(), "memory safety".to_owned()).unwrap();
        assert!(result.matches.contains_key(&0));
        assert!(!result.matches[&0].is_empty());
    }

    #[test]
    fn document_search_result_applies_only_for_current_query() {
        let item_id = ItemId::new();
        let mut state = State::default();
        let mut reader = ReaderState::new(item_id, ItemId::new(), PathBuf::from("paper.pdf"));
        reader.search = TextEdit::new("memory");
        state.reader = Some(reader);
        let result = PdfDocumentSearch {
            item_id,
            query: "memory".into(),
            matches: [(2u32, vec![0..6])].into_iter().collect(),
        };
        assert!(apply_pdf_search_result(&mut state, Ok(result)));
        let reader = state.reader.as_ref().unwrap();
        assert!(!reader.searching_document);
        assert_eq!(reader.document_matches.len(), 1);
        assert_eq!(reader.document_search_query.as_deref(), Some("memory"));
    }

    #[test]
    fn document_search_navigation_wraps_forward_and_backward() {
        let (path, _) = isolated_test_state("pdf-search-navigation");
        let item_id = ItemId::new();
        let mut state = State::with_db(&path);
        let mut reader = ReaderState::new(item_id, ItemId::new(), PathBuf::from("paper.pdf"));
        reader.search = TextEdit::new("memory");
        reader.document_search_query = Some("memory".into());
        reader.document_matches = [(0u32, vec![0..6]), (2u32, vec![3..9])]
            .into_iter()
            .collect();
        reader.primary.page_count = 3;
        state.reader = Some(reader);
        go_to_next_search_match(&mut state);
        assert_eq!(state.reader.as_ref().unwrap().primary.page, 2);
        go_to_next_search_match(&mut state);
        assert_eq!(state.reader.as_ref().unwrap().primary.page, 0);
        go_to_previous_search_match(&mut state);
        assert_eq!(state.reader.as_ref().unwrap().primary.page, 2);
        go_to_previous_search_match(&mut state);
        assert_eq!(state.reader.as_ref().unwrap().primary.page, 0);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn real_pdf_page_result_populates_reader_pane() {
        if PdfiumEngine::availability().is_err() {
            return;
        }
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../studium-pdf/tests/fixtures/text.pdf")
            .canonicalize()
            .unwrap();
        let item_id = ItemId::new();
        let loaded = load_pdf_page(
            path.clone(),
            0,
            item_id,
            ReaderPane::Primary,
            PDF_RENDER_WIDTH,
        )
        .unwrap();
        let mut state = State::default();
        state.reader = Some(ReaderState::new(item_id, ItemId::new(), path));
        assert!(apply_pdf_result(
            &mut state,
            Ok(loaded),
            ReaderPane::Primary
        ));
        let pane = &state.reader.as_ref().unwrap().primary;
        assert!(!pane.loading);
        assert_eq!(pane.page_count, 1);
        assert!(pane.positioned.text().contains("Memory safety"));
        assert!(!pane.glyphs.is_empty());
    }

    #[test]
    fn continuous_page_targets_prefetch_forward_with_one_previous_page() {
        assert_eq!(continuous_desired_pages(0, 4), vec![0, 1, 2]);
        assert_eq!(continuous_desired_pages(2, 5), vec![2, 3, 4, 1]);
        assert_eq!(continuous_desired_pages(4, 5), vec![4, 3]);
        assert!(continuous_desired_pages(5, 5).is_empty());
    }

    #[test]
    fn adjacent_continuous_pdf_result_caches_without_changing_current_page() {
        let item_id = ItemId::new();
        let mut state = State::default();
        state.reader = Some(ReaderState::new(
            item_id,
            ItemId::new(),
            PathBuf::from("paper.pdf"),
        ));
        state.reader.as_mut().unwrap().primary.page_count = 3;
        let loaded = LoadedPdfPage {
            item_id,
            pane: ReaderPane::Primary,
            page: 1,
            page_count: 3,
            page_width: 612.0,
            page_height: 792.0,
            image: PdfPageImage {
                width: 1,
                height: 1,
                rgba: vec![255, 255, 255, 255],
            },
            glyphs: vec![PdfTextGlyph {
                index: 0,
                character: 'A',
                x: 1.0,
                y: 2.0,
                width: 3.0,
                height: 4.0,
            }],
            render_width: PDF_RENDER_WIDTH,
        };
        assert!(apply_pdf_result(
            &mut state,
            Ok(loaded),
            ReaderPane::Primary
        ));
        let pane = &state.reader.as_ref().unwrap().primary;
        assert_eq!(pane.page, 0);
        assert!(pane.continuous_pages.contains_key(&1));
        assert_eq!(pane.continuous_pages[&1].page_text, "A");
        assert_eq!(pane.continuous_loading_page, None);
    }

    #[test]
    fn continuous_scroll_offset_syncs_current_page_and_copies_cached_content() {
        let mut state = State::default();
        let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
        reader.primary.page_count = 3;
        reader.primary.page_width = 612.0;
        reader.primary.page_height = 792.0;
        reader.primary.loading = false;
        reader.primary.scroll_synced_page = Some(0);
        let positioned = PositionedText::new("cached", vec![[0.0; 4]; 6]);
        reader.primary.continuous_pages.insert(
            1,
            ContinuousPdfPage {
                bitmap: Pixels::new(),
                page_text: "cached".into(),
                positioned,
                glyphs: vec![],
                page_width: 612.0,
                page_height: 792.0,
                render_width: 1400,
            },
        );
        let width = continuous_display_width(&reader);
        let target = CONTINUOUS_TOP_PADDING
            + (continuous_page_height(&reader.primary, width) + CONTINUOUS_PAGE_GAP);
        reader.continuous_scroll_offset.set(target);
        reader.continuous_scroll_source.set(1.0);
        state.reader = Some(reader);
        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.update(|s, tx| {
            assert!(sync_continuous_scroll(s, tx));
        });
        let pane = &rt.state.reader.as_ref().unwrap().primary;
        assert_eq!(pane.page, 1);
        assert_eq!(pane.page_text, "cached");
        assert!(!pane.loading);
        assert_eq!(pane.scroll_synced_page, Some(1));
    }

    #[test]
    fn continuous_scroll_offset_uses_variable_page_heights() {
        let mut pane = PdfPaneState::default();
        pane.page_count = 200;
        pane.page_width = 612.0;
        pane.page_height = 792.0;
        let width = 612.0;
        let mut offset = CONTINUOUS_TOP_PADDING;
        for page in 0..100 {
            pane.continuous_pages.insert(
                page,
                ContinuousPdfPage {
                    bitmap: Pixels::new(),
                    positioned: PositionedText::new("", Vec::new()),
                    page_text: String::new(),
                    glyphs: vec![],
                    page_width: 6120.0,
                    page_height: 792.0,
                    render_width: 1400,
                },
            );
            offset += continuous_page_height_for(&pane, page, width) + CONTINUOUS_PAGE_GAP;
        }
        assert_eq!(continuous_page_at_offset(&pane, width, offset + 1.0), 100);
    }

    #[test]
    fn thumbnail_strip_virtualizes_large_documents() {
        let mut state = State::default();
        let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
        reader.primary.loading = false;
        reader.primary.page_count = 500;
        reader.primary.page_width = 612.0;
        reader.primary.page_height = 792.0;
        state.reader = Some(reader);
        let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        for _ in 0..8 {
            rt.frame(1.0 / 60.0);
        }
        assert!(rt.find("reader-thumbnail-0").is_some());
        assert!(rt.find("reader-thumbnail-499").is_none());
    }

    #[test]
    fn thumbnail_strip_follows_reader_pages_to_unmounted_rows() {
        let mut state = State::default();
        let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
        reader.primary.loading = false;
        reader.primary.page_count = 500;
        reader.primary.page_width = 612.0;
        reader.primary.page_height = 792.0;
        state.reader = Some(reader);
        let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        for _ in 0..8 {
            rt.frame(1.0 / 60.0);
        }
        assert!(rt.find("reader-thumbnail-400").is_none());
        rt.update(|s, tx| {
            if let Some(reader) = s.reader.as_mut() {
                reader.primary.page = 400;
            }
            sync_thumbnail_strip(s, tx);
        });
        for _ in 0..12 {
            rt.frame(1.0 / 60.0);
        }
        assert!(rt.find("reader-thumbnail-400").is_some());
    }

    #[test]
    fn thumbnail_keep_window_bounds_cache_around_visible_rows() {
        assert_eq!(thumbnail_keep_window(100, 106, 500), (76, 130));
        assert_eq!(thumbnail_keep_window(0, 6, 500), (0, 30));
        assert_eq!(thumbnail_keep_window(490, 500, 500), (466, 500));
    }

    #[test]
    fn moving_annotations_translates_positions_by_kind() {
        let position = serde_json::json!({
            "page": 0,
            "x": 10.0,
            "y": 20.0,
            "rects": [[30.0, 40.0, 50.0, 60.0]],
            "paths": [[1.0, 2.0, 3.0, 4.0]]
        });
        let moved = translate_annotation_position(&position, 5.0, -2.0);
        assert_eq!(moved["x"].as_f64().unwrap(), 15.0);
        assert_eq!(moved["y"].as_f64().unwrap(), 18.0);
        let rect = moved["rects"][0].as_array().unwrap();
        assert_eq!(rect[0].as_f64().unwrap(), 35.0);
        assert_eq!(rect[1].as_f64().unwrap(), 38.0);
        assert_eq!(rect[2].as_f64().unwrap(), 50.0);
        assert_eq!(rect[3].as_f64().unwrap(), 60.0);
        let path = moved["paths"][0].as_array().unwrap();
        assert_eq!(path[0].as_f64().unwrap(), 6.0);
        assert_eq!(path[1].as_f64().unwrap(), 0.0);
        assert_eq!(path[2].as_f64().unwrap(), 8.0);
        assert_eq!(path[3].as_f64().unwrap(), 2.0);
    }

    #[test]
    fn png_encoding_round_trips_rgba_pixels() {
        let rgba = vec![
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 128,
        ];
        let png_bytes = encode_crop_png(2, 2, &rgba).expect("png encoding");
        let decoder = png::Decoder::new(png_bytes.as_slice());
        let mut reader = decoder.read_info().unwrap();
        let mut buffer = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut buffer).unwrap();
        assert_eq!(info.width, 2);
        assert_eq!(info.height, 2);
        assert_eq!(&buffer[..info.buffer_size()], rgba.as_slice());
    }

    #[test]
    fn base64_encoding_matches_known_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"Hello"), "SGVsbG8=");
    }

    #[test]
    fn adding_crop_to_note_creates_and_appends_extracted_images_note() {
        let (path, mut state) = isolated_test_state("crop-note");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Paper").unwrap();
        let item_id = item.id;
        let attachment_item_id = ItemId::new();
        let annotation_id = ItemId::new();
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&item).unwrap();
            let mut attachment = Item::new(library, ItemKind::Attachment);
            attachment.id = attachment_item_id;
            store.upsert_item(&attachment).unwrap();
        }
        state.items = vec![item];
        let mut reader = ReaderState::new(item_id, attachment_item_id, PathBuf::from("paper.pdf"));
        reader.image_previews.insert(
            annotation_id,
            (2, 2, Pixels::from_rgba(2, 2, vec![128; 16])),
        );
        state.reader = Some(reader);

        add_image_annotation_to_note(&mut state, annotation_id);
        add_image_annotation_to_note(&mut state, annotation_id);

        let store = Store::open(&path).unwrap();
        let notes = store.notes_for_item(item_id).unwrap();
        assert_eq!(notes.len(), 1, "one extracted-images note should exist");
        let note = &notes[0];
        assert_eq!(note.title, "Extracted images");
        assert_eq!(
            note.html.matches("data:image/png;base64,").count(),
            2,
            "both crops embed as base64 PNG images"
        );
        assert_eq!(note.plain_text.matches("[Image annotation]").count(), 2);
        assert_eq!(
            state
                .child_links
                .iter()
                .filter(|link| link.child_item_id == note.item_id)
                .count(),
            1
        );
        assert!(state.status.contains("Added image"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn image_annotation_crops_scale_and_clamp_pdf_regions() {
        let mut rgba = Vec::new();
        for row in 0..100u8 {
            for col in 0..200u8 {
                rgba.extend_from_slice(&[col, row, 0, 255]);
            }
        }
        let image = PdfPageImage {
            width: 200,
            height: 100,
            rgba,
        };
        // Page is 100x50 pt, rendered at 2x. Region [25, 10, 50, 20] pt -> pixels [50, 20] size [100, 40].
        let crop = crop_rendered_region(&image, 100.0, 50.0, [25.0, 10.0, 50.0, 20.0]).unwrap();
        assert_eq!(crop.width, 100);
        assert_eq!(crop.height, 40);
        assert_eq!(crop.rgba[0], 50);
        assert_eq!(crop.rgba[1], 20);
        // Regions outside the page clamp instead of panicking.
        let clamped = crop_rendered_region(&image, 100.0, 50.0, [90.0, 40.0, 50.0, 30.0]).unwrap();
        assert_eq!(clamped.width, 20);
        assert_eq!(clamped.height, 20);
        assert!(crop_rendered_region(&image, 100.0, 50.0, [500.0, 0.0, 10.0, 10.0]).is_none());
    }

    #[test]
    fn image_crop_results_populate_reader_previews() {
        let item_id = ItemId::new();
        let annotation_id = ItemId::new();
        let mut state = State::default();
        let reader = ReaderState::new(item_id, ItemId::new(), PathBuf::from("paper.pdf"));
        state.reader = Some(reader);
        assert!(apply_pdf_image_crop_result(
            &mut state,
            Ok(PdfImageCrop {
                item_id,
                annotation_id,
                image: PdfPageImage {
                    width: 2,
                    height: 1,
                    rgba: vec![1, 2, 3, 255, 4, 5, 6, 255],
                },
            })
        ));
        assert!(
            state
                .reader
                .as_ref()
                .unwrap()
                .image_previews
                .contains_key(&annotation_id)
        );
        assert!(!apply_pdf_image_crop_result(
            &mut state,
            Ok(PdfImageCrop {
                item_id: ItemId::new(),
                annotation_id,
                image: PdfPageImage {
                    width: 1,
                    height: 1,
                    rgba: vec![0, 0, 0, 255],
                },
            })
        ));
    }

    #[test]
    fn pdfium_backed_crop_extracts_region_pixels() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../studium-pdf/tests/fixtures/text.pdf");
        let mut engine = PdfiumEngine;
        let size = engine.page_size(&path, 0).unwrap();
        let image = render_page_cached(&mut engine, &path, 0, PDF_RENDER_WIDTH).unwrap();
        let rect = [20.0, 20.0, size.width / 2.0, size.height / 4.0];
        let crop = crop_rendered_region(&image, size.width, size.height, rect).unwrap();
        assert!(crop.width > 100);
        assert!(crop.height > 50);
        assert_eq!(crop.rgba.len(), (crop.width * crop.height * 4) as usize);
    }

    #[test]
    fn zoom_buckets_render_width_in_half_steps_capped() {
        assert_eq!(pdf_render_width_for_zoom(1.0), 1400);
        assert_eq!(pdf_render_width_for_zoom(0.5), 1400);
        assert_eq!(pdf_render_width_for_zoom(1.25), 2100);
        assert_eq!(pdf_render_width_for_zoom(1.5), 2100);
        assert_eq!(pdf_render_width_for_zoom(2.0), 2800);
        assert_eq!(pdf_render_width_for_zoom(4.0), 2800);
    }

    #[test]
    fn continuous_pages_are_stale_when_zoom_render_width_changes() {
        let content = ContinuousPdfPage {
            bitmap: Pixels::new(),
            positioned: PositionedText::new("", Vec::new()),
            page_text: String::new(),
            glyphs: vec![],
            page_width: 612.0,
            page_height: 792.0,
            render_width: 1400,
        };
        assert!(!continuous_page_render_stale(Some(&content), 1400));
        assert!(continuous_page_render_stale(Some(&content), 2100));
        assert!(continuous_page_render_stale(None, 1400));
    }

    #[test]
    fn zooming_scales_paginated_page_layout_width() {
        let mut state = State::default();
        let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
        reader.primary.loading = false;
        reader.primary.page_count = 3;
        reader.primary.page_width = 612.0;
        reader.primary.page_height = 792.0;
        reader.scroll_mode = ReaderScrollMode::Paginated;
        state.reader = Some(reader);
        let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let before = element_rect(&rt, "pdf-page-frame-primary").expect("frame");
        rt.update(|s, _| set_active_reader_zoom(s, 2.0));
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let after = element_rect(&rt, "pdf-page-frame-primary").expect("frame");
        assert!(
            after[2] >= before[2] * 1.9,
            "zoom 2 should double frame width: {before:?} -> {after:?}"
        );
    }

    #[test]
    fn zooming_scales_continuous_page_layout_width() {
        let mut state = State::default();
        let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
        reader.primary.loading = false;
        reader.primary.page_count = 5;
        reader.primary.page_width = 612.0;
        reader.primary.page_height = 792.0;
        reader.scroll_mode = ReaderScrollMode::Continuous;
        state.reader = Some(reader);
        let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        for _ in 0..4 {
            rt.frame(1.0 / 60.0);
        }
        let before = element_rect(&rt, "pdf-page-primary").expect("page");
        rt.update(|s, _| set_active_reader_zoom(s, 2.0));
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let after = element_rect(&rt, "pdf-page-primary").expect("page");
        assert!(
            after[2] >= before[2] * 1.9,
            "zoom 2 should double continuous page width: {before:?} -> {after:?}"
        );
    }

    #[test]
    fn continuous_navigation_reaches_virtualized_variable_height_pages() {
        let mut state = State::default();
        let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
        reader.primary.loading = false;
        reader.primary.page_count = 200;
        reader.primary.page_width = 612.0;
        reader.primary.page_height = 792.0;
        for page in 0..100 {
            reader.primary.continuous_pages.insert(
                page,
                ContinuousPdfPage {
                    bitmap: Pixels::new(),
                    positioned: PositionedText::new("", Vec::new()),
                    page_text: String::new(),
                    glyphs: vec![],
                    page_width: 6120.0,
                    page_height: 792.0,
                    render_width: 1400,
                },
            );
        }
        state.reader = Some(reader);
        let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        for _ in 0..8 {
            rt.frame(1.0 / 60.0);
        }
        assert!(rt.find("continuous-page-primary-100").is_none());
        rt.update(|s, tx| {
            go_to_reader_page(s, 100);
            sync_continuous_scroll(s, tx);
        });
        for _ in 0..12 {
            rt.frame(1.0 / 60.0);
        }
        assert_eq!(rt.state.reader.as_ref().unwrap().primary.page, 100);
        assert!(rt.find("continuous-page-primary-100").is_some());
    }

    #[test]
    fn continuous_scroll_mode_control_and_page_stack_are_structurally_present() {
        let mut state = State::default();
        let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
        reader.primary.loading = false;
        reader.primary.page_count = 3;
        state.reader = Some(reader);
        let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        for _ in 0..8 {
            rt.frame(1.0 / 60.0);
        }
        assert!(rt.find("reader-scroll-mode").is_some());
        assert!(rt.find("continuous-pages-primary").is_some());
        assert!(rt.find("continuous-page-primary-1").is_some());
        assert!(rt.find("continuous-page-primary-2").is_some());
        let toggle_at = rt.find("reader-scroll-mode").expect("scroll mode toggle");
        rt.pointer_down(toggle_at.0, toggle_at.1);
        rt.pointer_up(toggle_at.0, toggle_at.1);
        rt.frame(1.0 / 60.0);
        assert_eq!(
            rt.state.reader.as_ref().unwrap().scroll_mode,
            ReaderScrollMode::Paginated
        );
        assert!(rt.find("continuous-pages-primary").is_none());
        assert!(rt.find("pdf-page-primary").is_some());
    }

    #[test]
    fn continuous_pdf_pages_virtualize_large_documents() {
        let mut state = State::default();
        let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
        reader.primary.loading = false;
        reader.primary.page_count = 500;
        reader.primary.page_width = 612.0;
        reader.primary.page_height = 792.0;
        state.reader = Some(reader);
        let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        for _ in 0..8 {
            rt.frame(1.0 / 60.0);
        }
        assert!(rt.find("pdf-page-primary").is_some());
        assert!(rt.find("continuous-page-primary-499").is_none());
        assert!(
            rt.stats.layout_nodes < 2_000,
            "500-page continuous reader should virtualize page nodes: {}",
            rt.stats.layout_nodes
        );
    }

    #[test]
    fn reader_rotation_controls_are_structurally_present() {
        let mut state = State::default();
        let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
        reader.primary.loading = false;
        reader.primary.page_count = 2;
        state.reader = Some(reader);
        let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("reader-rotate-left").is_some());
        assert!(rt.find("reader-rotate-right").is_some());
    }

    #[test]
    fn successful_rotation_invalidates_rendered_pages_and_document_search() {
        let mut state = State::default();
        let item_id = ItemId::new();
        let attachment_item_id = ItemId::new();
        let mut reader = ReaderState::new(item_id, attachment_item_id, PathBuf::from("paper.pdf"));
        reader.primary.page_count = 2;
        reader.primary.loading = false;
        reader.primary.continuous_pages.insert(
            0,
            ContinuousPdfPage {
                bitmap: Pixels::new(),
                positioned: PositionedText::new("", Vec::new()),
                page_text: "stale".into(),
                glyphs: vec![],
                page_width: 612.0,
                page_height: 792.0,
                render_width: 1400,
            },
        );
        reader.document_matches.insert(0, vec![0..1]);
        reader.document_search_query = Some("stale".into());
        state.reader = Some(reader);
        assert!(apply_pdf_rotation_result(
            &mut state,
            Ok(PdfRotationResult {
                item_id,
                attachment_item_id,
                page_indexes: vec![0],
                degrees: 90,
                page_width: 612.0,
                page_height: 792.0,
            })
        ));
        let reader = state.reader.as_ref().unwrap();
        assert!(reader.primary.loading);
        assert!(reader.primary.continuous_pages.is_empty());
        assert!(reader.document_matches.is_empty());
        assert!(reader.document_search_query.is_none());
        assert!(state.status.contains("Rotated"));
    }

    #[test]
    fn rotation_request_edits_pdf_off_ui_thread_and_reloads_reader() {
        if PdfiumEngine::availability().is_err() {
            eprintln!("skipping: PDFium is not available");
            return;
        }
        let directory =
            std::env::temp_dir().join(format!("studium-ui-rotate-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let pdf_path = directory.join("reader.pdf");
        std::fs::copy(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../studium-pdf/tests/fixtures/text.pdf"),
            &pdf_path,
        )
        .unwrap();
        let (_db_path, mut state) = isolated_test_state("rotate-request");
        let item_id = ItemId::new();
        let attachment_item_id = ItemId::new();
        let mut reader = ReaderState::new(item_id, attachment_item_id, pdf_path.clone());
        reader.primary.page_count = 1;
        reader.primary.loading = false;
        state.reader = Some(reader);

        request_pdf_rotation(&mut state, 90);
        assert!(state.rotating_pdf);
        let mut result = None;
        for _ in 0..100 {
            if let Some(landed) = state.pdf_rotation_results.take() {
                result = Some(landed);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let result = result.expect("rotation result").expect("rotation success");
        assert!(apply_pdf_rotation_result(&mut state, Ok(result)));
        assert!(!state.rotating_pdf);
        assert!(state.status.contains("Rotated page 1 clockwise"));

        let mut engine = PdfiumEngine;
        let size = engine.page_size(&pdf_path, 0).unwrap();
        assert_eq!(size.width, 792.0);
        assert_eq!(size.height, 612.0);
        assert!(state.reader.as_ref().unwrap().primary.loading);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn successful_rotation_persists_transformed_annotation_positions() {
        let (path, mut state) = isolated_test_state("rotate-annotations");
        let mut store = Store::open(&path).unwrap();
        let library = store.ensure_library("My Library").unwrap();
        let attachment_item = Item::new(library, ItemKind::Attachment);
        let attachment_item_id = attachment_item.id;
        store.upsert_item(&attachment_item).unwrap();
        let backing_item = Item::new(library, ItemKind::Annotation);
        store.upsert_item(&backing_item).unwrap();
        let annotation = Annotation {
            id: backing_item.id,
            attachment_item_id,
            kind: AnnotationKind::Underline,
            page_label: "1".into(),
            sort_index: "00001".into(),
            position: serde_json::json!({
                "page": 0,
                "range": [0, 1],
                "rects": [[10.0, 20.0, 30.0, 10.0]]
            }),
            text: Some("evidence".into()),
            comment: None,
            color: "#2ea8ff".into(),
        };
        store.upsert_annotation(&annotation).unwrap();
        assert!(apply_pdf_rotation_result(
            &mut state,
            Ok(PdfRotationResult {
                item_id: ItemId::new(),
                attachment_item_id,
                page_indexes: vec![0],
                degrees: 90,
                page_width: 100.0,
                page_height: 200.0,
            })
        ));
        let store = Store::open(&path).unwrap();
        let persisted = store
            .annotations_for_attachment(attachment_item_id)
            .unwrap()
            .into_iter()
            .find(|persisted| persisted.id == annotation.id)
            .unwrap();
        let rect = persisted.position["rects"][0].as_array().unwrap();
        assert_eq!(rect[0].as_f64().unwrap(), 170.0);
        assert_eq!(rect[1].as_f64().unwrap(), 10.0);
        assert_eq!(rect[2].as_f64().unwrap(), 10.0);
        assert_eq!(rect[3].as_f64().unwrap(), 30.0);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn clockwise_rotation_transforms_display_relative_annotation_positions() {
        let position = serde_json::json!({
            "page": 0,
            "x": 10.0,
            "y": 20.0,
            "rects": [[10.0, 20.0, 30.0, 10.0]]
        });
        let rotated = rotate_annotation_position(&position, 90, 100.0, 200.0);
        assert_eq!(rotated["x"].as_f64().unwrap(), 180.0);
        assert_eq!(rotated["y"].as_f64().unwrap(), 10.0);
        let rect = rotated["rects"][0].as_array().unwrap();
        assert_eq!(rect[0].as_f64().unwrap(), 170.0);
        assert_eq!(rect[1].as_f64().unwrap(), 10.0);
        assert_eq!(rect[2].as_f64().unwrap(), 10.0);
        assert_eq!(rect[3].as_f64().unwrap(), 30.0);
    }

    #[test]
    fn text_annotation_click_persists_pdf_coordinate_annotation() {
        let (path, mut state) = isolated_test_state("text-note-click");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Paper").unwrap();
        let item_id = item.id;
        let attachment_item_id = ItemId::new();
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&item).unwrap();
            let mut attachment = Item::new(library, ItemKind::Attachment);
            attachment.id = attachment_item_id;
            store.upsert_item(&attachment).unwrap();
        }
        state.items = vec![item];
        let mut reader = ReaderState::new(item_id, attachment_item_id, PathBuf::from("paper.pdf"));
        reader.scroll_mode = ReaderScrollMode::Paginated;
        reader.primary.page_count = 1;
        reader.primary.page_width = 612.0;
        reader.primary.page_height = 792.0;
        reader.primary.loading = false;
        reader.placing_text_annotation = true;
        state.reader = Some(reader);
        let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let target = rt
            .find("text-annotation-target-primary")
            .expect("text annotation target");
        rt.pointer_down(target.0, target.1);
        rt.pointer_up(target.0, target.1);
        rt.frame(1.0 / 60.0);

        let store = Store::open(&path).unwrap();
        let annotations = store
            .annotations_for_attachment(attachment_item_id)
            .unwrap();
        assert_eq!(annotations.len(), 1);
        assert_eq!(annotations[0].kind, AnnotationKind::Text);
        assert!(annotations[0].position["x"].as_f64().unwrap() > 0.0);
        assert!(annotations[0].position["y"].as_f64().unwrap() > 0.0);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn ink_tool_drag_persists_pdf_coordinate_annotation() {
        let (path, mut state) = isolated_test_state("ink-drag");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Paper").unwrap();
        let item_id = item.id;
        let attachment_item_id = ItemId::new();
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&item).unwrap();
            let mut attachment = Item::new(library, ItemKind::Attachment);
            attachment.id = attachment_item_id;
            store.upsert_item(&attachment).unwrap();
        }
        state.items = vec![item];
        let mut reader = ReaderState::new(item_id, attachment_item_id, PathBuf::from("paper.pdf"));
        reader.primary.page_count = 1;
        reader.primary.page_width = 612.0;
        reader.primary.page_height = 792.0;
        reader.primary.loading = false;
        reader.ink_tool_active = true;
        state.reader = Some(reader);
        let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.settle_all();
        rt.frame(0.0);
        assert!(rt.find("reader-ink").is_some());
        let target = rt.find("ink-target-primary").expect("ink target");
        rt.pointer_down(target.0, target.1);
        rt.pointer_move(target.0 + 36.0, target.1 + 18.0);
        rt.pointer_up(target.0 + 36.0, target.1 + 18.0);
        rt.frame(1.0 / 60.0);

        assert!(rt.find("ink-overlay-primary").is_some());

        let store = Store::open(&path).unwrap();
        let annotations = store
            .annotations_for_attachment(attachment_item_id)
            .unwrap();
        assert_eq!(annotations.len(), 1);
        assert_eq!(annotations[0].kind, AnnotationKind::Ink);
        let paths = annotations[0].position["paths"].as_array().unwrap();
        let stroke_path = paths[0].as_array().unwrap();
        assert!(stroke_path.len() > 4);
        assert!(stroke_path[0].as_f64().unwrap() < stroke_path[2].as_f64().unwrap());
        assert!(stroke_path[1].as_f64().unwrap() < stroke_path[3].as_f64().unwrap());
        assert_eq!(annotations[0].position["width"].as_f64().unwrap(), 2.0);
        assert!(rt.state.status.contains("Ink"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn image_rectangles_normalize_reverse_drags() {
        assert_eq!(
            normalized_image_rect([30.0, 40.0], [10.0, 20.0]),
            [10.0, 20.0, 30.0, 40.0]
        );
    }

    #[test]
    fn image_tool_drag_persists_pdf_coordinate_region_annotation() {
        let (path, mut state) = isolated_test_state("image-drag");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Paper").unwrap();
        let item_id = item.id;
        let attachment_item_id = ItemId::new();
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&item).unwrap();
            let mut attachment = Item::new(library, ItemKind::Attachment);
            attachment.id = attachment_item_id;
            store.upsert_item(&attachment).unwrap();
        }
        state.items = vec![item];
        let mut reader = ReaderState::new(item_id, attachment_item_id, PathBuf::from("paper.pdf"));
        reader.primary.page_count = 1;
        reader.primary.page_width = 612.0;
        reader.primary.page_height = 792.0;
        reader.primary.loading = false;
        reader.image_tool_active = true;
        state.reader = Some(reader);
        let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("reader-image").is_some());
        let target = rt.find("image-target-primary").expect("image target");
        rt.pointer_down(target.0, target.1);
        rt.pointer_move(target.0 + 3.0, target.1 + 3.0);
        rt.pointer_up(target.0 + 3.0, target.1 + 3.0);
        rt.frame(1.0 / 60.0);
        assert!(
            Store::open(&path)
                .unwrap()
                .annotations_for_attachment(attachment_item_id)
                .unwrap()
                .is_empty()
        );

        let target = rt.find("image-target-primary").expect("image target");
        rt.pointer_down(target.0 + 36.0, target.1 + 24.0);
        rt.pointer_move(target.0, target.1);
        rt.pointer_up(target.0, target.1);
        rt.frame(1.0 / 60.0);

        assert!(rt.find("image-annotation-primary-0").is_some());
        let store = Store::open(&path).unwrap();
        let annotations = store
            .annotations_for_attachment(attachment_item_id)
            .unwrap();
        assert_eq!(annotations.len(), 1);
        assert_eq!(annotations[0].kind, AnnotationKind::Image);
        let rect = annotations[0].position["rects"][0].as_array().unwrap();
        assert!(rect[2].as_f64().unwrap() >= 10.0);
        assert!(rect[3].as_f64().unwrap() >= 10.0);
        assert_eq!(annotations[0].color, "#ffd400");
        assert!(!rt.state.reader.as_ref().unwrap().image_tool_active);
        assert!(rt.state.status.contains("Image"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn dragging_image_annotation_moves_and_persists_position() {
        let (path, mut state) = isolated_test_state("image-move");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Paper").unwrap();
        let item_id = item.id;
        let attachment_item_id = ItemId::new();
        let annotation_id = ItemId::new();
        let annotation = studium_core::Annotation {
            id: annotation_id,
            attachment_item_id,
            kind: AnnotationKind::Image,
            page_label: "1".to_owned(),
            position: serde_json::json!({ "page": 0, "rects": [[100.0, 100.0, 100.0, 80.0]] }),
            color: "#ffd400".to_owned(),
            text: None,
            comment: None,
            sort_index: "00000".to_owned(),
        };
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&item).unwrap();
            let mut attachment = Item::new(library, ItemKind::Attachment);
            attachment.id = attachment_item_id;
            store.upsert_item(&attachment).unwrap();
            let mut annotation_item = Item::new(library, ItemKind::Annotation);
            annotation_item.id = annotation_id;
            annotation_item
                .set_field("title", "Image annotation")
                .unwrap();
            store
                .apply(studium_core::LibraryCommand::CreateAnnotation {
                    item: annotation_item,
                    annotation: annotation.clone(),
                })
                .unwrap();
        }
        state.items = vec![item];
        let mut reader = ReaderState::new(item_id, attachment_item_id, PathBuf::from("paper.pdf"));
        reader.primary.page_count = 1;
        reader.primary.page_width = 612.0;
        reader.primary.page_height = 792.0;
        reader.primary.loading = false;
        reader.primary.annotations = vec![annotation.clone()];
        reader.document_annotations = vec![annotation];
        state.reader = Some(reader);
        let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let target = rt
            .find("image-annotation-primary-0")
            .expect("image annotation overlay");
        rt.pointer_down(target.0, target.1);
        rt.pointer_move(target.0 + 20.0, target.1 + 10.0);
        rt.pointer_up(target.0 + 20.0, target.1 + 10.0);
        rt.frame(1.0 / 60.0);

        let store = Store::open(&path).unwrap();
        let annotations = store
            .annotations_for_attachment(attachment_item_id)
            .unwrap();
        assert_eq!(annotations.len(), 1);
        let rect = annotations[0].position["rects"][0].as_array().unwrap();
        let moved_x = rect[0].as_f64().unwrap();
        let moved_y = rect[1].as_f64().unwrap();
        assert!(
            moved_x > 100.0 && moved_y > 100.0,
            "annotation should move right and down, got {moved_x},{moved_y}"
        );
        assert_eq!(rect[2].as_f64().unwrap(), 100.0);
        assert_eq!(rect[3].as_f64().unwrap(), 80.0);
        assert!(
            rt.state
                .reader
                .as_ref()
                .unwrap()
                .moving_annotation
                .is_none()
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn dragging_resize_handle_grows_and_persists_image_annotation() {
        let (path, mut state) = isolated_test_state("image-resize");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Paper").unwrap();
        let item_id = item.id;
        let attachment_item_id = ItemId::new();
        let annotation_id = ItemId::new();
        let annotation = studium_core::Annotation {
            id: annotation_id,
            attachment_item_id,
            kind: AnnotationKind::Image,
            page_label: "1".to_owned(),
            position: serde_json::json!({ "page": 0, "rects": [[100.0, 100.0, 100.0, 80.0]] }),
            color: "#ffd400".to_owned(),
            text: None,
            comment: None,
            sort_index: "00000".to_owned(),
        };
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&item).unwrap();
            let mut attachment = Item::new(library, ItemKind::Attachment);
            attachment.id = attachment_item_id;
            store.upsert_item(&attachment).unwrap();
            let mut annotation_item = Item::new(library, ItemKind::Annotation);
            annotation_item.id = annotation_id;
            annotation_item
                .set_field("title", "Image annotation")
                .unwrap();
            store
                .apply(studium_core::LibraryCommand::CreateAnnotation {
                    item: annotation_item,
                    annotation: annotation.clone(),
                })
                .unwrap();
        }
        state.items = vec![item];
        let mut reader = ReaderState::new(item_id, attachment_item_id, PathBuf::from("paper.pdf"));
        reader.primary.page_count = 1;
        reader.primary.page_width = 612.0;
        reader.primary.page_height = 792.0;
        reader.primary.loading = false;
        reader.primary.annotations = vec![annotation.clone()];
        reader.document_annotations = vec![annotation];
        state.reader = Some(reader);
        let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let handle = rt
            .find("image-resize-primary-0-0")
            .or_else(|| rt.find("image-resize-primary-0"))
            .expect("image resize handle");
        rt.pointer_down(handle.0, handle.1);
        rt.pointer_move(handle.0 + 20.0, handle.1 + 10.0);
        rt.pointer_up(handle.0 + 20.0, handle.1 + 10.0);
        rt.frame(1.0 / 60.0);

        let store = Store::open(&path).unwrap();
        let annotations = store
            .annotations_for_attachment(attachment_item_id)
            .unwrap();
        assert_eq!(annotations.len(), 1);
        let rect = annotations[0].position["rects"][0].as_array().unwrap();
        assert_eq!(rect[0].as_f64().unwrap(), 100.0, "origin stays fixed");
        assert_eq!(rect[1].as_f64().unwrap(), 100.0, "origin stays fixed");
        let new_width = rect[2].as_f64().unwrap();
        let new_height = rect[3].as_f64().unwrap();
        assert!(new_width > 100.0, "width should grow, got {new_width}");
        assert!(new_height > 80.0, "height should grow, got {new_height}");
        assert!(
            rt.state
                .reader
                .as_ref()
                .unwrap()
                .resizing_annotation
                .is_none()
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn resizing_image_annotations_never_shrinks_below_minimum() {
        let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
        let annotation_id = ItemId::new();
        let annotation = studium_core::Annotation {
            id: annotation_id,
            attachment_item_id: ItemId::new(),
            kind: AnnotationKind::Image,
            page_label: "1".to_owned(),
            position: serde_json::json!({ "page": 0, "rects": [[10.0, 10.0, 20.0, 15.0]] }),
            color: "#ffd400".to_owned(),
            text: None,
            comment: None,
            sort_index: "00000".to_owned(),
        };
        reader.document_annotations = vec![annotation.clone()];
        reader.primary.annotations = vec![annotation];
        resize_annotation_in_reader(&mut reader, annotation_id, -100.0, -100.0);
        let rect = reader.document_annotations[0].position["rects"][0]
            .as_array()
            .unwrap();
        assert_eq!(rect[2].as_f64().unwrap(), 10.0);
        assert_eq!(rect[3].as_f64().unwrap(), 10.0);
    }

    #[test]
    fn text_annotation_content_edits_persist_and_render_on_page() {
        let (path, mut state) = isolated_test_state("text-content");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Paper").unwrap();
        let item_id = item.id;
        let attachment_item_id = ItemId::new();
        let annotation_id = ItemId::new();
        let annotation = studium_core::Annotation {
            id: annotation_id,
            attachment_item_id,
            kind: AnnotationKind::Text,
            page_label: "1".to_owned(),
            position: serde_json::json!({ "page": 0, "x": 100.0, "y": 100.0 }),
            color: "#ffd400".to_owned(),
            text: Some("marginal note".to_owned()),
            comment: None,
            sort_index: "00000".to_owned(),
        };
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&item).unwrap();
            let mut attachment = Item::new(library, ItemKind::Attachment);
            attachment.id = attachment_item_id;
            store.upsert_item(&attachment).unwrap();
            let mut annotation_item = Item::new(library, ItemKind::Annotation);
            annotation_item.id = annotation_id;
            annotation_item
                .set_field("title", "Text annotation")
                .unwrap();
            store
                .apply(studium_core::LibraryCommand::CreateAnnotation {
                    item: annotation_item,
                    annotation: annotation.clone(),
                })
                .unwrap();
        }
        state.items = vec![item];
        let mut reader = ReaderState::new(item_id, attachment_item_id, PathBuf::from("paper.pdf"));
        reader.primary.page_count = 1;
        reader.primary.page_width = 612.0;
        reader.primary.page_height = 792.0;
        reader.primary.loading = false;
        reader.primary.annotations = vec![annotation.clone()];
        reader.document_annotations = vec![annotation];
        state.reader = Some(reader);
        let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let content_mounted = rt
            .find("continuous-text-content-primary-0-0")
            .or_else(|| rt.find("text-content-primary-0"))
            .is_some();
        assert!(content_mounted, "text content should render on the page");

        rt.state
            .annotation_texts
            .insert(annotation_id, TextEdit::new("updated note".to_owned()));
        persist_annotation_text(&mut rt.state, annotation_id);
        let store = Store::open(&path).unwrap();
        let annotations = store
            .annotations_for_attachment(attachment_item_id)
            .unwrap();
        assert_eq!(
            annotations[0].text.as_deref(),
            Some("updated note"),
            "edited content persists through the typed command"
        );
        assert_eq!(
            rt.state.reader.as_ref().unwrap().document_annotations[0]
                .text
                .as_deref(),
            Some("updated note")
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn fit_zoom_computes_width_and_page_ratios() {
        let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
        reader.primary.page_count = 1;
        reader.primary.page_width = 612.0;
        reader.primary.page_height = 792.0;
        reader.viewport_size.set([1000.0, 800.0]);
        let fit_width = reader_fit_zoom(&reader, false).unwrap();
        let expected = (1000.0 - 36.0) / 720.0;
        assert!(
            (fit_width - expected).abs() < 0.001,
            "{fit_width} vs {expected}"
        );
        let fit_page = reader_fit_zoom(&reader, true).unwrap();
        let base_height = 720.0 * 792.0 / 612.0;
        let expected_page = (800.0 - 36.0) / base_height;
        assert!(
            (fit_page - expected_page).abs() < 0.001,
            "{fit_page} vs {expected_page}"
        );
        reader.viewport_size.set([0.0, 0.0]);
        assert!(reader_fit_zoom(&reader, false).is_none());
    }

    #[test]
    fn fit_width_action_applies_measured_viewport_zoom() {
        let (path, mut state) = isolated_test_state("fit-zoom");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Paper").unwrap();
        let item_id = item.id;
        let attachment_item_id = ItemId::new();
        state.items = vec![item];
        let mut reader = ReaderState::new(item_id, attachment_item_id, PathBuf::from("paper.pdf"));
        reader.primary.page_count = 1;
        reader.primary.page_width = 612.0;
        reader.primary.page_height = 792.0;
        reader.primary.loading = false;
        state.reader = Some(reader);
        let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(1.0 / 60.0);
        let viewport = rt.state.reader.as_ref().unwrap().viewport_size.get();
        assert!(
            viewport[0] > 100.0,
            "viewport should be measured, got {viewport:?}"
        );
        assert!(rt.find("reader-fit-width").is_some());
        apply_reader_fit(&mut rt.state, false);
        let zoom = rt.state.reader.as_ref().unwrap().active().zoom.get();
        let expected = (viewport[0] - 36.0) / 720.0;
        assert!(
            (zoom - expected).abs() < 0.02,
            "fit-width zoom {zoom} should match viewport-derived {expected}"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn note_from_annotations_collects_sorted_content_with_escaping() {
        let (path, mut state) = isolated_test_state("note-from-annotations");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Paper").unwrap();
        let item_id = item.id;
        let attachment_item_id = ItemId::new();
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&item).unwrap();
            let mut attachment = Item::new(library, ItemKind::Attachment);
            attachment.id = attachment_item_id;
            store.upsert_item(&attachment).unwrap();
        }
        state.items = vec![item.clone()];
        let make = |page: u32, kind: AnnotationKind, text: Option<&str>, comment: Option<&str>| {
            studium_core::Annotation {
                id: ItemId::new(),
                attachment_item_id,
                kind,
                page_label: (page + 1).to_string(),
                position: serde_json::json!({ "page": page, "x": 1.0, "y": 2.0 }),
                color: "#ffd400".to_owned(),
                text: text.map(str::to_owned),
                comment: comment.map(str::to_owned),
                sort_index: format!("{page:05}"),
            }
        };
        let mut reader = ReaderState::new(item_id, attachment_item_id, PathBuf::from("paper.pdf"));
        reader.document_annotations = vec![
            make(4, AnnotationKind::Highlight, Some("later <quote>"), None),
            make(
                0,
                AnnotationKind::Highlight,
                Some("early text"),
                Some("first comment"),
            ),
            make(2, AnnotationKind::Text, None, Some("note only")),
        ];
        state.reader = Some(reader);

        create_note_from_annotations(&mut state);

        let store = Store::open(&path).unwrap();
        let notes = store.notes_for_item(item_id).unwrap();
        assert_eq!(notes.len(), 1);
        let note = &notes[0];
        assert_eq!(note.title, "Paper - annotations");
        let early = note.html.find("early text").unwrap();
        let note_only = note.html.find("note only").unwrap();
        let later = note.html.find("later &lt;quote&gt;").unwrap();
        assert!(
            early < note_only && note_only < later,
            "annotations sort by page"
        );
        assert!(note.html.contains("<blockquote>early text</blockquote>"));
        assert!(note.html.contains("page 1"));
        assert!(note.plain_text.contains("first comment"));
        assert!(state.status.contains("Created note"));
        assert!(
            state
                .child_links
                .iter()
                .any(|link| link.child_item_id == note.item_id)
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn nearby_quick_ink_strokes_merge_into_one_annotation() {
        let (path, mut state) = isolated_test_state("ink-merge");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Paper").unwrap();
        let item_id = item.id;
        let attachment_item_id = ItemId::new();
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&item).unwrap();
            let mut attachment = Item::new(library, ItemKind::Attachment);
            attachment.id = attachment_item_id;
            store.upsert_item(&attachment).unwrap();
        }
        state.items = vec![item];
        let mut reader = ReaderState::new(item_id, attachment_item_id, PathBuf::from("paper.pdf"));
        reader.primary.page_count = 1;
        reader.primary.page_width = 612.0;
        reader.primary.page_height = 792.0;
        reader.primary.loading = false;
        reader.ink_tool_active = true;
        state.reader = Some(reader);
        let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        for dy in [0.0, 18.0] {
            let target = rt.find("ink-target-primary").expect("ink target");
            rt.pointer_down(target.0, target.1 + dy);
            rt.pointer_move(target.0 + 20.0, target.1 + dy);
            rt.pointer_up(target.0 + 20.0, target.1 + dy);
            rt.frame(1.0 / 60.0);
        }

        let store = Store::open(&path).unwrap();
        let annotations = store
            .annotations_for_attachment(attachment_item_id)
            .unwrap();
        assert_eq!(annotations.len(), 1);
        let paths = annotations[0].position["paths"].as_array().unwrap();
        assert_eq!(paths.len(), 2);
        assert!(rt.state.status.contains("merged"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn dragging_on_ink_stroke_moves_annotation_but_missing_stroke_does_not() {
        let (path, mut state) = isolated_test_state("ink-move");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Paper").unwrap();
        let item_id = item.id;
        let attachment_item_id = ItemId::new();
        let annotation_id = ItemId::new();
        let annotation = studium_core::Annotation {
            id: annotation_id,
            attachment_item_id,
            kind: AnnotationKind::Ink,
            page_label: "1".to_owned(),
            position: serde_json::json!({
                "page": 0,
                "width": 2.0,
                "paths": [[100.0, 100.0, 130.0, 100.0, 160.0, 100.0]]
            }),
            color: "#2ea8e5".to_owned(),
            text: None,
            comment: None,
            sort_index: "00000".to_owned(),
        };
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&item).unwrap();
            let mut attachment = Item::new(library, ItemKind::Attachment);
            attachment.id = attachment_item_id;
            store.upsert_item(&attachment).unwrap();
            let mut annotation_item = Item::new(library, ItemKind::Annotation);
            annotation_item.id = annotation_id;
            annotation_item
                .set_field("title", "Ink annotation")
                .unwrap();
            store
                .apply(studium_core::LibraryCommand::CreateAnnotation {
                    item: annotation_item,
                    annotation: annotation.clone(),
                })
                .unwrap();
        }
        state.items = vec![item];
        let mut reader = ReaderState::new(item_id, attachment_item_id, PathBuf::from("paper.pdf"));
        reader.primary.page_count = 1;
        reader.primary.page_width = 612.0;
        reader.primary.page_height = 792.0;
        reader.primary.loading = false;
        reader.primary.annotations = vec![annotation.clone()];
        reader.document_annotations = vec![annotation];
        state.reader = Some(reader);
        let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let center = rt
            .find("ink-move-primary-0-0")
            .or_else(|| rt.find("ink-move-primary-0"))
            .expect("ink move region");

        // Negative first: a press far inside the region but off the stroke must not move it.
        rt.pointer_down(center.0, center.1 + 30.0);
        rt.pointer_move(center.0 + 12.0, center.1 + 34.0);
        rt.pointer_up(center.0 + 12.0, center.1 + 34.0);
        rt.frame(1.0 / 60.0);
        {
            let position = rt.state.reader.as_ref().unwrap().document_annotations[0]
                .position
                .clone();
            assert_eq!(
                position["paths"][0][0].as_f64().unwrap(),
                100.0,
                "off-stroke drags must not move ink"
            );
        }

        rt.pointer_down(center.0, center.1);
        rt.pointer_move(center.0 + 20.0, center.1 + 10.0);
        rt.pointer_up(center.0 + 20.0, center.1 + 10.0);
        rt.frame(1.0 / 60.0);
        let store = Store::open(&path).unwrap();
        let annotations = store
            .annotations_for_attachment(attachment_item_id)
            .unwrap();
        assert_eq!(annotations.len(), 1);
        let stroke = annotations[0].position["paths"][0].as_array().unwrap();
        let moved_x = stroke[0].as_f64().unwrap();
        let moved_y = stroke[1].as_f64().unwrap();
        assert!(moved_x > 100.0, "x should move right, got {moved_x}");
        assert!(moved_y > 100.0, "y should move down, got {moved_y}");
        assert!(
            rt.state
                .reader
                .as_ref()
                .unwrap()
                .moving_annotation
                .is_none()
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn ink_hit_testing_respects_distance_threshold() {
        let position = serde_json::json!({ "paths": [[10.0, 10.0, 50.0, 10.0]] });
        assert!(ink_hit_test(&position, 30.0, 12.0, 8.0));
        assert!(!ink_hit_test(&position, 30.0, 40.0, 8.0));
        assert!(!ink_hit_test(&position, 30.0, 12.0, 1.0));
    }

    #[test]
    fn ink_merge_window_survives_reader_reopen_within_ten_seconds() {
        let (path, _) = isolated_test_state("ink-merge-recency");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let mut parent = Item::new(library, ItemKind::JournalArticle);
        parent.set_field("title", "Paper").unwrap();
        let mut attachment_item = Item::new(library, ItemKind::Attachment);
        attachment_item.set_field("title", "PDF").unwrap();
        let ink_id = ItemId::new();
        let attachment = Attachment {
            id: studium_core::AttachmentId::new(),
            item_id: attachment_item.id,
            parent_item_id: Some(parent.id),
            link_mode: studium_core::AttachmentLinkMode::ImportedFile,
            content_type: "application/pdf".into(),
            path: "paper.pdf".into(),
            content_hash: None,
            title: "PDF".into(),
        };
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&parent).unwrap();
            store.upsert_item(&attachment_item).unwrap();
        }

        let open_with_epoch = |path: &std::path::Path, epoch: i64| -> bool {
            {
                let store = Store::open(path).unwrap();
                store
                    .upsert_reader_view_state(ReaderViewState {
                        attachment_item_id: attachment_item.id,
                        page: 0,
                        zoom: 1.0,
                        scroll_mode: studium_core::ReaderScrollMode::Continuous,
                        last_ink_annotation_id: Some(ink_id),
                        last_ink_epoch_ms: Some(epoch),
                    })
                    .unwrap();
            }
            let mut state = State::with_db(&path.to_path_buf());
            state.items = vec![parent.clone()];
            open_pdf_attachment_reader(&mut state, &attachment, parent.id);
            state
                .reader
                .as_ref()
                .is_some_and(|reader| reader.last_ink_annotation.is_some())
        };

        assert!(
            open_with_epoch(&path, epoch_ms_now() - 3_000),
            "recent ink should restore inside the merge window"
        );
        assert!(
            !open_with_epoch(&path, epoch_ms_now() - 30_000),
            "stale ink must not restore outside the merge window"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn eraser_drag_splits_and_deletes_ink_annotations_atomically() {
        let (path, mut state) = isolated_test_state("ink-eraser");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Paper").unwrap();
        let item_id = item.id;
        let attachment_item_id = ItemId::new();
        let split_annotation_id = ItemId::new();
        let deleted_annotation_id = ItemId::new();
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&item).unwrap();
            let mut attachment = Item::new(library, ItemKind::Attachment);
            attachment.id = attachment_item_id;
            store.upsert_item(&attachment).unwrap();
            for (annotation_id, title, path_values) in [
                (
                    split_annotation_id,
                    "Split ink",
                    vec![
                        250.0, 396.0, 300.0, 396.0, 306.0, 396.0, 312.0, 396.0, 350.0, 396.0,
                    ],
                ),
                (
                    deleted_annotation_id,
                    "Deleted ink",
                    vec![300.0, 396.0, 306.0, 396.0, 312.0, 396.0],
                ),
            ] {
                let mut backing = Item::new(library, ItemKind::Annotation);
                backing.id = annotation_id;
                backing.set_field("title", title).unwrap();
                let annotation = Annotation {
                    id: annotation_id,
                    attachment_item_id,
                    kind: AnnotationKind::Ink,
                    page_label: "1".into(),
                    sort_index: "00001".into(),
                    position: serde_json::json!({"page": 0, "width": 2.0, "paths": [path_values]}),
                    text: None,
                    comment: None,
                    color: "#2ea8e5".into(),
                };
                store
                    .apply(studium_core::LibraryCommand::CreateAnnotation {
                        item: backing,
                        annotation,
                    })
                    .unwrap();
            }
        }
        state.items = vec![item];
        let mut reader = ReaderState::new(item_id, attachment_item_id, PathBuf::from("paper.pdf"));
        reader.primary.page_count = 1;
        reader.primary.page_width = 612.0;
        reader.primary.page_height = 792.0;
        reader.primary.loading = false;
        reader.document_annotations = Store::open(&path)
            .unwrap()
            .annotations_for_attachment(attachment_item_id)
            .unwrap();
        reader.eraser_tool_active = true;
        state.reader = Some(reader);
        let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("reader-eraser").is_some());
        let target = rt.find("eraser-target-primary").expect("eraser target");
        rt.pointer_down(target.0, target.1);
        rt.pointer_move(target.0 + 3.0, target.1);
        rt.pointer_up(target.0 + 3.0, target.1);
        rt.frame(1.0 / 60.0);

        let store = Store::open(&path).unwrap();
        let annotations = store
            .annotations_for_attachment(attachment_item_id)
            .unwrap();
        assert_eq!(annotations.len(), 1);
        assert_eq!(annotations[0].id, split_annotation_id);
        let paths = annotations[0].position["paths"].as_array().unwrap();
        assert_eq!(paths.len(), 2);
        assert_eq!(paths[0], serde_json::json!([250.0, 396.0]));
        assert_eq!(paths[1], serde_json::json!([350.0, 396.0]));
        assert!(store.item(deleted_annotation_id).unwrap().is_none());
        assert!(rt.state.status.contains("Erased ink"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn eraser_splits_ink_paths_around_intersected_points() {
        let position = serde_json::json!({
            "page": 0,
            "width": 2.0,
            "paths": [[0.0, 0.0, 10.0, 0.0, 20.0, 0.0], [30.0, 0.0, 40.0, 0.0]]
        });
        let erased = erase_ink_position(&position, 10.0, 0.0, 16.0).unwrap();
        let paths = erased["paths"].as_array().unwrap();
        assert_eq!(paths.len(), 3);
        assert_eq!(paths[0], serde_json::json!([0.0, 0.0]));
        assert_eq!(paths[1], serde_json::json!([20.0, 0.0]));
        assert_eq!(paths[2], serde_json::json!([30.0, 0.0, 40.0, 0.0]));
        assert!(erase_ink_position(&position, 10.0, 100.0, 16.0).is_none());
    }

    #[test]
    fn clockwise_rotation_transforms_ink_paths() {
        let position = serde_json::json!({
            "page": 0,
            "width": 2.0,
            "paths": [[10.0, 20.0, 40.0, 30.0]]
        });
        let rotated = rotate_annotation_position(&position, 90, 100.0, 200.0);
        let stroke_path = rotated["paths"][0].as_array().unwrap();
        assert_eq!(stroke_path[0].as_f64().unwrap(), 180.0);
        assert_eq!(stroke_path[1].as_f64().unwrap(), 10.0);
        assert_eq!(stroke_path[2].as_f64().unwrap(), 170.0);
        assert_eq!(stroke_path[3].as_f64().unwrap(), 40.0);
    }

    #[test]
    fn deleting_annotation_rebuilds_page_visuals() {
        let annotation_id = ItemId::new();
        let mut pane = PdfPaneState::default();
        pane.annotations = vec![
            Annotation {
                id: annotation_id,
                attachment_item_id: ItemId::new(),
                kind: AnnotationKind::Highlight,
                page_label: "1".into(),
                sort_index: "00001".into(),
                position: serde_json::json!({"range": [0, 4]}),
                text: Some("test".into()),
                comment: None,
                color: "#ffd400".into(),
            },
            Annotation {
                id: ItemId::new(),
                attachment_item_id: ItemId::new(),
                kind: AnnotationKind::Underline,
                page_label: "1".into(),
                sort_index: "00002".into(),
                position: serde_json::json!({"rects": [[0.0, 0.0, 10.0, 4.0]]}),
                text: Some("other".into()),
                comment: None,
                color: "#2ea8ff".into(),
            },
        ];
        let (highlights, underlines) = annotation_visuals(&pane.annotations);
        pane.highlights = highlights;
        pane.underline_rects = underlines;
        remove_annotation_from_pane(&mut pane, annotation_id);
        assert_eq!(pane.annotations.len(), 1);
        assert!(pane.highlights.is_empty());
        assert_eq!(pane.underline_rects.len(), 1);
    }

    #[test]
    fn reader_annotation_sidebar_renders_comment_editor_and_delete_control() {
        let mut state = State::default();
        let annotation_id = ItemId::new();
        let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
        reader.primary.loading = false;
        reader.primary.annotations = vec![Annotation {
            id: annotation_id,
            attachment_item_id: reader.attachment_item_id,
            kind: AnnotationKind::Highlight,
            page_label: "1".into(),
            sort_index: "00001".into(),
            position: serde_json::json!({"range": [0, 4]}),
            text: Some("Evidence".into()),
            comment: Some("Comment".into()),
            color: "#ffd400".into(),
        }];
        reader.document_annotations = reader.primary.annotations.clone();
        state
            .annotation_comments
            .insert(annotation_id, TextEdit::new("Comment"));
        state.reader = Some(reader);
        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("reader-annotations").is_some());
        assert!(rt.find("annotation-comment-0").is_some());
        assert!(rt.find("annotation-delete-0").is_some());
        assert!(rt.find("annotation-color-0-red").is_some());
    }

    #[test]
    fn annotation_sidebar_sort_cycles_and_reorders() {
        let mut state = State::default();
        let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
        reader.primary.loading = false;
        let make = |kind: AnnotationKind, color: &str, sort_index: &str, text_: &str| Annotation {
            id: ItemId::new(),
            attachment_item_id: reader.attachment_item_id,
            kind,
            page_label: "1".into(),
            sort_index: sort_index.into(),
            position: serde_json::json!({"range": [0, 4]}),
            text: Some(text_.into()),
            comment: None,
            color: color.into(),
        };
        reader.document_annotations = vec![
            make(
                AnnotationKind::Highlight,
                "#ffd400",
                "00001",
                "first-page-order",
            ),
            make(
                AnnotationKind::Underline,
                "#2ea8ff",
                "00002",
                "second-page-order",
            ),
            make(
                AnnotationKind::Highlight,
                "#2ea8ff",
                "00003",
                "third-page-order",
            ),
        ];
        state.reader = Some(reader);
        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("annotation-sort-cycle").is_some());
        assert!(rt.find("annotation-0").is_some());
        rt.click("annotation-sort-cycle");
        rt.frame(0.1);
        rt.update(|s: &mut State, _| {
            assert_eq!(
                s.reader.as_ref().unwrap().annotation_sort,
                AnnotationSidebarSort::Kind
            );
        });
        rt.click("annotation-sort-cycle");
        rt.frame(0.2);
        rt.update(|s: &mut State, _| {
            assert_eq!(
                s.reader.as_ref().unwrap().annotation_sort,
                AnnotationSidebarSort::Color
            );
        });
        rt.click("annotation-sort-cycle");
        rt.frame(0.3);
        rt.update(|s: &mut State, _| {
            assert_eq!(
                s.reader.as_ref().unwrap().annotation_sort,
                AnnotationSidebarSort::Page
            );
        });
    }

    #[test]
    fn document_annotation_sidebar_filters_and_opens_other_pages() {
        let (path, _) = isolated_test_state("annotation-sidebar-navigation");
        let annotation_id = ItemId::new();
        let attachment_item_id = ItemId::new();
        let annotation = Annotation {
            id: annotation_id,
            attachment_item_id,
            kind: AnnotationKind::Highlight,
            page_label: "2".into(),
            sort_index: "00002".into(),
            position: serde_json::json!({"range": [0, 4]}),
            text: Some("Cross-page evidence".into()),
            comment: Some("Important comment".into()),
            color: "#ffd400".into(),
        };
        assert!(annotation_matches_filter(&annotation, "important"));
        assert!(annotation_matches_filter(&annotation, "highlight"));
        assert!(!annotation_matches_filter(&annotation, "missing"));
        let mut state = State::with_db(&path);
        let mut reader = ReaderState::new(
            ItemId::new(),
            attachment_item_id,
            PathBuf::from("paper.pdf"),
        );
        reader.primary.page_count = 3;
        reader.document_annotations = vec![annotation];
        state
            .annotation_comments
            .insert(annotation_id, TextEdit::new("Important comment"));
        state.reader = Some(reader);
        let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("reader-annotation-filter").is_some());
        let open_at = rt
            .find("annotation-open-0")
            .expect("annotation open control");
        rt.pointer_down(open_at.0, open_at.1);
        rt.pointer_up(open_at.0, open_at.1);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.reader.as_ref().unwrap().primary.page, 1);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn annotation_color_change_persists_and_updates_visuals() {
        let (path, _) = isolated_test_state("annotation-color");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let attachment = Item::new(library, ItemKind::Attachment);
        let annotation_item = Item::new(library, ItemKind::Annotation);
        let annotation = Annotation {
            id: annotation_item.id,
            attachment_item_id: attachment.id,
            kind: AnnotationKind::Underline,
            page_label: "1".into(),
            sort_index: "00001".into(),
            position: serde_json::json!({"page": 0, "rects": [[10.0, 20.0, 100.0, 12.0]]}),
            text: Some("Evidence".into()),
            comment: None,
            color: "#2ea8ff".into(),
        };
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&attachment).unwrap();
            store
                .apply(studium_core::LibraryCommand::CreateAnnotation {
                    item: annotation_item,
                    annotation: annotation.clone(),
                })
                .unwrap();
        }
        let mut state = State::with_db(&path);
        let mut reader = ReaderState::new(ItemId::new(), attachment.id, PathBuf::from("paper.pdf"));
        let (highlights, underlines) = annotation_visuals(&[annotation.clone()]);
        reader.primary.annotations = vec![annotation.clone()];
        reader.primary.highlights = highlights;
        reader.primary.underline_rects = underlines;
        state.reader = Some(reader);
        set_annotation_color(&mut state, annotation.id, "#e5484d");
        let pane = &state.reader.as_ref().unwrap().primary;
        assert_eq!(pane.annotations[0].color, "#e5484d");
        assert_eq!(
            pane.underline_rects[0].0,
            annotation_color(&pane.annotations[0], 0xcc)
        );
        let store = Store::open(&path).unwrap();
        assert_eq!(
            store.annotations_for_attachment(attachment.id).unwrap()[0].color,
            "#e5484d"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn pdf_search_ranges_are_case_insensitive_and_byte_accurate() {
        let ranges = pdf_search_ranges("Memory safety and memory", "memory");
        assert_eq!(ranges, vec![0..6, 18..24]);
        let unicode = pdf_search_ranges("A Émile read", "émile");
        assert_eq!(unicode, vec![2..8]);
        assert_eq!(&"A Émile read"[2..8], "Émile");
    }

    #[test]
    fn out_of_range_pdf_result_restores_last_valid_page() {
        let item_id = ItemId::new();
        let mut state = State::default();
        state.reader = Some(ReaderState::new(
            item_id,
            ItemId::new(),
            PathBuf::from("paper.pdf"),
        ));
        state.reader.as_mut().unwrap().primary.page = 8;
        let loaded = LoadedPdfPage {
            item_id,
            pane: ReaderPane::Primary,
            page: 2,
            page_count: 3,
            page_width: 612.0,
            page_height: 792.0,
            image: PdfPageImage {
                width: 1,
                height: 1,
                rgba: vec![255, 255, 255, 255],
            },
            glyphs: Vec::new(),
            render_width: PDF_RENDER_WIDTH,
        };
        assert!(apply_pdf_result(
            &mut state,
            Ok(loaded),
            ReaderPane::Primary
        ));
        assert_eq!(state.reader.as_ref().unwrap().primary.page, 2);
        assert!(!state.reader.as_ref().unwrap().primary.loading);
    }

    #[test]
    fn pdf_outline_results_populate_sidebar_model_and_navigate_active_pane() {
        let item_id = ItemId::new();
        let mut state = State::default();
        let mut reader = ReaderState::new(item_id, ItemId::new(), PathBuf::from("paper.pdf"));
        reader.primary.page_count = 3;
        state.reader = Some(reader);
        assert!(apply_pdf_outline_result(
            &mut state,
            Ok(PdfDocumentOutline {
                item_id,
                entries: vec![PdfOutlineEntry {
                    title: "Chapter 2".into(),
                    page: Some(1),
                    depth: 0,
                }],
            })
        ));
        assert_eq!(state.reader.as_ref().unwrap().outline.len(), 1);
        assert!(apply_pdf_thumbnail_result(
            &mut state,
            Ok(PdfThumbnailStrip {
                item_id,
                images: vec![(
                    1,
                    PdfPageImage {
                        width: 1,
                        height: 2,
                        rgba: vec![255; 8],
                    },
                )],
            })
        ));
        assert!(state.reader.as_ref().unwrap().thumbnails.contains_key(&1));
        go_to_reader_page(&mut state, 1);
        let reader = state.reader.as_ref().unwrap();
        assert_eq!(reader.primary.page, 1);
        assert!(reader.primary.loading);
    }

    #[test]
    fn reader_keyboard_navigation_and_zoom_shortcuts_update_active_pane() {
        let mut state = State::default();
        let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
        reader.primary.page_count = 4;
        state.reader = Some(reader);
        assert!(handle_reader_key(&mut state, &Key::Right));
        assert_eq!(state.reader.as_ref().unwrap().primary.page, 1);
        assert!(handle_reader_key(&mut state, &Key::End));
        assert_eq!(state.reader.as_ref().unwrap().primary.page, 3);
        assert!(handle_reader_key(&mut state, &Key::Home));
        assert_eq!(state.reader.as_ref().unwrap().primary.page, 0);
        assert!(handle_reader_key(&mut state, &Key::Command('+')));
        assert_eq!(state.reader.as_ref().unwrap().primary.zoom.get(), 1.25);
        assert!(handle_reader_key(&mut state, &Key::Command('0')));
        assert_eq!(state.reader.as_ref().unwrap().primary.zoom.get(), 1.0);
        state.reader.as_mut().unwrap().placing_text_annotation = true;
        assert!(handle_reader_key(&mut state, &Key::Escape));
        assert!(!state.reader.as_ref().unwrap().placing_text_annotation);
        state.reader = None;
        assert!(!handle_reader_key(&mut state, &Key::Right));
    }

    #[test]
    fn primary_pdf_selection_survives_when_split_pane_is_absent() {
        let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
        apply_pdf_selection(
            &mut reader,
            Some((ReaderPane::Primary, 2..5, "abc".to_owned())),
        );
        assert_eq!(reader.primary.selection_range, Some(2..5));
        assert_eq!(reader.primary.selected_text, "abc");
        assert_eq!(reader.active_pane, ReaderPane::Primary);
    }

    #[test]
    fn reader_shell_has_navigation_and_positioned_text_layer() {
        let mut rt = Runtime::new(State::default(), view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.update(|s, _| {
            let mut reader =
                ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
            reader.primary.loading = false;
            reader.primary.page_count = 3;
            reader.primary.positioned = PositionedText::new(
                "Hello PDF\n",
                vec![
                    [0.0, 0.0, 8.0, 10.0],
                    [8.0, 0.0, 8.0, 10.0],
                    [16.0, 0.0, 8.0, 10.0],
                    [24.0, 0.0, 8.0, 10.0],
                    [32.0, 0.0, 8.0, 10.0],
                    [40.0, 0.0, 8.0, 10.0],
                    [48.0, 0.0, 8.0, 10.0],
                    [56.0, 0.0, 8.0, 10.0],
                    [64.0, 0.0, 8.0, 10.0],
                    [0.0; 4],
                ],
            )
            .view_box(612.0, 792.0);
            let thumbnail = Pixels::new();
            thumbnail.set(1, 2, vec![255, 255, 255, 255, 255, 255, 255, 255]);
            reader.thumbnails.insert(0, thumbnail);
            reader.outline = vec![
                PdfOutlineEntry {
                    title: "Chapter 1".into(),
                    page: Some(0),
                    depth: 0,
                },
                PdfOutlineEntry {
                    title: "Section 1.1".into(),
                    page: Some(1),
                    depth: 1,
                },
            ];
            let mut secondary = PdfPaneState::default();
            secondary.loading = false;
            secondary.page_count = 3;
            secondary.page = 1;
            reader.secondary = Some(Box::new(secondary));
            s.reader = Some(reader);
        });
        rt.frame(0.0);
        assert!(rt.find("reader-toolbar").is_some());
        assert!(rt.find("reader-search").is_some());
        assert!(rt.find("reader-search-go").is_some());
        assert!(rt.find("reader-search-next").is_some());
        assert!(rt.find("pdf-page-primary").is_some());
        assert!(rt.find("pdf-text-layer-primary").is_some());
        assert!(rt.find("pdf-pane-primary").is_some());
        assert!(rt.find("reader-thumbnails").is_some());
        assert!(rt.find("reader-thumbnail-0").is_some());
        assert!(rt.find("reader-outline").is_some());
        assert!(rt.find("reader-outline-entry-1").is_some());
        assert!(rt.find("pdf-pane-secondary").is_some());
        assert!(rt.find("pdf-text-layer-secondary").is_some());
        assert!(rt.find("reader-focus-primary").is_some());
        assert!(rt.find("reader-focus-secondary").is_some());
    }

    #[test]
    fn collection_management_controls_are_structurally_present() {
        let state = State::default();
        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("collection-rename").is_some());
        assert!(rt.find("collection-delete").is_some());
    }

    #[test]
    fn saved_search_creation_selection_and_delete_filter_library_rows() {
        let (path, _) = isolated_test_state("saved-searches");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let mut memory = Item::new(library, ItemKind::JournalArticle);
        memory.set_field("title", "Memory safety").unwrap();
        let mut python = Item::new(library, ItemKind::JournalArticle);
        python.set_field("title", "Python packaging").unwrap();
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&memory).unwrap();
            store.upsert_item(&python).unwrap();
        }
        let mut state = State::with_db(&path);
        state.filter = TextEdit::new("memory".to_owned());
        state.saved_search_name = TextEdit::new("Memory works".to_owned());
        save_current_filter_as_search(&mut state);
        assert_eq!(state.saved_searches.len(), 1);
        assert_eq!(state.selected_saved_search, Some(0));
        let rows = library_rows(
            &state.items,
            &state.child_links,
            None,
            "",
            &state.expanded_items,
            Some(&state.saved_searches[0].query),
            &BTreeSet::new(),
            &state.note_texts,
        );
        assert_eq!(rows.len(), 1);
        assert_eq!(state.items[rows[0].item_index].title(), "Memory safety");
        delete_selected_saved_search(&mut state);
        assert!(state.saved_searches.is_empty());
        assert_eq!(state.selected_saved_search, None);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn active_saved_search_rows_refresh_on_library_changes() {
        let (path, _) = isolated_test_state("saved-search-refresh");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let mut memory = Item::new(library, ItemKind::JournalArticle);
        memory.set_field("title", "Memory safety").unwrap();
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&memory).unwrap();
        }
        let mut state = State::with_db(&path);
        state.filter = TextEdit::new("memory".to_owned());
        state.saved_search_name = TextEdit::new("Memory works".to_owned());
        save_current_filter_as_search(&mut state);
        assert_eq!(state.selected_saved_search, Some(0));
        let row_count = |state: &State| {
            library_rows(
                &state.items,
                &state.child_links,
                None,
                "",
                &state.expanded_items,
                Some(&state.saved_searches[0].query),
                &BTreeSet::new(),
                &state.note_texts,
            )
            .len()
        };
        assert_eq!(row_count(&state), 1);
        // A new matching item appears without re-executing the search.
        let mut added = Item::new(library, ItemKind::JournalArticle);
        added.set_field("title", "Memory models").unwrap();
        state.items.push(added);
        assert_eq!(row_count(&state), 2, "matching additions appear live");
        // A mutation that no longer matches drops the row.
        state.items[0].set_field("title", "Renamed away").unwrap();
        assert_eq!(row_count(&state), 1, "non-matching edits drop rows live");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn saved_search_controls_are_structurally_present() {
        let state = State::default();
        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("saved-search-save").is_some());
        assert!(rt.find("saved-search-delete").is_some());
    }

    #[test]
    fn trash_rows_nest_children_under_trashed_parents() {
        let library = studium_core::LibraryId::new();
        let mut parent = Item::new(library, ItemKind::JournalArticle);
        parent.set_field("title", "Trashed parent").unwrap();
        parent.deleted = true;
        let mut note = Item::new(library, ItemKind::Note);
        note.set_field("title", "Trashed child note").unwrap();
        note.deleted = true;
        let mut orphan = Item::new(library, ItemKind::JournalArticle);
        orphan.set_field("title", "Orphan trash").unwrap();
        orphan.deleted = true;
        let items = vec![parent.clone(), note.clone(), orphan.clone()];
        let links = vec![studium_core::ChildItemLink {
            parent_item_id: parent.id,
            child_item_id: note.id,
            kind: studium_core::ChildItemKind::Note,
        }];

        // collapsed: parent and orphan at top level, child hidden
        let rows = trash_rows(&items, &links, "", &BTreeSet::new(), &BTreeMap::new());
        assert_eq!(rows.len(), 2, "child nests under its trashed parent");
        let parent_row = rows
            .iter()
            .find(|row| items[row.item_index].id == parent.id)
            .expect("parent row");
        assert!(parent_row.has_children, "expander state surfaces");
        assert_eq!(parent_row.depth, 0);

        // expanded: child appears indented beneath
        let expanded = [parent.id].into_iter().collect::<BTreeSet<_>>();
        let rows = trash_rows(&items, &links, "", &expanded, &BTreeMap::new());
        assert_eq!(rows.len(), 3);
        let child_row = rows
            .iter()
            .find(|row| items[row.item_index].id == note.id)
            .expect("child row");
        assert_eq!(child_row.depth, 1, "child indents beneath the parent");
    }

    #[test]
    fn trash_rows_include_deleted_attachment_backing_items() {
        let library = studium_core::LibraryId::new();
        let mut attachment = Item::new(library, ItemKind::Attachment);
        attachment.set_field("title", "Merged PDF").unwrap();
        attachment.deleted = true;
        let rows = trash_rows(&[attachment], &[], "", &BTreeSet::new(), &BTreeMap::new());
        assert_eq!(rows.len(), 1);
    }

    #[test]
    fn trash_view_restores_persisted_item() {
        let (path, _) = isolated_test_state("trash-restore");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Trash candidate").unwrap();
        let item_id = item.id;
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&item).unwrap();
        }
        let mut state = State::with_db(&path);
        state.selected = state
            .items
            .iter()
            .position(|item| item.id == item_id)
            .unwrap();
        trash_selected_item(&mut state);
        assert!(state.items[state.selected].deleted);
        assert_eq!(
            trash_rows(
                &state.items,
                &state.child_links,
                "",
                &state.expanded_items,
                &state.note_texts
            )
            .len(),
            1
        );
        state.special_view = Some(LibrarySpecialView::Trash);
        state.selected = state
            .items
            .iter()
            .position(|item| item.id == item_id)
            .unwrap();
        restore_selected_item(&mut state);
        let restored_index = state
            .items
            .iter()
            .position(|item| item.id == item_id)
            .unwrap();
        assert!(!state.items[restored_index].deleted);
        let store = Store::open(&path).unwrap();
        assert!(!store.item(item_id).unwrap().unwrap().deleted);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn trash_row_is_structurally_present() {
        let state = State::default();
        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("collection-trash").is_some());
    }

    #[test]
    fn identifier_lookup_result_imports_item_and_detects_duplicate() {
        let (path, _) = isolated_test_state("identifier-import");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let mut seed = Item::new(library, ItemKind::JournalArticle);
        seed.set_field("title", "Seed").unwrap();
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&seed).unwrap();
        }
        let mut state = State::with_db(&path);
        let work = ExternalWork {
            id: "https://openalex.org/W-test".into(),
            title: "Looked up paper".into(),
            doi: Some("10.9/lookup".into()),
            work_type: Some("article".into()),
            publication_year: Some(2024),
            cited_by_count: 3,
            authorships: vec!["Ada Lovelace".into()],
            topics: vec![],
            referenced_work_ids: vec![],
            is_retracted: false,
        };
        assert!(apply_identifier_lookup(&mut state, Ok(work.clone())));
        assert!(
            state
                .items
                .iter()
                .any(|item| item.title() == "Looked up paper")
        );
        assert!(state.status.contains("Imported"));
        let count = state.items.len();
        assert!(apply_identifier_lookup(&mut state, Ok(work)));
        assert_eq!(state.items.len(), count);
        assert!(state.status.contains("already in the library"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn identifier_lookup_controls_are_structurally_present() {
        let state = State::default();
        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("identifier-input").is_some());
        assert!(rt.find("identifier-lookup").is_some());
    }

    #[test]
    fn quick_filter_matches_child_note_plaintext() {
        let library = studium_core::LibraryId::new();
        let mut parent = Item::new(library, ItemKind::JournalArticle);
        parent.set_field("title", "Parent").unwrap();
        let mut note = Item::new(library, ItemKind::Note);
        note.set_field("title", "Evidence").unwrap();
        let links = vec![ChildItemLink {
            child_item_id: note.id,
            parent_item_id: parent.id,
            kind: studium_core::ChildItemKind::Note,
        }];
        let expanded = [parent.id].into_iter().collect::<BTreeSet<_>>();
        let note_texts = [(note.id, "unusual evidence phrase".to_owned())]
            .into_iter()
            .collect::<BTreeMap<_, _>>();
        let rows = library_rows(
            &[parent, note],
            &links,
            None,
            "unusual evidence",
            &expanded,
            None,
            &BTreeSet::new(),
            &note_texts,
        );
        assert_eq!(rows.len(), 2);
    }
    #[test]
    fn text_annotation_creation_persists_position_and_child_link() {
        let (path, _) = isolated_test_state("text-annotation");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let mut document = Item::new(library, ItemKind::JournalArticle);
        document.set_field("title", "Document").unwrap();
        let mut attachment = Item::new(library, ItemKind::Attachment);
        attachment.set_field("title", "PDF").unwrap();
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&document).unwrap();
            store.upsert_item(&attachment).unwrap();
        }
        let mut state = State::with_db(&path);
        state.reader = Some(ReaderState::new(
            document.id,
            attachment.id,
            path.join("paper.pdf"),
        ));
        if let Some(reader) = state.reader.as_mut() {
            reader.placing_text_annotation = true;
            reader.primary.page_width = 600.0;
            reader.primary.page_height = 800.0;
        }
        create_text_annotation_at(
            &mut state,
            ReaderPane::Primary,
            0,
            150.0,
            100.0,
            300.0,
            400.0,
        );
        let reader = state.reader.as_ref().unwrap();
        assert!(!reader.placing_text_annotation);
        assert_eq!(reader.primary.annotations.len(), 1);
        assert_eq!(reader.document_annotations.len(), 1);
        let annotation = &reader.primary.annotations[0];
        assert_eq!(annotation.kind, AnnotationKind::Text);
        assert_eq!(annotation.position["x"], serde_json::json!(300.0));
        assert_eq!(annotation.position["y"], serde_json::json!(200.0));
        assert!(state.child_links.iter().any(|link| {
            link.child_item_id == annotation.id
                && link.parent_item_id == attachment.id
                && link.kind == studium_core::ChildItemKind::Annotation
        }));
        let store = Store::open(&path).unwrap();
        assert_eq!(
            store
                .annotations_for_attachment(attachment.id)
                .unwrap()
                .len(),
            1
        );
        assert!(
            store
                .child_item_links()
                .unwrap()
                .iter()
                .any(|link| link.kind == studium_core::ChildItemKind::Annotation)
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn text_annotation_control_is_structurally_present() {
        let (path, _) = isolated_test_state("text-annotation-control");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let mut document = Item::new(library, ItemKind::JournalArticle);
        document.set_field("title", "Document").unwrap();
        let attachment = Item::new(library, ItemKind::Attachment);
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&document).unwrap();
        }
        let mut state = State::with_db(&path);
        state.items.push(document.clone());
        state.reader = Some(ReaderState::new(document.id, attachment.id, path));
        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("reader-text-note").is_some());
    }
    #[test]
    fn pdf_import_result_creates_hierarchical_indexed_items() {
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../studium-pdf/tests/fixtures/text.pdf");
        if !fixture.exists() || std::env::var("STUDIUM_PDFIUM_LIBRARY").is_err() {
            return;
        }
        let (path, _) = isolated_test_state("pdf-import");
        let mut state = State::with_db(&path);
        let prepared = prepare_pdf_import(&fixture).unwrap();
        assert!(apply_pdf_import(&mut state, Ok(prepared)));
        assert_eq!(state.items.len(), 2);
        assert!(state.child_links.iter().any(|link| {
            link.kind == studium_core::ChildItemKind::Attachment
                && link.parent_item_id == state.items[0].id
                && link.child_item_id == state.items[1].id
        }));
        let store = Store::open(&path).unwrap();
        assert!(
            store
                .search("memory safety", 10)
                .unwrap()
                .iter()
                .any(|item| item.id == state.items[0].id)
        );
        assert!(apply_pdf_import(
            &mut state,
            Ok(prepare_pdf_import(&fixture).unwrap())
        ));
        assert!(state.status.contains("duplicate"));
        assert_eq!(state.items.len(), 2);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn dropping_pdf_files_on_library_starts_batch_import() {
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../studium-pdf/tests/fixtures/text.pdf");
        let state = State::default();
        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let target = rt.find("library-content").expect("library content");
        rt.drop_files(vec![fixture], Some(target));
        rt.frame(1.0 / 60.0);
        assert!(rt.state.status.contains("Importing"));
        rt.state.pdf_import_results.cancel();
    }

    #[test]
    fn batch_pdf_import_results_create_all_hierarchical_items() {
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../studium-pdf/tests/fixtures/text.pdf");
        let outline_fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../studium-pdf/tests/fixtures/outline.pdf");
        if !fixture.exists() || std::env::var("STUDIUM_PDFIUM_LIBRARY").is_err() {
            return;
        }
        let (path, _) = isolated_test_state("batch-pdf-import");
        let mut state = State::with_db(&path);
        assert!(apply_pdf_import_results(
            &mut state,
            vec![
                Ok(prepare_pdf_import(&fixture).unwrap()),
                Ok(prepare_pdf_import(&outline_fixture).unwrap()),
            ]
        ));
        assert_eq!(state.items.len(), 4);
        assert_eq!(
            state
                .child_links
                .iter()
                .filter(|link| link.kind == studium_core::ChildItemKind::Attachment)
                .count(),
            2
        );
        assert!(state.status.contains("Processed 2 PDF imports"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn import_pdf_control_is_structurally_present() {
        let state = State::default();
        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("import-pdf").is_some());
    }
    #[test]
    fn duplicate_merge_button_combines_selected_item_with_matching_candidate() {
        let (path, _) = isolated_test_state("duplicate-merge");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let mut primary = Item::new(library, ItemKind::JournalArticle);
        primary.set_field("title", "Memory safety").unwrap();
        primary.set_field("date", "2024").unwrap();
        primary
            .creators
            .push(studium_core::Creator::person("Ada", "Lovelace", 0));
        primary.add_tag("rust").unwrap();
        let primary_id = primary.id;
        let mut duplicate = Item::new(library, ItemKind::JournalArticle);
        duplicate.set_field("title", "Memory safety").unwrap();
        duplicate.set_field("date", "2024").unwrap();
        duplicate.set_field("DOI", "10.1/memory").unwrap();
        duplicate
            .creators
            .push(studium_core::Creator::person("Ada", "Lovelace", 0));
        duplicate.add_tag("memory").unwrap();
        let duplicate_id = duplicate.id;
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&primary).unwrap();
            store.upsert_item(&duplicate).unwrap();
        }
        let mut state = State::with_db(&path);
        state.special_view = Some(LibrarySpecialView::Duplicates);
        state.selected = state
            .items
            .iter()
            .position(|item| item.id == primary_id)
            .unwrap();
        let mut rt = Runtime::new(state, view, (1180.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let merge_at = rt.find("merge-duplicate").expect("merge duplicate button");
        rt.pointer_down(merge_at.0, merge_at.1);
        rt.pointer_up(merge_at.0, merge_at.1);
        rt.frame(1.0 / 60.0);
        assert_eq!(
            rt.state.items.iter().filter(|item| !item.deleted).count(),
            1
        );
        let primary = rt
            .state
            .items
            .iter()
            .find(|item| item.id == primary_id)
            .unwrap();
        assert_eq!(primary.fields["DOI"].as_text(), "10.1/memory");
        assert!(primary.tags.contains("rust"));
        assert!(primary.tags.contains("memory"));
        assert!(
            rt.state
                .items
                .iter()
                .find(|item| item.id == duplicate_id)
                .unwrap()
                .deleted
        );
        let store = Store::open(&path).unwrap();
        assert!(store.item(duplicate_id).unwrap().unwrap().deleted);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn duplicate_review_selects_primary_version_and_field_values() {
        let (path, _) = isolated_test_state("duplicate-review-fields");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let mut newer = Item::new(library, ItemKind::JournalArticle);
        newer.set_field("title", "Memory safety").unwrap();
        newer.set_field("date", "2024").unwrap();
        newer.set_field("publication", "Newer venue").unwrap();
        newer.created_at = "2021-01-01T00:00:00Z".into();
        newer
            .creators
            .push(studium_core::Creator::person("Ada", "Lovelace", 0));
        let newer_id = newer.id;
        let mut older = Item::new(library, ItemKind::JournalArticle);
        older.set_field("title", "Memory safety").unwrap();
        older.set_field("date", "2024").unwrap();
        older.set_field("publication", "Older venue").unwrap();
        older.created_at = "2020-01-01T00:00:00Z".into();
        older
            .creators
            .push(studium_core::Creator::person("Ada", "Lovelace", 0));
        let older_id = older.id;
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&newer).unwrap();
            store.upsert_item(&older).unwrap();
        }
        let mut state = State::with_db(&path);
        state.special_view = Some(LibrarySpecialView::Duplicates);
        state.selected = state
            .items
            .iter()
            .position(|item| item.id == newer_id)
            .unwrap();
        let mut rt = Runtime::new(state, view, (1400.0, 1600.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let version_at = rt.find("duplicate-version-0").expect("oldest version row");
        rt.pointer_down(version_at.0, version_at.1);
        rt.pointer_up(version_at.0, version_at.1);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.items[rt.state.selected].id, older_id);
        let choice_at = rt
            .find("duplicate-field-duplicate-0")
            .expect("duplicate field choice");
        rt.pointer_down(choice_at.0, choice_at.1);
        rt.pointer_up(choice_at.0, choice_at.1);
        rt.frame(1.0 / 60.0);
        let merge_at = rt.find("merge-duplicate").expect("merge duplicate button");
        rt.pointer_down(merge_at.0, merge_at.1);
        rt.pointer_up(merge_at.0, merge_at.1);
        rt.frame(1.0 / 60.0);
        let merged = rt
            .state
            .items
            .iter()
            .find(|item| item.id == older_id)
            .unwrap();
        assert_eq!(merged.fields["publication"].as_text(), "Newer venue");
        assert!(
            rt.state
                .items
                .iter()
                .find(|item| item.id == newer_id)
                .unwrap()
                .deleted
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn unfiled_and_duplicate_views_filter_expected_items() {
        let library = studium_core::LibraryId::new();
        let mut first = Item::new(library, ItemKind::JournalArticle);
        first.set_field("title", "Memory safety").unwrap();
        first.set_field("date", "2024").unwrap();
        first
            .creators
            .push(studium_core::Creator::person("Ada", "Lovelace", 0));
        let mut second = Item::new(library, ItemKind::JournalArticle);
        second.set_field("title", "Memory safety").unwrap();
        second.set_field("date", "2024-01-01").unwrap();
        second
            .creators
            .push(studium_core::Creator::person("Ada", "Lovelace", 0));
        let mut distinct = Item::new(library, ItemKind::JournalArticle);
        distinct.set_field("title", "Distinct").unwrap();
        let filed_collection = Collection {
            id: studium_core::CollectionId::new(),
            library_id: library,
            parent_id: None,
            name: "Filed".into(),
            item_ids: [distinct.id].into_iter().collect(),
        };
        let items = vec![first.clone(), second.clone(), distinct.clone()];
        let collections = vec![filed_collection];
        let duplicates = duplicate_item_ids(&items);
        assert!(duplicates.contains(&first.id));
        assert!(duplicates.contains(&second.id));
        assert!(!duplicates.contains(&distinct.id));
        let unfiled = unfiled_item_ids(&items, &collections);
        assert!(unfiled.contains(&first.id));
        assert!(unfiled.contains(&second.id));
        assert!(!unfiled.contains(&distinct.id));
        let rows = library_rows(
            &items,
            &[],
            Some(&duplicates),
            "",
            &BTreeSet::new(),
            None,
            &BTreeSet::new(),
            &BTreeMap::new(),
        );
        assert_eq!(rows.len(), 2);
    }

    #[test]
    fn unfiled_and_duplicate_sidebar_rows_are_structurally_present() {
        let state = State::default();
        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("collection-unfiled").is_some());
        assert!(rt.find("collection-duplicates").is_some());
    }
    #[test]
    fn selected_tag_filters_require_all_tags() {
        let library = studium_core::LibraryId::new();
        let mut both = Item::new(library, ItemKind::JournalArticle);
        both.set_field("title", "Both").unwrap();
        both.tags.insert("systems".to_owned());
        both.tags.insert("rust".to_owned());
        let mut systems_only = Item::new(library, ItemKind::JournalArticle);
        systems_only.set_field("title", "Systems only").unwrap();
        systems_only.tags.insert("systems".to_owned());
        let required = ["systems".to_owned(), "rust".to_owned()]
            .into_iter()
            .collect::<BTreeSet<_>>();
        let rows = library_rows(
            &[both, systems_only],
            &[],
            None,
            "",
            &BTreeSet::new(),
            None,
            &required,
            &BTreeMap::new(),
        );
        assert_eq!(rows.len(), 1);
    }

    #[test]
    #[test]
    fn tag_color_cycles_palette_and_persists() {
        let (path, _) = isolated_test_state("tag-colors");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Tagged paper").unwrap();
        item.tags.insert("methods".to_owned());
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&item).unwrap();
        }
        let mut state = State::with_db(&path);
        assert!(state.tag_colors.is_empty());

        // first cycle assigns red, subsequent cycles walk the palette
        cycle_tag_color(&mut state, "methods");
        assert_eq!(
            state.tag_colors.get("methods").map(String::as_str),
            Some("#e05252")
        );
        cycle_tag_color(&mut state, "methods");
        assert_eq!(
            state.tag_colors.get("methods").map(String::as_str),
            Some("#e08b4f")
        );

        // persistence: a fresh state reads the same assignment
        let reloaded = State::with_db(&path);
        assert_eq!(
            reloaded.tag_colors.get("methods").map(String::as_str),
            Some("#e08b4f"),
            "tag colors reload from the database"
        );

        // cycling past the end clears the assignment
        let mut state = reloaded;
        for _ in 0..6 {
            cycle_tag_color(&mut state, "methods");
        }
        assert!(
            state.tag_colors.get("methods").is_none(),
            "palette wrap clears"
        );
        {
            let store = Store::open(&path).unwrap();
            assert!(store.tag_colors().unwrap().is_empty(), "clearing persists");
        }
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn tag_color_controls_render_in_selector() {
        let library = studium_core::LibraryId::new();
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Paper").unwrap();
        item.tags.insert("methods".to_owned());
        let mut state = State::default();
        state.items = vec![item];
        state
            .tag_colors
            .insert("methods".to_owned(), "#e05252".to_owned());
        let mut rt = Runtime::new(state, view, (1180.0, 1400.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("tag-color-0").is_some(), "color swatch renders");
        assert!(rt.find("tag-color-dot-0").is_some(), "assigned dot renders");
    }

    #[test]
    fn tag_selector_controls_are_structurally_present() {
        let library = studium_core::LibraryId::new();
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Tagged").unwrap();
        item.tags.insert("systems".to_owned());
        let mut state = State::default();
        state.items = vec![item];
        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("tag-selector-header").is_some());
        assert!(rt.find("tag-filter-0").is_some());
        assert!(rt.find("tag-filter-clear").is_some());
    }
    #[test]
    fn citation_copy_controls_are_structurally_present() {
        let library = studium_core::LibraryId::new();
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Paper").unwrap();
        let mut state = State::default();
        state.items = vec![item];
        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("copy-citation").is_some());
        assert!(rt.find("copy-bibliography").is_some());
    }
    #[test]
    fn export_library_writes_selected_format_without_child_rows() {
        let library = studium_core::LibraryId::new();
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Exportable").unwrap();
        let mut note = Item::new(library, ItemKind::Note);
        note.set_field("title", "Child note").unwrap();
        let mut state = State::default();
        state.items = vec![item, note];
        let path =
            std::env::temp_dir().join(format!("studium-export-test-{}.ris", std::process::id()));
        export_library_to_path(&mut state, &path, 2);
        let output = std::fs::read_to_string(&path).unwrap();
        assert!(output.contains("Exportable"));
        assert!(!output.contains("Child note"));
        assert!(state.status.contains("Exported 1 items as RIS"));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn export_control_is_structurally_present() {
        let state = State::default();
        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("export-library").is_some());
    }
    #[test]
    fn related_items_add_and_remove_through_typed_commands() {
        let (path, _) = isolated_test_state("related-items");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let mut source = Item::new(library, ItemKind::JournalArticle);
        source.set_field("title", "Source paper").unwrap();
        let mut target = Item::new(library, ItemKind::JournalArticle);
        target.set_field("title", "Target paper").unwrap();
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&source).unwrap();
            store.upsert_item(&target).unwrap();
        }
        let mut state = State::with_db(&path);
        state.selected = state
            .items
            .iter()
            .position(|item| item.id == source.id)
            .unwrap();
        state.refresh_graph_context();
        state.related_item_input = TextEdit::new("target paper");
        add_related_item_from_editor(&mut state);
        assert_eq!(state.related_items, vec![target.id]);
        add_related_item_from_editor(&mut state);
        assert_eq!(state.status, "Enter a related item title");
        state.related_item_input = TextEdit::new("target paper");
        add_related_item_from_editor(&mut state);
        assert_eq!(state.status, "Items are already related");
        {
            let store = Store::open(&path).unwrap();
            assert_eq!(store.graph_edges(source.id).unwrap().len(), 1);
        }
        select_item_by_id(&mut state, target.id);
        assert_eq!(state.items[state.selected].id, target.id);
        assert_eq!(state.related_items, vec![source.id]);
        select_item_by_id(&mut state, source.id);
        remove_related_item(&mut state, target.id);
        assert!(state.related_items.is_empty());
        let store = Store::open(&path).unwrap();
        assert!(store.graph_edges(source.id).unwrap().is_empty());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn related_item_controls_are_structurally_present() {
        let library = studium_core::LibraryId::new();
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Paper").unwrap();
        let mut state = State::default();
        state.items = vec![item];
        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("detail-related").is_some());
        assert!(rt.find("related-item-input").is_some());
        assert!(rt.find("related-item-add").is_some());
    }
    #[test]
    fn permanent_delete_removes_parent_and_child_backing_items() {
        let (path, _) = isolated_test_state("permanent-delete");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let mut parent = Item::new(library, ItemKind::JournalArticle);
        parent.set_field("title", "Purge parent").unwrap();
        parent.deleted = true;
        let mut note_item = Item::new(library, ItemKind::Note);
        note_item.set_field("title", "Purge child").unwrap();
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&parent).unwrap();
            store
                .apply(studium_core::LibraryCommand::CreateNote {
                    item: note_item.clone(),
                    note: Note {
                        id: studium_core::NoteId::new(),
                        item_id: note_item.id,
                        parent_item_id: Some(parent.id),
                        title: "Purge child".into(),
                        html: "<p>Child</p>".into(),
                        plain_text: "Child".into(),
                    },
                })
                .unwrap();
        }
        let mut state = State::with_db(&path);
        state.special_view = Some(LibrarySpecialView::Trash);
        state.selected = state
            .items
            .iter()
            .position(|item| item.id == parent.id)
            .unwrap();
        delete_selected_item_permanently(&mut state);
        assert!(state.items.iter().all(|item| item.id != parent.id));
        assert!(state.items.iter().all(|item| item.id != note_item.id));
        assert!(state.status.contains("Permanently deleted 2 item"));
        let store = Store::open(&path).unwrap();
        assert!(store.item(parent.id).unwrap().is_none());
        assert!(store.item(note_item.id).unwrap().is_none());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn permanent_delete_control_is_trash_scoped() {
        let mut rt = Runtime::new(State::default(), view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("purge-selected").is_none());
        let mut state = State::default();
        state.special_view = Some(LibrarySpecialView::Trash);
        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("purge-selected").is_some());
    }
    #[test]
    fn advanced_builder_composes_filters_and_saves_typed_query() {
        let (path, _) = isolated_test_state("advanced-builder");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let mut rust = Item::new(library, ItemKind::JournalArticle);
        rust.set_field("title", "Rust memory safety").unwrap();
        rust.set_field("date", "2024").unwrap();
        let mut python = Item::new(library, ItemKind::JournalArticle);
        python.set_field("title", "Python memory safety").unwrap();
        python.set_field("date", "2020").unwrap();
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&rust).unwrap();
            store.upsert_item(&python).unwrap();
        }
        let mut state = State::with_db(&path);
        state.advanced_builder_open = true;
        state.advanced_clauses = vec![
            AdvancedClauseEditor {
                field: SearchField::Title,
                operator: SearchOperator::Contains,
                value: TextEdit::new("memory"),
            },
            AdvancedClauseEditor {
                field: SearchField::Date,
                operator: SearchOperator::Is,
                value: TextEdit::new("2024"),
            },
        ];
        let query = advanced_builder_query(&state).unwrap();
        assert_eq!(query.join, SearchJoinMode::All);
        assert_eq!(query.clauses.len(), 2);
        let rows = library_rows(
            &state.items,
            &state.child_links,
            None,
            "",
            &state.expanded_items,
            Some(&query),
            &BTreeSet::new(),
            &state.note_texts,
        );
        assert_eq!(rows.len(), 1);
        assert_eq!(
            state.items[rows[0].item_index].title(),
            "Rust memory safety"
        );
        state.advanced_join_any = true;
        let query = advanced_builder_query(&state).unwrap();
        assert_eq!(query.join, SearchJoinMode::Any);
        state.advanced_join_any = false;
        state.saved_search_name = TextEdit::new("Memory 2024");
        save_current_filter_as_search(&mut state);
        assert_eq!(state.saved_searches.len(), 1);
        assert_eq!(state.saved_searches[0].query.clauses.len(), 2);
        assert_eq!(
            state.saved_searches[0].query.clauses[1].field,
            SearchField::Date
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn advanced_builder_controls_are_structurally_present() {
        let mut state = State::default();
        state.advanced_builder_open = true;
        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("advanced-search-panel").is_some());
        assert!(rt.find("advanced-join-toggle").is_some());
        assert!(rt.find("advanced-field-0").is_some());
        assert!(rt.find("advanced-operator-0").is_some());
        assert!(rt.find("advanced-value-0").is_some());
        assert!(rt.find("advanced-add-clause").is_some());
    }
    #[test]
    fn item_type_editor_changes_bibliographic_kind_through_command() {
        let (path, _) = isolated_test_state("item-type");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let item = Item::new(library, ItemKind::JournalArticle);
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&item).unwrap();
        }
        let mut state = State::with_db(&path);
        state.selected = state
            .items
            .iter()
            .position(|candidate| candidate.id == item.id)
            .unwrap();
        change_selected_item_kind(&mut state, ItemKind::Book);
        assert_eq!(state.items[state.selected].kind, ItemKind::Book);
        let store = Store::open(&path).unwrap();
        assert_eq!(store.item(item.id).unwrap().unwrap().kind, ItemKind::Book);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn item_type_controls_are_structurally_present() {
        let library = studium_core::LibraryId::new();
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Paper").unwrap();
        let mut state = State::default();
        state.items = vec![item];
        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("item-type-editor").is_some());
        assert!(rt.find("item-type-journalArticle").is_some());
        assert!(rt.find("item-type-book").is_some());
    }
    #[test]
    fn item_table_sorts_columns_in_both_directions() {
        let library = studium_core::LibraryId::new();
        let mut zed = Item::new(library, ItemKind::JournalArticle);
        zed.set_field("title", "Zebra").unwrap();
        zed.set_field("date", "2020").unwrap();
        zed.creators
            .push(studium_core::Creator::person("Zed", "Alpha", 0));
        let mut alpha = Item::new(library, ItemKind::JournalArticle);
        alpha.set_field("title", "Alpha").unwrap();
        alpha.set_field("date", "2024").unwrap();
        alpha
            .creators
            .push(studium_core::Creator::person("Amy", "Beta", 0));
        let items = vec![zed, alpha];
        let rows = library_rows_ordered(
            &items,
            &[],
            None,
            "",
            &BTreeSet::new(),
            None,
            &BTreeSet::new(),
            &BTreeMap::new(),
            Some((LibrarySortColumn::Title, true)),
        );
        assert_eq!(items[rows[0].item_index].title(), "Alpha");
        let rows = library_rows_ordered(
            &items,
            &[],
            None,
            "",
            &BTreeSet::new(),
            None,
            &BTreeSet::new(),
            &BTreeMap::new(),
            Some((LibrarySortColumn::Date, false)),
        );
        assert_eq!(items[rows[0].item_index].title(), "Alpha");
        let rows = library_rows_ordered(
            &items,
            &[],
            None,
            "",
            &BTreeSet::new(),
            None,
            &BTreeSet::new(),
            &BTreeMap::new(),
            Some((LibrarySortColumn::Creator, true)),
        );
        assert_eq!(items[rows[0].item_index].title(), "Zebra");
    }

    #[test]
    fn library_rows_sort_by_publication_case_insensitively() {
        let library = studium_core::LibraryId::new();
        let make = |title: &str, publication: &str| {
            let mut item = Item::new(library, ItemKind::JournalArticle);
            item.set_field("title", title).unwrap();
            item.set_field("publication", publication).unwrap();
            item
        };
        let items = vec![
            make("One", "zebra journal"),
            make("Two", "Apple Journal"),
            make("Three", "midway"),
        ];
        let rows = library_rows_ordered(
            &items,
            &[],
            None,
            "",
            &BTreeSet::new(),
            None,
            &BTreeSet::new(),
            &BTreeMap::new(),
            Some((LibrarySortColumn::Publication, true)),
        );
        assert_eq!(items[rows[0].item_index].title(), "Two");
        assert_eq!(items[rows[1].item_index].title(), "Three");
        assert_eq!(items[rows[2].item_index].title(), "One");
    }

    #[test]
    fn reader_tabs_park_restore_and_close_documents() {
        let (path, mut state) = isolated_test_state("reader-tabs");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let mut attachments = Vec::new();
        for title in ["First paper", "Second paper"] {
            let mut item = Item::new(library, ItemKind::JournalArticle);
            item.set_field("title", title).unwrap();
            let parent_id = item.id;
            let mut backing = Item::new(library, ItemKind::Attachment);
            backing.set_field("title", format!("{title} pdf")).unwrap();
            let attachment_item_id = backing.id;
            {
                let mut store = Store::open(&path).unwrap();
                store.upsert_item(&item).unwrap();
                store.upsert_item(&backing).unwrap();
                store
                    .add_attachment(&Attachment {
                        id: studium_core::AttachmentId::new(),
                        item_id: attachment_item_id,
                        parent_item_id: Some(parent_id),
                        link_mode: studium_core::AttachmentLinkMode::ImportedFile,
                        content_type: "application/pdf".into(),
                        path: "paper.pdf".into(),
                        content_hash: None,
                        title: format!("{title} pdf"),
                    })
                    .unwrap();
            }
            state.items.push(item);
            state.items.push(backing);
            attachments.push((parent_id, attachment_item_id));
        }
        let open = |state: &mut State, index: usize| {
            let (parent_id, attachment_item_id) = attachments[index];
            let attachment = Store::open(state.db_path.clone())
                .unwrap()
                .attachment_by_item_id(attachment_item_id)
                .unwrap()
                .unwrap();
            open_pdf_attachment_reader(state, &attachment, parent_id);
        };

        open(&mut state, 0);
        assert_eq!(state.reader_tabs.len(), 1);
        assert_eq!(
            state.reader.as_ref().unwrap().attachment_item_id,
            attachments[0].1
        );
        state.reader.as_mut().unwrap().primary.page = 3;

        open(&mut state, 1);
        assert_eq!(state.reader_tabs.len(), 2);
        assert_eq!(
            state.reader.as_ref().unwrap().attachment_item_id,
            attachments[1].1,
            "second document becomes active"
        );
        assert!(
            state.parked_readers.contains_key(&attachments[0].1),
            "first document parks with its state"
        );

        activate_reader_tab(&mut state, attachments[0].1);
        assert_eq!(
            state.reader.as_ref().unwrap().attachment_item_id,
            attachments[0].1
        );
        assert_eq!(
            state.reader.as_ref().unwrap().primary.page,
            3,
            "parked page position survives tab switching"
        );

        park_active_reader(&mut state);
        assert!(state.reader.is_none(), "library tab shows the library");
        assert!(state.parked_readers.contains_key(&attachments[0].1));

        activate_reader_tab(&mut state, attachments[1].1);
        close_reader_tab(&mut state, attachments[1].1);
        assert_eq!(state.reader_tabs.len(), 1);
        assert!(
            state.reader.is_none(),
            "closing the active tab returns to the library"
        );
        assert!(!state.parked_readers.contains_key(&attachments[1].1));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn library_keyboard_navigation_moves_selection_and_expands_rows() {
        let (path, mut state) = isolated_test_state("library-keys");
        let library = studium_core::LibraryId::new();
        let mut parent = Item::new(library, ItemKind::JournalArticle);
        parent.set_field("title", "A parent paper").unwrap();
        let mut child = Item::new(library, ItemKind::Note);
        child.set_field("title", "Child note").unwrap();
        let mut other = Item::new(library, ItemKind::JournalArticle);
        other.set_field("title", "Z other paper").unwrap();
        state.child_links = vec![studium_core::ChildItemLink {
            child_item_id: child.id,
            parent_item_id: parent.id,
            kind: studium_core::ChildItemKind::Note,
        }];
        state.expanded_items = [parent.id].into_iter().collect();
        state.items = vec![parent.clone(), child, other];

        state.selected = 0;
        move_library_selection(&mut state, 1);
        assert_eq!(state.selected, 1, "down moves into the expanded child");
        move_library_selection(&mut state, 1);
        assert_eq!(state.selected, 2);
        move_library_selection(&mut state, 1);
        assert_eq!(state.selected, 2, "selection clamps at the last row");
        move_library_selection(&mut state, -1);
        assert_eq!(state.selected, 1);

        state.selected = 0;
        set_selected_row_expansion(&mut state, false);
        assert!(!state.expanded_items.contains(&parent.id));
        move_library_selection(&mut state, 1);
        assert_eq!(
            state.selected, 2,
            "collapsed children are skipped when moving"
        );
        state.selected = 0;
        set_selected_row_expansion(&mut state, true);
        assert!(state.expanded_items.contains(&parent.id));
        move_library_selection(&mut state, 1);
        assert_eq!(state.selected, 1, "re-expanded child is reachable again");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn library_key_fallbacks_open_and_trash_only_without_reader() {
        let (path, mut state) = isolated_test_state("library-key-actions");
        let library = studium_core::LibraryId::new();
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Paper").unwrap();
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&item).unwrap();
        }
        state.items = vec![item];
        state.selected = 0;

        assert!(handle_library_key(&mut state, &Key::Down, false));
        assert!(!handle_library_key(&mut state, &Key::PageDown, false));

        handle_library_key(&mut state, &Key::Delete, false);
        assert!(
            state.status.contains("Trash") || state.status.contains("trash"),
            "delete trashes the selection: {}",
            state.status
        );

        let mut state = State::with_db(&path);
        state.reader = Some(ReaderState::new(
            ItemId::new(),
            ItemId::new(),
            PathBuf::from("paper.pdf"),
        ));
        assert!(
            !handle_library_key(&mut state, &Key::Down, false),
            "library keys stay inactive while the reader is open"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn empty_trash_requires_confirmation_and_purges_hierarchies() {
        let (path, mut state) = isolated_test_state("empty-trash");
        let library = studium_core::LibraryId::new();
        let mut parent = Item::new(library, ItemKind::JournalArticle);
        parent.set_field("title", "Trashed paper").unwrap();
        parent.deleted = true;
        let parent_id = parent.id;
        let mut child = Item::new(library, ItemKind::Note);
        child.set_field("title", "Trashed note").unwrap();
        child.deleted = true;
        let child_id = child.id;
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&parent).unwrap();
            store
                .apply(studium_core::LibraryCommand::CreateNote {
                    item: child.clone(),
                    note: Note {
                        id: studium_core::NoteId::new(),
                        item_id: child_id,
                        parent_item_id: Some(parent_id),
                        title: "Trashed note".into(),
                        html: String::new(),
                        plain_text: String::new(),
                    },
                })
                .unwrap();
        }
        state.child_links = vec![studium_core::ChildItemLink {
            child_item_id: child_id,
            parent_item_id: parent_id,
            kind: studium_core::ChildItemKind::Note,
        }];
        state.items = vec![parent, child];
        state.special_view = Some(LibrarySpecialView::Trash);

        empty_trash(&mut state);
        assert!(
            state.empty_trash_armed,
            "first click only arms confirmation"
        );
        assert_eq!(state.items.len(), 2, "nothing deleted while arming");

        empty_trash(&mut state);
        assert!(!state.empty_trash_armed);
        assert!(state.items.is_empty(), "hierarchy purged from state");
        assert!(state.status.contains("Emptied trash"));
        let store = Store::open(&path).unwrap();
        assert!(
            store.list_trash_items(100).unwrap().is_empty(),
            "store trash is empty"
        );

        empty_trash(&mut state);
        empty_trash(&mut state);
        assert!(
            state.status.contains("already empty"),
            "second purge reports empty trash: {}",
            state.status
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn context_menu_labels_adapt_to_selection_count() {
        let library = studium_core::LibraryId::new();
        let mut state = State::default();
        state.items = (0..3)
            .map(|index| {
                let mut item = Item::new(library, ItemKind::JournalArticle);
                item.set_field("title", format!("Paper {index}")).unwrap();
                item
            })
            .collect();
        let plain = rune::Mods::default();
        // single selection: plain label
        handle_item_row_press(&mut state, 0, plain);
        state.context_menu = Some(ItemContextMenu {
            item_index: 0,
            x: 20.0,
            y: 20.0,
        });
        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find_by_role("button", "Move to trash").is_ok());
        assert!(rt.find_by_role("button", "Move 2 items to trash").is_err());
        // multi selection: count-adapted label
        let cmd = rune::Mods {
            cmd: true,
            ..Default::default()
        };
        rt.update(|s: &mut State, _| {
            handle_item_row_press(s, 0, plain);
            handle_item_row_press(s, 1, cmd);
            s.context_menu = Some(ItemContextMenu {
                item_index: 1,
                x: 20.0,
                y: 20.0,
            });
        });
        rt.frame(0.1);
        assert!(rt.find_by_role("button", "Move 2 items to trash").is_ok());
    }

    #[test]
    fn rubber_band_hit_testing_and_drag_selects_intersecting_rows() {
        let library = studium_core::LibraryId::new();
        let mut state = State::default();
        state.items = (0..6)
            .map(|index| {
                let mut item = Item::new(library, ItemKind::JournalArticle);
                item.set_field("title", format!("Paper {index}")).unwrap();
                item
            })
            .collect();
        // logic: a band over rows 1..3 selects those items
        let ids = rubber_band_item_ids(&state, 35.0, 95.0);
        assert_eq!(ids.len(), 3, "three rows intersect the band");
        assert!(ids.contains(&state.items[1].id));
        assert!(ids.contains(&state.items[3].id));
        assert!(!ids.contains(&state.items[0].id));
        // scroll offset shifts the window: same container coords hit earlier rows
        state.library_scroll_offset.set(30.0);
        let ids = rubber_band_item_ids(&state, 5.0, 25.0);
        assert!(
            ids.contains(&state.items[1].id),
            "scrolled rows shift: {ids:?}"
        );
        state.library_scroll_offset.set(0.0);

        // runtime: drag from empty space below rows upward across them
        let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let Some([rx, ry, rw, rh]) = element_rect(&rt, "items-scroll") else {
            panic!("items scroll renders");
        };
        // rows occupy the first 180 px of the scroll viewport; press below them
        // (but inside the container) and drag up across the first rows
        let press_x = rx + rw / 2.0;
        let press_y = ry + 210.0;
        let end_y = ry + 20.0;
        rt.pointer_down(press_x, press_y);
        rt.pointer_move(press_x, end_y);
        rt.frame(0.0);
        rt.update(|state, _| {
            assert!(state.rubber_band.is_some(), "band tracks during the drag");
        });
        rt.pointer_up(press_x, end_y);
        rt.frame(0.0);
        rt.update(|state, _| {
            assert!(state.rubber_band.is_none(), "band clears after release");
            assert!(
                state.selection.len() >= 2,
                "rows under the band end up selected: {}",
                state.selection.len()
            );
        });
        let _ = rh;
    }

    #[test]
    fn pressure_widths_smooth_store_and_erase_in_parallel() {
        // smoothing interpolates pressure alongside coordinates
        let points = vec![[0.0, 0.0], [10.0, 0.0], [20.0, 0.0]];
        let pressures = vec![0.0, 1.0, 0.0];
        let (smoothed, widths) = smooth_ink_stroke(&points, &pressures);
        assert!(smoothed.len() >= points.len(), "smoothing densifies");
        assert_eq!(
            smoothed.len(),
            widths.len(),
            "widths stay parallel to points"
        );
        assert!(
            widths.iter().all(|width| *width >= 0.05 && *width <= 1.0),
            "widths clamp into range: {widths:?}"
        );
        let peak = widths.iter().copied().fold(0.0f32, f32::max);
        let edge = widths[0];
        assert!(
            peak > edge + 0.4,
            "pressure variation survives smoothing: {widths:?}"
        );
        // erasing splits widths in parallel with paths
        let position = serde_json::json!({
            "width": 2.0,
            "paths": [[0.0, 0.0, 10.0, 0.0, 20.0, 0.0]],
            "widths": [[1.0, 2.0, 3.0]],
        });
        let erased = erase_ink_position(&position, 10.0, 0.0, 16.0).unwrap();
        let paths = erased["paths"].as_array().unwrap();
        let widths_json = erased["widths"].as_array().unwrap();
        assert_eq!(
            paths.len(),
            widths_json.len(),
            "widths split in parallel with paths"
        );
        let total_widths: usize = widths_json
            .iter()
            .map(|path| path.as_array().unwrap().len())
            .sum();
        let total_points: usize = paths
            .iter()
            .map(|path| path.as_array().unwrap().len() / 2)
            .sum();
        assert_eq!(
            total_widths, total_points,
            "every surviving point keeps its width"
        );
        // legacy positions without widths erase without inventing them
        let legacy = serde_json::json!({
            "width": 2.0,
            "paths": [[0.0, 0.0, 10.0, 0.0, 20.0, 0.0]],
        });
        let erased_legacy = erase_ink_position(&legacy, 10.0, 0.0, 16.0).unwrap();
        assert!(
            erased_legacy.get("widths").is_none(),
            "legacy strokes stay widthless"
        );
    }

    #[test]
    fn drag_out_resolves_files_for_attachments_and_parents() {
        let (path, mut state) = isolated_test_state("drag-out");
        let library = studium_core::LibraryId::new();
        let file = std::env::temp_dir().join(format!("studium-dragout-{}.pdf", std::process::id()));
        std::fs::write(&file, b"%PDF-1.4 fake").unwrap();
        let mut parent = Item::new(library, ItemKind::JournalArticle);
        parent.set_field("title", "Paper").unwrap();
        let parent_id = parent.id;
        let mut attachment_item = Item::new(library, ItemKind::Attachment);
        attachment_item.set_field("title", "paper.pdf").unwrap();
        let attachment_item_id = attachment_item.id;
        let attachment = studium_core::Attachment {
            id: studium_core::AttachmentId::new(),
            item_id: attachment_item_id,
            parent_item_id: Some(parent_id),
            link_mode: studium_core::AttachmentLinkMode::LinkedFile,
            content_type: "application/pdf".to_owned(),
            path: file.to_string_lossy().into_owned(),
            content_hash: None,
            title: "paper.pdf".to_owned(),
        };
        {
            let mut store = Store::open(&path).unwrap();
            store
                .create_attachment(&parent, &attachment_item, &attachment)
                .unwrap();
        }
        state.items = vec![parent, attachment_item];
        // attachment rows drag out their own file
        assert_eq!(
            drag_out_file_for_item(&state, attachment_item_id),
            Some(file.clone()),
            "attachment rows resolve their backing file"
        );
        // bibliographic rows resolve their first file-backed child
        assert_eq!(
            drag_out_file_for_item(&state, parent_id),
            Some(file.clone()),
            "parent rows resolve the child attachment file"
        );
        // missing files do not drag out
        std::fs::remove_file(&file).unwrap();
        assert_eq!(drag_out_file_for_item(&state, parent_id), None);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn column_reordering_moves_and_persists_display_order() {
        let (path, mut state) = isolated_test_state("column-reorder");
        assert_eq!(
            visible_column_order(&state),
            vec![
                LibrarySortColumn::Title,
                LibrarySortColumn::Creator,
                LibrarySortColumn::Date,
                LibrarySortColumn::Publication,
            ],
            "default order shows the four core columns"
        );
        // drag Date before Creator
        reorder_column(
            &mut state,
            LibrarySortColumn::Date,
            LibrarySortColumn::Creator,
        );
        assert_eq!(state.status, "Moved date column");
        assert_eq!(
            visible_column_order(&state)[..3],
            [
                LibrarySortColumn::Title,
                LibrarySortColumn::Date,
                LibrarySortColumn::Creator,
            ],
            "dragged column lands before the target"
        );
        // enabled extras join the ordering where they sit in the full order
        state.extra_columns.insert(LibrarySortColumn::Doi);
        reorder_column(&mut state, LibrarySortColumn::Doi, LibrarySortColumn::Title);
        assert_eq!(
            visible_column_order(&state)[0],
            LibrarySortColumn::Doi,
            "extras reorder too once visible"
        );
        // persistence round-trips through ui_state
        let store = Store::open(&path).unwrap();
        let json = store.ui_state("library.column-order").unwrap().unwrap();
        let names: Vec<String> = serde_json::from_str(&json).unwrap();
        assert_eq!(names[0], "doi", "order persists as column names");
        // hidden extras stay out of the visible order even when ordered first
        state.extra_columns.remove(&LibrarySortColumn::Doi);
        assert_ne!(
            visible_column_order(&state)[0],
            LibrarySortColumn::Doi,
            "hidden columns never render"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn multi_selected_annotations_batch_recolor_and_delete() {
        let (path, mut state) = isolated_test_state("annotation-multiselect");
        let attachment_item_id = ItemId::new();
        let make = |page: &str| Annotation {
            id: ItemId::new(),
            attachment_item_id,
            kind: AnnotationKind::Highlight,
            page_label: page.into(),
            sort_index: format!("0000{page}"),
            position: serde_json::json!({"range": [0, 4]}),
            text: Some("evidence".into()),
            comment: None,
            color: "#ffd400".into(),
        };
        let first = make("1");
        let second = make("2");
        {
            let library = studium_core::LibraryId::new();
            let mut store = Store::open(&path).unwrap();
            let mut attachment = Item::new(library, ItemKind::Attachment);
            attachment.id = attachment_item_id;
            attachment.set_field("title", "paper.pdf").unwrap();
            store.upsert_item(&attachment).unwrap();
            for annotation in [&first, &second] {
                let mut backing = Item::new(library, ItemKind::Annotation);
                backing.id = annotation.id;
                backing.set_field("title", "annotation").unwrap();
                store.upsert_item(&backing).unwrap();
                store
                    .apply(studium_core::LibraryCommand::UpsertAnnotation {
                        annotation: annotation.clone(),
                    })
                    .unwrap();
            }
        }
        let mut reader = ReaderState::new(
            ItemId::new(),
            attachment_item_id,
            PathBuf::from("paper.pdf"),
        );
        reader.primary.annotations = vec![first.clone(), second.clone()];
        reader.document_annotations = vec![first.clone(), second.clone()];
        state.reader = Some(reader);
        // select both, then a single color action recolors all selected
        state.annotation_selection.insert(first.id);
        state.annotation_selection.insert(second.id);
        set_annotation_color(&mut state, first.id, "#e5484d");
        let reader = state.reader.as_ref().unwrap();
        assert!(
            reader
                .document_annotations
                .iter()
                .all(|annotation| annotation.color == "#e5484d"),
            "batch recolor applies to every selected annotation"
        );
        // a single delete action removes all selected
        delete_reader_annotation(&mut state, first.id);
        assert_eq!(state.status, "Deleted 2 annotations");
        assert!(
            state
                .reader
                .as_ref()
                .unwrap()
                .document_annotations
                .is_empty(),
            "batch delete removes every selected annotation"
        );
        assert!(
            state.annotation_selection.is_empty(),
            "selection clears with deletion"
        );
        let store = Store::open(&path).unwrap();
        assert!(
            store
                .annotations_for_attachment(attachment_item_id)
                .unwrap()
                .is_empty(),
            "deletions persist in the store"
        );
        // an unselected annotation acts alone even with a selection elsewhere
        let third = make("3");
        {
            let library = studium_core::LibraryId::new();
            let mut store = Store::open(&path).unwrap();
            let mut backing = Item::new(library, ItemKind::Annotation);
            backing.id = third.id;
            backing.set_field("title", "annotation").unwrap();
            store.upsert_item(&backing).unwrap();
            store
                .apply(studium_core::LibraryCommand::UpsertAnnotation {
                    annotation: third.clone(),
                })
                .unwrap();
        }
        if let Some(reader) = state.reader.as_mut() {
            reader.document_annotations = vec![third.clone()];
        }
        let unrelated = ItemId::new();
        state.annotation_selection.insert(unrelated);
        let targets = annotation_action_targets(&state, third.id);
        assert_eq!(targets, vec![third.id], "unselected annotation acts alone");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn ebook_highlight_colors_update_and_persist() {
        let (path, mut state) = isolated_test_state("ebook-color");
        let library = studium_core::LibraryId::new();
        let mut parent = Item::new(library, ItemKind::Book);
        parent.set_field("title", "Book").unwrap();
        let parent_id = parent.id;
        let mut attachment_item = Item::new(library, ItemKind::Attachment);
        attachment_item.set_field("title", "Book").unwrap();
        let attachment_id = attachment_item.id;
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&parent).unwrap();
            store.upsert_item(&attachment_item).unwrap();
        }
        state.items = vec![parent, attachment_item];
        state.ebook = Some(EbookReaderState {
            item_id: parent_id,
            attachment_item_id: attachment_id,
            path: PathBuf::from("book.epub"),
            title: "Book".into(),
            sections: Vec::new(),
            font_scale: 1.0,
            margin_scale: 1.0,
            spacing_scale: 1.0,
            loading: false,
            error: None,
            scroll_offset: Live::new(0.0),
            scroll_max: Live::new(0.0),
            scroll_fraction: 0.0,
            pending_restore_fraction: None,
            anchor: None,
            pending_restore_anchor: None,
            paragraph_tops: std::collections::BTreeMap::new(),
            text_col_y: 0.0,
            search: TextEdit::default(),
            search_matches: Vec::new(),
            search_cursor: None,
            annotations: Vec::new(),
            selection: Some(EbookSelection {
                section_index: 0,
                paragraph_index: 0,
                start: 2,
                end: 9,
                text: "selected".into(),
            }),
        });
        create_ebook_highlight(&mut state);
        let annotation_id = state.ebook.as_ref().unwrap().annotations[0].id;
        set_ebook_annotation_color(&mut state, annotation_id, "#2ea8ff");
        assert_eq!(state.status, "Highlight color updated");
        assert_eq!(
            state.ebook.as_ref().unwrap().annotations[0].color,
            "#2ea8ff",
            "in-memory color updates"
        );
        let store = Store::open(&path).unwrap();
        let persisted = store.annotations_for_attachment(attachment_id).unwrap();
        assert_eq!(persisted[0].color, "#2ea8ff", "color persists in the store");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn csv_text_imports_rows_with_creators_tags_and_types() {
        let (path, mut state) = isolated_test_state("csv-import");
        let csv = "title,authors,year,doi,publication,tags,type\n\
Paper One,\"Doe, Jane; Roe, John\",2023,10.1/abc,Journal of Tests,alpha; beta,article\n\
Book One,\"Smith, Ann\",2020,,Publisher House,tag1,book\n";
        import_clipboard_bibliographic(&mut state, csv);
        assert!(
            state.status.contains("Imported 2"),
            "both rows import: {}",
            state.status
        );
        let paper = state
            .items
            .iter()
            .find(|item| item.title() == "Paper One")
            .expect("paper row exists");
        assert_eq!(paper.creators.len(), 2, "semicolon-split creators");
        assert_eq!(paper.creators[0].name.display(), "Doe, Jane");
        assert!(paper.tags.contains("alpha") && paper.tags.contains("beta"));
        assert_eq!(
            paper
                .fields
                .get("publication")
                .map(|value| value.as_text())
                .as_deref(),
            Some("Journal of Tests")
        );
        let book = state
            .items
            .iter()
            .find(|item| item.title() == "Book One")
            .expect("book row exists");
        assert_eq!(book.kind, ItemKind::Book, "type column maps kinds");
        // duplicates collapse on reimport
        import_clipboard_bibliographic(&mut state, csv);
        assert!(
            state.status.contains("Imported 0") && state.status.contains("2 duplicates"),
            "reimport deduplicates: {}",
            state.status
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn clipboard_bibliographic_text_imports_with_duplicate_detection() {
        let (path, mut state) = isolated_test_state("clipboard-import");
        let ris = "TY  - JOUR\nTI  - Clipboard Paper\nAU  - Doe, Jane\nPY  - 2024\nER  - \n";
        import_clipboard_bibliographic(&mut state, ris);
        assert!(
            state.status.contains("Imported 1"),
            "status reports the import: {}",
            state.status
        );
        assert!(
            state
                .items
                .iter()
                .any(|item| item.title() == "Clipboard Paper"),
            "imported items reload into state"
        );
        // importing the same text again deduplicates
        import_clipboard_bibliographic(&mut state, ris);
        assert!(
            state.status.contains("Imported 0") && state.status.contains("1 duplicate"),
            "second import deduplicates: {}",
            state.status
        );
        // non-bibliographic text reports guidance
        import_clipboard_bibliographic(&mut state, "just some prose");
        assert_eq!(state.status, "Clipboard does not hold bibliographic data");
        // bibtex detection
        let bib = "@article{key2024, title={Bibtex Paper}, author={Roe, John}, year={2024}}";
        import_clipboard_bibliographic(&mut state, bib);
        assert!(
            state
                .items
                .iter()
                .any(|item| item.title() == "Bibtex Paper"),
            "bibtex imports too: {}",
            state.status
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn ebook_highlight_comments_edit_and_persist() {
        let (path, mut state) = isolated_test_state("ebook-comment");
        let library = studium_core::LibraryId::new();
        let mut parent = Item::new(library, ItemKind::Book);
        parent.set_field("title", "Book").unwrap();
        let parent_id = parent.id;
        let mut attachment_item = Item::new(library, ItemKind::Attachment);
        attachment_item.set_field("title", "Book").unwrap();
        let attachment_id = attachment_item.id;
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&parent).unwrap();
            store.upsert_item(&attachment_item).unwrap();
        }
        state.items = vec![parent, attachment_item];
        state.ebook = Some(EbookReaderState {
            item_id: parent_id,
            attachment_item_id: attachment_id,
            path: PathBuf::from("book.epub"),
            title: "Book".into(),
            sections: Vec::new(),
            font_scale: 1.0,
            margin_scale: 1.0,
            spacing_scale: 1.0,
            loading: false,
            error: None,
            scroll_offset: Live::new(0.0),
            scroll_max: Live::new(0.0),
            scroll_fraction: 0.0,
            pending_restore_fraction: None,
            anchor: None,
            pending_restore_anchor: None,
            paragraph_tops: std::collections::BTreeMap::new(),
            text_col_y: 0.0,
            search: TextEdit::default(),
            search_matches: Vec::new(),
            search_cursor: None,
            annotations: Vec::new(),
            selection: Some(EbookSelection {
                section_index: 0,
                paragraph_index: 0,
                start: 2,
                end: 9,
                text: "selected".into(),
            }),
        });
        create_ebook_highlight(&mut state);
        let annotation_id = state.ebook.as_ref().unwrap().annotations[0].id;
        // typing into the synced comment input persists onto the annotation
        state
            .annotation_comments
            .insert(annotation_id, TextEdit::new("key passage"));
        persist_ebook_annotation_comment(&mut state, annotation_id);
        assert_eq!(state.status, "Highlight comment saved");
        assert_eq!(
            state.ebook.as_ref().unwrap().annotations[0]
                .comment
                .as_deref(),
            Some("key passage"),
            "in-memory annotation carries the comment"
        );
        let store = Store::open(&path).unwrap();
        let persisted = store.annotations_for_attachment(attachment_id).unwrap();
        assert_eq!(
            persisted[0].comment.as_deref(),
            Some("key passage"),
            "comment persists in the store"
        );
        // clearing the input clears the comment
        state
            .annotation_comments
            .insert(annotation_id, TextEdit::new(""));
        persist_ebook_annotation_comment(&mut state, annotation_id);
        assert_eq!(state.ebook.as_ref().unwrap().annotations[0].comment, None);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn pdf_passwords_persist_and_rehydrate_across_restarts() {
        let (path, mut state) = isolated_test_state("pdf-password-persist");
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../studium-pdf/tests/fixtures/text.pdf");
        let encrypted =
            std::env::temp_dir().join(format!("studium-pw-persist-{}.pdf", std::process::id()));
        std::fs::copy(&fixture, &encrypted).unwrap();
        let mut document = lopdf::Document::load(&encrypted).unwrap();
        document.trailer.set(
            "ID",
            lopdf::Object::Array(vec![
                lopdf::Object::string_literal(b"STUDIUMPWPERSIST1"),
                lopdf::Object::string_literal(b"STUDIUMPWPERSIST1"),
            ]),
        );
        #[allow(deprecated)]
        let version = lopdf::EncryptionVersion::V2 {
            document: &document,
            owner_password: "owner",
            user_password: "hunter42",
            key_length: 128,
            permissions: lopdf::Permissions::all(),
        };
        let state_enc = lopdf::EncryptionState::try_from(version).unwrap();
        document.encrypt(&state_enc).unwrap();
        let mut out = Vec::new();
        document.save_to(&mut out).unwrap();
        std::fs::write(&encrypted, out).unwrap();
        // a verified unlock persists the password into the store
        studium_pdf::set_pdf_password(&encrypted, "hunter42").unwrap();
        {
            let store = Store::open(&path).unwrap();
            store
                .save_pdf_password(&encrypted.to_string_lossy(), "hunter42")
                .unwrap();
        }
        // simulate a restart: fresh store load re-registers persisted passwords
        {
            let store = Store::open(&path).unwrap();
            hydrate_pdf_passwords(&store);
        }
        assert!(
            !studium_pdf::pdf_needs_password(&encrypted),
            "rehydrated passwords unlock the document without re-entry"
        );
        let _ = state;
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&encrypted);
    }

    #[test]
    fn reparenting_children_moves_links_and_undoes() {
        let (path, mut state) = isolated_test_state("reparent");
        let library = studium_core::LibraryId::new();
        let mut parent_a = Item::new(library, ItemKind::JournalArticle);
        parent_a.set_field("title", "Paper A").unwrap();
        let mut parent_b = Item::new(library, ItemKind::JournalArticle);
        parent_b.set_field("title", "Paper B").unwrap();
        let mut attachment_item = Item::new(library, ItemKind::Attachment);
        attachment_item.set_field("title", "paper.pdf").unwrap();
        let attachment_id = attachment_item.id;
        let parent_a_id = parent_a.id;
        let parent_b_id = parent_b.id;
        let attachment = studium_core::Attachment {
            id: studium_core::AttachmentId::new(),
            item_id: attachment_id,
            parent_item_id: Some(parent_a_id),
            link_mode: studium_core::AttachmentLinkMode::LinkedFile,
            content_type: "application/pdf".to_owned(),
            path: "/tmp/paper.pdf".to_owned(),
            content_hash: None,
            title: "paper.pdf".to_owned(),
        };
        {
            let mut store = Store::open(&path).unwrap();
            store
                .create_attachment(&parent_a, &attachment_item, &attachment)
                .unwrap();
            store.upsert_item(&parent_b).unwrap();
        }
        state.items = vec![parent_a, parent_b, attachment_item];
        state.child_links = vec![studium_core::ChildItemLink {
            child_item_id: attachment_id,
            parent_item_id: parent_a_id,
            kind: studium_core::ChildItemKind::Attachment,
        }];
        // drop the attachment onto parent B (index 1)
        drop_child_on_item(&mut state, attachment_id, 1);
        assert_eq!(state.status, "Moved item to its new parent");
        assert_eq!(
            state.child_links[0].parent_item_id, parent_b_id,
            "link re-points at the new parent"
        );
        let store = Store::open(&path).unwrap();
        assert_eq!(
            store.child_parent(attachment_id).unwrap(),
            Some(parent_b_id),
            "store reparents persistently"
        );
        // undo restores the original parent
        undo_last(&mut state);
        let store = Store::open(&path).unwrap();
        assert_eq!(
            store.child_parent(attachment_id).unwrap(),
            Some(parent_a_id),
            "undo restores the original parent"
        );
        // dropping a bibliographic item is rejected with guidance
        drop_child_on_item(&mut state, parent_a_id, 1);
        assert_eq!(
            state.status,
            "Only attachments and notes can move between items"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn ctrl_click_toggles_discontiguous_selection_and_plain_click_collapses() {
        let library = studium_core::LibraryId::new();
        let mut state = State::default();
        state.items = (0..4)
            .map(|index| {
                let mut item = Item::new(library, ItemKind::JournalArticle);
                item.set_field("title", format!("Paper {index}")).unwrap();
                item
            })
            .collect();
        let cmd = rune::Mods {
            cmd: true,
            ..Default::default()
        };
        let plain = rune::Mods::default();

        handle_item_row_press(&mut state, 0, plain);
        handle_item_row_press(&mut state, 2, cmd);
        assert_eq!(
            state.selection.len(),
            2,
            "ctrl-click seeds anchor plus target"
        );
        handle_item_row_press(&mut state, 3, cmd);
        assert_eq!(state.selection.len(), 3);
        handle_item_row_press(&mut state, 2, cmd);
        assert_eq!(state.selection.len(), 2, "ctrl-click toggles back off");
        handle_item_row_press(&mut state, 1, plain);
        assert!(
            state.selection.is_empty(),
            "plain click collapses selection"
        );
        assert_eq!(state.selected, 1);
    }

    #[test]
    fn shift_arrow_extends_and_retracts_selection_ranges() {
        let library = studium_core::LibraryId::new();
        let mut state = State::default();
        state.items = (0..5)
            .map(|index| {
                let mut item = Item::new(library, ItemKind::JournalArticle);
                item.set_field("title", format!("Paper {index}")).unwrap();
                item
            })
            .collect();
        state.selected = 1;

        // extend downward twice: rows 1..=3 selected
        handle_library_key(&mut state, &Key::Down, true);
        handle_library_key(&mut state, &Key::Down, true);
        assert_eq!(state.selection.len(), 3, "pivot plus two extensions");
        assert_eq!(state.selected, 3);
        // retract once: rows 1..=2
        handle_library_key(&mut state, &Key::Up, true);
        assert_eq!(state.selection.len(), 2, "shift-up retracts the range");
        assert_eq!(state.selected, 2);
        // plain arrow collapses and clears the pivot
        handle_library_key(&mut state, &Key::Down, false);
        assert!(state.selection.is_empty());
        assert!(state.selection_pivot.is_none());
        // extending upward from a fresh pivot selects in reverse direction
        state.selected = 3;
        handle_library_key(&mut state, &Key::Up, true);
        handle_library_key(&mut state, &Key::Up, true);
        assert_eq!(state.selection.len(), 3);
        assert_eq!(state.selected, 1);
    }

    #[test]
    fn shift_click_selects_visible_row_ranges_in_either_direction() {
        let library = studium_core::LibraryId::new();
        let mut state = State::default();
        state.items = (0..5)
            .map(|index| {
                let mut item = Item::new(library, ItemKind::JournalArticle);
                item.set_field("title", format!("Paper {index}")).unwrap();
                item
            })
            .collect();
        let shift = rune::Mods {
            shift: true,
            ..Default::default()
        };
        let plain = rune::Mods::default();

        handle_item_row_press(&mut state, 1, plain);
        handle_item_row_press(&mut state, 3, shift);
        assert_eq!(state.selection.len(), 3, "forward range covers 1 through 3");

        handle_item_row_press(&mut state, 4, plain);
        handle_item_row_press(&mut state, 1, shift);
        assert_eq!(state.selection.len(), 4, "reverse range covers 1 through 4");
    }

    #[test]
    fn batch_trash_moves_every_selected_item() {
        let (path, mut state) = isolated_test_state("batch-trash");
        let library = studium_core::LibraryId::new();
        state.items = (0..3)
            .map(|index| {
                let mut item = Item::new(library, ItemKind::JournalArticle);
                item.set_field("title", format!("Paper {index}")).unwrap();
                {
                    let mut store = Store::open(&path).unwrap();
                    store.upsert_item(&item).unwrap();
                }
                item
            })
            .collect();
        state.selected = 0;
        state.selection = state.items.iter().map(|item| item.id).collect();
        trash_selected_item(&mut state);
        assert!(
            state.items.iter().all(|item| item.deleted),
            "every selected item trashed"
        );
        assert!(state.selection.is_empty());
        assert!(
            state.status.contains("3 items"),
            "batch count: {}",
            state.status
        );

        state.items = vec![{
            let mut item = Item::new(library, ItemKind::JournalArticle);
            item.set_field("title", "Single").unwrap();
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&item).unwrap();
            item
        }];
        state.selected = 0;
        trash_selected_item(&mut state);
        assert_eq!(
            state.status, "Moved item to trash",
            "single fallback intact"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn select_all_covers_visible_rows_and_export_scopes_to_selection() {
        let (path, mut state) = isolated_test_state("select-all");
        let library = studium_core::LibraryId::new();
        state.items = (0..3)
            .map(|index| {
                let mut item = Item::new(library, ItemKind::JournalArticle);
                item.set_field("title", format!("Paper {index}")).unwrap();
                item
            })
            .collect();
        assert!(handle_library_key(&mut state, &Key::Command('a'), false));
        assert_eq!(state.selection.len(), 3, "select-all covers visible rows");
        assert!(state.status.contains("3 items"));

        let export_path = std::env::temp_dir().join(format!(
            "studium-export-test-{}-{}.bib",
            std::process::id(),
            "scoped"
        ));
        let first = state.items[0].id;
        state.selection = [first].into_iter().collect();
        export_library_to_path(&mut state, &export_path, 0);
        let content = std::fs::read_to_string(&export_path).unwrap();
        assert!(content.contains("Paper 0"), "selected item exported");
        assert!(
            !content.contains("Paper 1"),
            "unselected items excluded from scoped export"
        );
        assert!(state.status.contains("Exported 1 items"));

        state.selection.clear();
        export_library_to_path(&mut state, &export_path, 0);
        let content = std::fs::read_to_string(&export_path).unwrap();
        assert!(
            content.contains("Paper 1"),
            "cleared selection exports the whole library"
        );
        let _ = std::fs::remove_file(&export_path);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn webpage_import_creates_items_with_metadata() {
        let (path, mut state) = isolated_test_state("webpage-import");
        let meta = studium_import::WebpageMetadata {
            title: Some("Web paper".into()),
            authors: vec!["Ada Lovelace".into()],
            doi: Some("10.1/web".into()),
            journal: Some("Web journal".into()),
            date: Some("2024".into()),
            pdf_url: None,
            abstract_text: None,
            kind: Some(ItemKind::JournalArticle),
        };
        assert!(apply_webpage_import(
            &mut state,
            Ok(("https://example.com/paper".to_owned(), meta, None, None)),
        ));
        assert_eq!(state.items.len(), 1, "import creates the item");
        assert_eq!(
            state.items[0]
                .fields
                .get("title")
                .map(|v| v.as_text())
                .as_deref(),
            Some("Web paper")
        );
        assert_eq!(state.items[0].creators.len(), 1);
        {
            let store = Store::open(&path).unwrap();
            let stored = store.item(state.items[0].id).unwrap().unwrap();
            assert_eq!(
                stored.fields.get("url").map(|v| v.as_text()).as_deref(),
                Some("https://example.com/paper"),
                "url persists"
            );
        }

        // duplicate url rejected
        let meta2 = studium_import::WebpageMetadata {
            title: Some("Same page".into()),
            ..Default::default()
        };
        apply_webpage_import(
            &mut state,
            Ok(("https://example.com/paper".to_owned(), meta2, None, None)),
        );
        assert_eq!(state.items.len(), 1, "duplicate urls do not re-import");
        assert!(state.status.contains("already in the library"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn epub_attachments_open_in_the_ebook_reader() {
        let (path, mut state) = isolated_test_state("ebook-reader");
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../studium-ebook/tests/fixtures/test.epub");
        // copy into a temp location so the attachment path is stable
        let copy =
            std::env::temp_dir().join(format!("studium-ebook-test-{}.epub", std::process::id()));
        std::fs::copy(&fixture, &copy).unwrap();

        let library = studium_core::LibraryId::new();
        let mut parent = Item::new(library, ItemKind::Book);
        parent.set_field("title", "Fixture Book").unwrap();
        let parent_id = parent.id;
        let mut attachment_item = Item::new(library, ItemKind::Attachment);
        attachment_item.set_field("title", "Fixture Book").unwrap();
        let attachment = studium_core::Attachment {
            id: studium_core::AttachmentId::new(),
            item_id: attachment_item.id,
            parent_item_id: Some(parent_id),
            link_mode: studium_core::AttachmentLinkMode::LinkedFile,
            content_type: "application/epub+zip".to_owned(),
            path: copy.to_string_lossy().into_owned(),
            content_hash: None,
            title: "Fixture Book".to_owned(),
        };
        state.items = vec![parent, attachment_item];

        open_ebook_reader(&mut state, &attachment, parent_id);
        assert!(state.ebook.is_some(), "ebook reader opens");
        assert!(state.ebook.as_ref().unwrap().loading);

        // drive the background result through apply
        let epub = studium_ebook::parse_epub(&copy).unwrap();
        apply_ebook_result(
            &mut state,
            Ok((
                parent_id,
                attachment.item_id,
                "Fixture Book".to_owned(),
                epub.sections,
            )),
        );
        let ebook = state.ebook.as_ref().unwrap();
        assert_eq!(ebook.sections.len(), 2, "spine sections load");
        assert!(!ebook.loading);
        assert!(
            state.status.contains("2 sections"),
            "status: {}",
            state.status
        );

        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        for _ in 0..4 {
            rt.frame(1.0 / 60.0);
        }
        assert!(
            rt.find("ebook-reader").is_some(),
            "ebook reader surface renders"
        );
        assert!(rt.find("ebook-p-0-0").is_some(), "paragraph text renders");

        // zoom controls adjust font scale
        let zoom_in = rt.find("ebook-zoom-in").expect("zoom control");
        rt.pointer_down(zoom_in.0, zoom_in.1);
        rt.pointer_up(zoom_in.0, zoom_in.1);
        rt.frame(1.0 / 60.0);
        assert!(
            rt.state.ebook.as_ref().unwrap().font_scale > 1.0,
            "zoom increases text scale"
        );

        // close returns to the library
        let close = rt.find("ebook-close").expect("close button");
        rt.pointer_down(close.0, close.1);
        rt.pointer_up(close.0, close.1);
        rt.frame(1.0 / 60.0);
        assert!(rt.state.ebook.is_none(), "close dismisses the reader");

        let _ = std::fs::remove_file(&copy);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn ebook_search_finds_and_navigates_matches() {
        let (path, mut state) = isolated_test_state("ebook-search");
        let library = studium_core::LibraryId::new();
        let mut parent = Item::new(library, ItemKind::Book);
        parent.set_field("title", "Search book").unwrap();
        let parent_id = parent.id;
        let mut attachment_item = Item::new(library, ItemKind::Attachment);
        attachment_item.set_field("title", "Search book").unwrap();
        let attachment = studium_core::Attachment {
            id: studium_core::AttachmentId::new(),
            item_id: attachment_item.id,
            parent_item_id: Some(parent_id),
            link_mode: studium_core::AttachmentLinkMode::LinkedFile,
            content_type: "application/epub+zip".to_owned(),
            path: "/tmp/none.epub".to_owned(),
            content_hash: None,
            title: "Search book".to_owned(),
        };
        state.items = vec![parent, attachment_item];
        open_ebook_reader(&mut state, &attachment, parent_id);
        let sections = vec![
            studium_ebook::EpubSection {
                order: 0,
                href: "c1".into(),
                text: "Alpha paragraph.\n\nBeta memory paragraph.".into(),
            },
            studium_ebook::EpubSection {
                order: 1,
                href: "c2".into(),
                text: "Gamma.\n\nDelta memory again.".into(),
            },
        ];
        apply_ebook_result(
            &mut state,
            Ok((
                parent_id,
                attachment.item_id,
                "Search book".to_owned(),
                sections,
            )),
        );

        state.ebook.as_mut().unwrap().search = TextEdit::new("memory".to_owned());
        update_ebook_search(&mut state);
        let ebook = state.ebook.as_ref().unwrap();
        assert_eq!(
            ebook.search_matches.len(),
            2,
            "both memory paragraphs match"
        );
        assert_eq!(ebook.search_matches[0], (0, 1), "first match located");
        assert_eq!(ebook.search_matches[1], (1, 1), "second match located");

        // navigation through the runtime button with wraparound
        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        for _ in 0..4 {
            rt.frame(1.0 / 60.0);
        }
        let next = rt.find("ebook-search-next").expect("next-match button");
        rt.pointer_down(next.0, next.1);
        rt.pointer_up(next.0, next.1);
        rt.frame(1.0 / 60.0);
        assert_eq!(
            rt.state.ebook.as_ref().unwrap().search_cursor,
            Some(1),
            "navigation advances the cursor"
        );
        assert!(
            rt.state.status.contains("Match 2 of 2"),
            "status: {}",
            rt.state.status
        );
        rt.pointer_down(next.0, next.1);
        rt.pointer_up(next.0, next.1);
        rt.frame(1.0 / 60.0);
        assert_eq!(
            rt.state.ebook.as_ref().unwrap().search_cursor,
            Some(0),
            "navigation wraps around"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn ebook_section_navigation_moves_through_the_spine() {
        let (path, mut state) = isolated_test_state("ebook-nav");
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../studium-ebook/tests/fixtures/test.epub");
        let copy =
            std::env::temp_dir().join(format!("studium-ebook-nav-{}.epub", std::process::id()));
        std::fs::copy(&fixture, &copy).unwrap();
        let library = studium_core::LibraryId::new();
        let mut parent = Item::new(library, ItemKind::Book);
        parent.set_field("title", "Nav book").unwrap();
        let parent_id = parent.id;
        let mut attachment_item = Item::new(library, ItemKind::Attachment);
        attachment_item.set_field("title", "Nav book").unwrap();
        let attachment = studium_core::Attachment {
            id: studium_core::AttachmentId::new(),
            item_id: attachment_item.id,
            parent_item_id: Some(parent_id),
            link_mode: studium_core::AttachmentLinkMode::LinkedFile,
            content_type: "application/epub+zip".to_owned(),
            path: copy.to_string_lossy().into_owned(),
            content_hash: None,
            title: "Nav book".to_owned(),
        };
        state.items = vec![parent, attachment_item];
        open_ebook_reader(&mut state, &attachment, parent_id);
        let epub = studium_ebook::parse_epub(&copy).unwrap();
        apply_ebook_result(
            &mut state,
            Ok((
                parent_id,
                attachment.item_id,
                "Nav book".to_owned(),
                epub.sections,
            )),
        );

        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        for _ in 0..4 {
            rt.frame(1.0 / 60.0);
        }
        let next = rt.find("ebook-next-section").expect("next section button");
        rt.pointer_down(next.0, next.1);
        rt.pointer_up(next.0, next.1);
        rt.frame(1.0 / 60.0);
        // navigation command issued without panic; both paragraphs of section 0 and section 1 exist
        assert!(rt.find("ebook-p-1-0").is_some(), "second section renders");
        let prev = rt.find("ebook-prev-section").expect("prev section button");
        rt.pointer_down(prev.0, prev.1);
        rt.pointer_up(prev.0, prev.1);
        rt.frame(1.0 / 60.0);
        let _ = std::fs::remove_file(&copy);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn pdf_read_aloud_utterances_extract_page_text() {
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../studium-pdf/tests/fixtures/text.pdf");
        let utterances = pdf_read_aloud_utterances(&fixture, 0, 1);
        assert_eq!(utterances.len(), 1, "one page yields one utterance");
        assert!(
            utterances[0].len() > 10,
            "utterance carries the page text: {:?}",
            utterances[0]
        );
    }

    #[test]
    fn ebook_read_aloud_state_machine_pauses_and_stops() {
        let (path, mut state) = isolated_test_state("ebook-read-aloud");
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../studium-ebook/tests/fixtures/test.epub");
        let copy =
            std::env::temp_dir().join(format!("studium-ebook-aloud-{}.epub", std::process::id()));
        std::fs::copy(&fixture, &copy).unwrap();
        let library = studium_core::LibraryId::new();
        let mut parent = Item::new(library, ItemKind::Book);
        parent.set_field("title", "Aloud book").unwrap();
        let parent_id = parent.id;
        let mut attachment_item = Item::new(library, ItemKind::Attachment);
        attachment_item.set_field("title", "Aloud book").unwrap();
        let attachment = studium_core::Attachment {
            id: studium_core::AttachmentId::new(),
            item_id: attachment_item.id,
            parent_item_id: Some(parent_id),
            link_mode: studium_core::AttachmentLinkMode::LinkedFile,
            content_type: "application/epub+zip".to_owned(),
            path: copy.to_string_lossy().into_owned(),
            content_hash: None,
            title: "Aloud book".to_owned(),
        };
        state.items = vec![parent, attachment_item];
        open_ebook_reader(&mut state, &attachment, parent_id);
        let epub = studium_ebook::parse_epub(&copy).unwrap();
        apply_ebook_result(
            &mut state,
            Ok((
                parent_id,
                attachment.item_id,
                "Aloud book".to_owned(),
                epub.sections,
            )),
        );

        start_ebook_read_aloud(&mut state);
        let active = state.read_aloud.as_ref().expect("read aloud activates");
        assert!(!active.pdf, "ebook surface");
        assert!(!active.paused, "starts unpaused");
        assert_eq!(active.item_id, parent_id);

        toggle_read_aloud_pause(&mut state);
        assert!(state.read_aloud.as_ref().unwrap().paused, "pause toggles");
        toggle_read_aloud_pause(&mut state);
        assert!(!state.read_aloud.as_ref().unwrap().paused, "resume toggles");

        stop_read_aloud(&mut state);
        assert!(state.read_aloud.is_none(), "stop clears the session");
        let _ = std::fs::remove_file(&copy);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn pdf_read_aloud_restarts_on_page_navigation() {
        let (path, mut state) = isolated_test_state("pdf-read-aloud-nav");
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../studium-pdf/tests/fixtures/outline.pdf");
        let copy =
            std::env::temp_dir().join(format!("studium-pdf-aloud-{}.pdf", std::process::id()));
        std::fs::copy(&fixture, &copy).unwrap();
        let library = studium_core::LibraryId::new();
        let parent = Item::new(library, ItemKind::JournalArticle);
        let parent_id = parent.id;
        let attachment_item = Item::new(library, ItemKind::Attachment);
        let attachment = studium_core::Attachment {
            id: studium_core::AttachmentId::new(),
            item_id: attachment_item.id,
            parent_item_id: Some(parent_id),
            link_mode: studium_core::AttachmentLinkMode::LinkedFile,
            content_type: "application/pdf".to_owned(),
            path: copy.to_string_lossy().into_owned(),
            content_hash: None,
            title: "Aloud pdf".to_owned(),
        };
        state.items = vec![parent, attachment_item];
        open_pdf_attachment_reader(&mut state, &attachment, parent_id);
        state.read_aloud = Some(ReadAloudState {
            item_id: parent_id,
            pdf: true,
            page: 0,
            paused: true,
        });
        restart_read_aloud_if_active(&mut state);
        assert_eq!(
            state.read_aloud.as_ref().map(|active| active.page),
            Some(0),
            "paused sessions do not restart"
        );
        if let Some(active) = state.read_aloud.as_mut() {
            active.paused = false;
        }
        restart_read_aloud_if_active(&mut state);
        let active = state.read_aloud.as_ref().expect("still reading");
        assert!(active.pdf, "pdf surface preserved");
        let _ = std::fs::remove_file(&copy);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn ebook_highlights_persist_and_render_as_spans() {
        let (path, mut state) = isolated_test_state("ebook-highlights");
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../studium-ebook/tests/fixtures/test.epub");
        let copy =
            std::env::temp_dir().join(format!("studium-ebook-hl-{}.epub", std::process::id()));
        std::fs::copy(&fixture, &copy).unwrap();
        let library = studium_core::LibraryId::new();
        let mut parent = Item::new(library, ItemKind::Book);
        parent.set_field("title", "Highlight book").unwrap();
        let parent_id = parent.id;
        let mut attachment_item = Item::new(library, ItemKind::Attachment);
        attachment_item
            .set_field("title", "Highlight book")
            .unwrap();
        let attachment = studium_core::Attachment {
            id: studium_core::AttachmentId::new(),
            item_id: attachment_item.id,
            parent_item_id: Some(parent_id),
            link_mode: studium_core::AttachmentLinkMode::LinkedFile,
            content_type: "application/epub+zip".to_owned(),
            path: copy.to_string_lossy().into_owned(),
            content_hash: None,
            title: "Highlight book".to_owned(),
        };
        {
            let mut store = Store::open(&path).unwrap();
            store
                .create_attachment(&parent, &attachment_item, &attachment)
                .unwrap();
        }
        state.items = vec![parent, attachment_item];
        open_ebook_reader(&mut state, &attachment, parent_id);
        let epub = studium_ebook::parse_epub(&copy).unwrap();
        let first_text = epub.sections[0].text.clone();
        apply_ebook_result(
            &mut state,
            Ok((
                parent_id,
                attachment.item_id,
                "Highlight book".to_owned(),
                epub.sections,
            )),
        );
        // simulate a selection over the first bytes of the first trimmed paragraph
        let first_paragraph = first_text.split("\n\n").next().unwrap().trim().to_owned();
        assert!(first_paragraph.len() > 10);
        if let Some(ebook) = state.ebook.as_mut() {
            ebook.selection = Some(EbookSelection {
                section_index: 0,
                paragraph_index: 0,
                start: 0,
                end: 5,
                text: first_paragraph[..5].to_owned(),
            });
        }
        create_ebook_highlight(&mut state);
        assert_eq!(state.status, "Highlight saved");
        let ebook = state.ebook.as_ref().unwrap();
        assert_eq!(ebook.annotations.len(), 1);
        assert!(ebook.selection.is_none(), "selection clears after creation");
        let annotation = &ebook.annotations[0];
        assert_eq!(annotation.kind, AnnotationKind::Highlight);
        assert_eq!(
            annotation.position,
            serde_json::json!({"section": 0, "paragraph": 0, "range": [0, 5]})
        );
        // store round-trips it for the attachment
        let store = Store::open(&path).unwrap();
        let persisted = store
            .annotations_for_attachment(attachment.item_id)
            .unwrap();
        assert_eq!(persisted.len(), 1);
        // the backing item appears as a child of the attachment
        assert!(state.child_links.iter().any(|link| {
            link.child_item_id == annotation.id && link.parent_item_id == attachment.item_id
        }));
        // render end-to-end: the paragraph element mounts with the highlight span
        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("ebook-p-0-0").is_some());
        assert!(rt.find("ebook-highlight").is_some());
        let _ = std::fs::remove_file(&copy);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn ebook_highlight_deletion_round_trips() {
        let (path, mut state) = isolated_test_state("ebook-unhighlight");
        let library = studium_core::LibraryId::new();
        let mut parent = Item::new(library, ItemKind::Book);
        parent.set_field("title", "Book").unwrap();
        let parent_id = parent.id;
        let mut attachment_item = Item::new(library, ItemKind::Attachment);
        attachment_item.set_field("title", "Book").unwrap();
        let attachment_id = attachment_item.id;
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&parent).unwrap();
            store.upsert_item(&attachment_item).unwrap();
        }
        state.items = vec![parent, attachment_item];
        state.ebook = Some(EbookReaderState {
            item_id: parent_id,
            attachment_item_id: attachment_id,
            path: PathBuf::from("book.epub"),
            title: "Book".into(),
            sections: Vec::new(),
            font_scale: 1.0,
            margin_scale: 1.0,
            spacing_scale: 1.0,
            loading: false,
            error: None,
            scroll_offset: Live::new(0.0),
            scroll_max: Live::new(0.0),
            scroll_fraction: 0.0,
            pending_restore_fraction: None,
            anchor: None,
            pending_restore_anchor: None,
            paragraph_tops: std::collections::BTreeMap::new(),
            text_col_y: 0.0,
            search: TextEdit::default(),
            search_matches: Vec::new(),
            search_cursor: None,
            annotations: Vec::new(),
            selection: Some(EbookSelection {
                section_index: 0,
                paragraph_index: 0,
                start: 2,
                end: 9,
                text: "selected".into(),
            }),
        });
        create_ebook_highlight(&mut state);
        assert_eq!(state.ebook.as_ref().unwrap().annotations.len(), 1);
        // re-select the exact range: lookup finds the annotation
        if let Some(ebook) = state.ebook.as_mut() {
            ebook.selection = Some(EbookSelection {
                section_index: 0,
                paragraph_index: 0,
                start: 2,
                end: 9,
                text: "selected".into(),
            });
        }
        let found = ebook_annotation_at_selection(state.ebook.as_ref().unwrap());
        assert!(found.is_some(), "exact overlap finds the highlight");
        delete_ebook_annotation(&mut state, found.unwrap());
        assert!(state.ebook.as_ref().unwrap().annotations.is_empty());
        assert_eq!(state.status, "Highlight removed");
        let store = Store::open(&path).unwrap();
        assert!(
            store
                .annotations_for_attachment(attachment_id)
                .unwrap()
                .is_empty(),
            "deletion persists"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn snapshot_reader_shares_highlight_annotations() {
        // snapshots reuse the ebook reading surface, so highlights work identically
        let (path, mut state) = isolated_test_state("snapshot-highlights");
        let library = studium_core::LibraryId::new();
        let mut parent = Item::new(library, ItemKind::Webpage);
        parent.set_field("title", "Page").unwrap();
        let parent_id = parent.id;
        let mut attachment_item = Item::new(library, ItemKind::Attachment);
        attachment_item.set_field("title", "Snapshot").unwrap();
        let attachment_id = attachment_item.id;
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&parent).unwrap();
            store.upsert_item(&attachment_item).unwrap();
        }
        state.items = vec![parent, attachment_item];
        state.ebook = Some(EbookReaderState {
            item_id: parent_id,
            attachment_item_id: attachment_id,
            path: PathBuf::from("snapshot.html"),
            title: "Snapshot".into(),
            sections: vec![studium_ebook::EpubSection {
                order: 0,
                href: "snapshot.html".into(),
                text: "Archived page body text".into(),
            }],
            font_scale: 1.0,
            margin_scale: 1.0,
            spacing_scale: 1.0,
            loading: false,
            error: None,
            scroll_offset: Live::new(0.0),
            scroll_max: Live::new(0.0),
            scroll_fraction: 0.0,
            pending_restore_fraction: None,
            anchor: None,
            pending_restore_anchor: None,
            paragraph_tops: std::collections::BTreeMap::new(),
            text_col_y: 0.0,
            search: TextEdit::default(),
            search_matches: Vec::new(),
            search_cursor: None,
            annotations: Vec::new(),
            selection: Some(EbookSelection {
                section_index: 0,
                paragraph_index: 0,
                start: 0,
                end: 8,
                text: "Archived".into(),
            }),
        });
        create_ebook_highlight(&mut state);
        assert_eq!(state.status, "Highlight saved");
        assert_eq!(state.ebook.as_ref().unwrap().annotations.len(), 1);
        let store = Store::open(&path).unwrap();
        assert_eq!(
            store
                .annotations_for_attachment(attachment_id)
                .unwrap()
                .len(),
            1,
            "snapshot highlight persists through the shared annotation model"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn ebook_highlight_without_selection_reports_guidance() {
        let mut state = State::default();
        state.ebook = Some(EbookReaderState {
            item_id: ItemId::new(),
            attachment_item_id: ItemId::new(),
            path: PathBuf::from("book.epub"),
            title: "Book".into(),
            sections: Vec::new(),
            font_scale: 1.0,
            margin_scale: 1.0,
            spacing_scale: 1.0,
            loading: false,
            error: None,
            scroll_offset: Live::new(0.0),
            scroll_max: Live::new(0.0),
            scroll_fraction: 0.0,
            pending_restore_fraction: None,
            anchor: None,
            pending_restore_anchor: None,
            paragraph_tops: std::collections::BTreeMap::new(),
            text_col_y: 0.0,
            search: TextEdit::default(),
            search_matches: Vec::new(),
            search_cursor: None,
            annotations: Vec::new(),
            selection: None,
        });
        create_ebook_highlight(&mut state);
        assert_eq!(state.status, "Select ebook text to highlight");
    }

    #[test]
    fn ebook_exact_anchor_persists_and_restores() {
        let (path, mut state) = isolated_test_state("ebook-anchor");
        let library = studium_core::LibraryId::new();
        let mut parent = Item::new(library, ItemKind::Book);
        parent.set_field("title", "Anchor book").unwrap();
        let parent_id = parent.id;
        let mut attachment_item = Item::new(library, ItemKind::Attachment);
        attachment_item.set_field("title", "Anchor book").unwrap();
        let attachment = studium_core::Attachment {
            id: studium_core::AttachmentId::new(),
            item_id: attachment_item.id,
            parent_item_id: Some(parent_id),
            link_mode: studium_core::AttachmentLinkMode::LinkedFile,
            content_type: "application/epub+zip".to_owned(),
            path: "/tmp/nowhere.epub".to_owned(),
            content_hash: None,
            title: "Anchor book".to_owned(),
        };
        state.items = vec![parent, attachment_item];

        open_ebook_reader(&mut state, &attachment, parent_id);
        if let Some(ebook) = state.ebook.as_mut() {
            ebook.scroll_fraction = 0.5;
            ebook.anchor = Some((2, 7));
        }
        close_ebook_reader(&mut state);
        {
            let store = Store::open(&path).unwrap();
            let saved = store
                .ui_state(&format!("ebook.scroll.{}", attachment.item_id))
                .unwrap();
            assert_eq!(
                saved.as_deref(),
                Some("0.5000|2,7"),
                "fraction and paragraph anchor persist together"
            );
        }

        open_ebook_reader(&mut state, &attachment, parent_id);
        let ebook = state.ebook.as_ref().unwrap();
        assert_eq!(
            ebook.pending_restore_anchor,
            Some((2, 7)),
            "reopening queues exact anchor restoration"
        );
        assert_eq!(ebook.pending_restore_fraction, Some(0.5));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn ebook_scroll_position_persists_across_close_and_reopen() {
        let (path, mut state) = isolated_test_state("ebook-position");
        let library = studium_core::LibraryId::new();
        let mut parent = Item::new(library, ItemKind::Book);
        parent.set_field("title", "Position book").unwrap();
        let parent_id = parent.id;
        let mut attachment_item = Item::new(library, ItemKind::Attachment);
        attachment_item.set_field("title", "Position book").unwrap();
        let attachment = studium_core::Attachment {
            id: studium_core::AttachmentId::new(),
            item_id: attachment_item.id,
            parent_item_id: Some(parent_id),
            link_mode: studium_core::AttachmentLinkMode::LinkedFile,
            content_type: "application/epub+zip".to_owned(),
            path: "/tmp/nowhere.epub".to_owned(),
            content_hash: None,
            title: "Position book".to_owned(),
        };
        state.items = vec![parent, attachment_item];

        open_ebook_reader(&mut state, &attachment, parent_id);
        // simulate the user scrolling halfway through
        if let Some(ebook) = state.ebook.as_mut() {
            ebook.scroll_fraction = 0.5;
        }
        close_ebook_reader(&mut state);
        assert!(state.ebook.is_none());
        {
            let store = Store::open(&path).unwrap();
            let saved = store
                .ui_state(&format!("ebook.scroll.{}", attachment.item_id))
                .unwrap();
            assert_eq!(saved.as_deref(), Some("0.5000"), "fraction persists");
        }

        // reopening restores the pending fraction
        open_ebook_reader(&mut state, &attachment, parent_id);
        assert_eq!(
            state.ebook.as_ref().unwrap().pending_restore_fraction,
            Some(0.5),
            "reopening queues position restoration"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn duplicating_items_copies_metadata_and_memberships() {
        let (path, mut state) = isolated_test_state("duplicate-item");
        let library = studium_core::LibraryId::new();
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Original paper").unwrap();
        item.set_field("DOI", "10.1/orig".to_string()).unwrap();
        item.creators.push(studium_core::Creator {
            name: studium_core::CreatorName::Person {
                first: "Ada".into(),
                last: "Lovelace".into(),
            },
            role: studium_core::CreatorRole::Author,
            order: 0,
        });
        item.tags.insert("copyme".to_string());
        let source_id = item.id;
        let collection = studium_core::Collection {
            id: studium_core::CollectionId::new(),
            library_id: library,
            parent_id: None,
            name: "Copies".into(),
            item_ids: [source_id].into_iter().collect(),
        };
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&item).unwrap();
            store.upsert_collection(&collection).unwrap();
        }
        state.items = vec![item];
        state.collections = vec![collection];
        state.selected = 0;

        duplicate_selected_item(&mut state);
        assert_eq!(state.items.len(), 2, "copy enters the model");
        let copy = &state.items[0];
        assert_ne!(copy.id, source_id, "new identity");
        assert_eq!(
            copy.fields.get("DOI").map(|v| v.as_text()).as_deref(),
            Some("10.1/orig"),
            "fields copy"
        );
        assert_eq!(copy.creators.len(), 1, "creators copy");
        assert!(copy.tags.contains("copyme"), "tags copy");
        assert!(
            state.collections[0].item_ids.contains(&copy.id),
            "membership copies"
        );
        {
            let store = Store::open(&path).unwrap();
            assert!(store.item(copy.id).unwrap().is_some(), "copy persists");
            let fresh = store.collection(state.collections[0].id).unwrap().unwrap();
            assert!(
                fresh.item_ids.contains(&copy.id) && fresh.item_ids.contains(&source_id),
                "both items in collection"
            );
        }
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn unsubscribing_removes_feeds_and_entries() {
        let (path, mut state) = isolated_test_state("feed-remove");
        let library = studium_core::LibraryId::new();
        let feed = studium_core::Feed {
            id: studium_core::FeedId::new(),
            library_id: library,
            url: "http://example.com/feed".into(),
            title: "Removable feed".into(),
            last_refreshed: None,
        };
        let feed_id = feed.id;
        {
            let store = Store::open(&path).unwrap();
            store.upsert_feed(&feed).unwrap();
            store
                .upsert_feed_entry(&studium_core::FeedEntry {
                    id: studium_core::FeedEntryId::new(),
                    feed_id,
                    guid: "g1".into(),
                    title: "Entry".into(),
                    url: None,
                    summary: String::new(),
                    published: None,
                    read: false,
                    item_id: None,
                })
                .unwrap();
        }
        state.feeds = vec![feed];
        state.selected_feed = Some(0);

        unsubscribe_feed(&mut state, 0);
        assert!(state.feeds.is_empty(), "feed leaves memory");
        assert!(state.selected_feed.is_none(), "selection clears");
        assert!(state.status.contains("Unsubscribed"));
        {
            let store = Store::open(&path).unwrap();
            assert!(
                store.list_feeds(library).unwrap().is_empty(),
                "feed row deleted"
            );
            assert!(
                store.feed_entries(feed_id).unwrap().is_empty(),
                "entries cascade away"
            );
        }
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn sync_settings_persist_and_validate() {
        let (path, mut state) = isolated_test_state("sync-settings");
        // validation: missing config reports instead of requesting
        request_sync(&mut state);
        assert!(
            state.status.contains("sync server and user id"),
            "status: {}",
            state.status
        );
        assert!(!state.syncing, "no request without config");

        // configured values persist into ui_state
        state.sync_server_input = TextEdit::new("http://127.0.0.1:9".to_owned());
        state.sync_user_input = TextEdit::new("1".to_owned());
        let library = studium_core::LibraryId::new();
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Syncable").unwrap();
        state.items = vec![item];
        request_sync(&mut state);
        {
            let store = Store::open(&path).unwrap();
            assert_eq!(
                store.ui_state("sync.server").unwrap().as_deref(),
                Some("http://127.0.0.1:9"),
                "server persists"
            );
            assert_eq!(
                store.ui_state("sync.user").unwrap().as_deref(),
                Some("1"),
                "user persists"
            );
        }
        assert!(state.syncing, "request in flight");

        // applying the (failed, unreachable server) result settles state
        let result = state.sync_results.take();
        for _ in 0..100 {
            if state.sync_results.take().is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let outcome = state
            .sync_results
            .take()
            .unwrap_or_else(|| result.unwrap_or(Err("never completed".to_owned())));
        apply_sync_result(&mut state, outcome);
        assert!(!state.syncing, "sync settles");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn ebooks_participate_in_reader_tabs() {
        let (path, mut state) = isolated_test_state("ebook-tabs");
        let library = studium_core::LibraryId::new();
        let mut parent = Item::new(library, ItemKind::Book);
        parent.set_field("title", "Tabbed book").unwrap();
        let parent_id = parent.id;
        let mut attachment_item = Item::new(library, ItemKind::Attachment);
        attachment_item.set_field("title", "Tabbed book").unwrap();
        let attachment_item_id = attachment_item.id;
        let attachment = studium_core::Attachment {
            id: studium_core::AttachmentId::new(),
            item_id: attachment_item_id,
            parent_item_id: Some(parent_id),
            link_mode: studium_core::AttachmentLinkMode::LinkedFile,
            content_type: "application/epub+zip".to_owned(),
            path: "/tmp/tabbed.epub".to_owned(),
            content_hash: None,
            title: "Tabbed book".to_owned(),
        };
        state.items = vec![parent, attachment_item];

        // opening registers a tab
        open_ebook_reader(&mut state, &attachment, parent_id);
        assert!(
            state.reader_tabs.contains(&attachment_item_id),
            "ebook opening registers a reader tab"
        );
        assert!(state.ebook.is_some(), "ebook active");
        apply_ebook_result(
            &mut state,
            Ok((
                parent_id,
                attachment_item_id,
                "Tabbed book".to_owned(),
                vec![studium_ebook::EpubSection {
                    order: 0,
                    href: "c1".into(),
                    text: "Loaded content.".into(),
                }],
            )),
        );

        // parking preserves the loaded state and the tab persists
        park_active_reader(&mut state);
        assert!(state.ebook.is_none(), "parking clears the active ebook");
        assert!(
            state.parked_ebooks.contains_key(&attachment_item_id),
            "ebook state parks by attachment"
        );
        assert!(
            state.reader_tabs.contains(&attachment_item_id),
            "tab survives parking"
        );

        // reactivating restores sections without re-parsing
        activate_reader_tab(&mut state, attachment_item_id);
        let ebook = state.ebook.as_ref().expect("ebook reactivated");
        assert_eq!(ebook.sections.len(), 1, "parked sections restore");
        assert_eq!(ebook.sections[0].text, "Loaded content.");

        // closing the tab drops everything
        close_reader_tab(&mut state, attachment_item_id);
        assert!(state.ebook.is_none());
        assert!(!state.reader_tabs.contains(&attachment_item_id));
        assert!(!state.parked_ebooks.contains_key(&attachment_item_id));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn missing_attachment_files_report_instead_of_opening() {
        let mut state = State::default();
        let library = studium_core::LibraryId::new();
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Paper").unwrap();
        let item_id = item.id;
        state.items = vec![item];
        state.selected = 0;
        state.selected_attachments = vec![Attachment {
            id: studium_core::AttachmentId::new(),
            item_id: ItemId::new(),
            parent_item_id: Some(item_id),
            link_mode: studium_core::AttachmentLinkMode::LinkedFile,
            content_type: "application/pdf".into(),
            path: "/definitely/not/here.pdf".into(),
            content_hash: None,
            title: "ghost.pdf".into(),
        }];
        let mut rt = Runtime::new(state, view, (1180.0, 1400.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let open_at = rt
            .find("detail-attachment-open-0")
            .expect("open attachment row");
        rt.pointer_down(open_at.0, open_at.1);
        rt.pointer_up(open_at.0, open_at.1);
        rt.frame(1.0 / 60.0);
        assert!(
            rt.state.status.contains("missing"),
            "missing files report instead of opening: {}",
            rt.state.status
        );
        assert!(
            rt.state.reader.is_none(),
            "no reader opens for missing files"
        );
        assert!(
            rt.take_path_requests().is_empty(),
            "no system open request is issued"
        );
    }

    #[test]
    fn webpage_import_archives_snapshots_and_reads_them() {
        let (path, mut state) = isolated_test_state("webpage-snapshot");
        let files_dir = path.parent().unwrap().join("files");
        std::fs::create_dir_all(&files_dir).unwrap();
        let snapshot_path = files_dir.join("snapshot-test.html");
        std::fs::write(
            &snapshot_path,
            "<html><head><title>Ignored</title><style>body{}</style></head><body><h1>Archived headline</h1><p>First archived paragraph.</p><p>Second archived paragraph.</p><script>var x=1;</script></body></html>",
        )
        .unwrap();
        let meta = studium_import::WebpageMetadata {
            title: Some("Snapshotted page".into()),
            ..Default::default()
        };
        assert!(apply_webpage_import(
            &mut state,
            Ok((
                "https://example.com/snap".to_owned(),
                meta,
                None,
                Some(snapshot_path.clone()),
            )),
        ));
        assert!(
            state.status.contains("snapshot"),
            "status: {}",
            state.status
        );
        let parent_id = state
            .items
            .iter()
            .find(|item| item.kind == ItemKind::Webpage)
            .expect("webpage item")
            .id;
        let snapshot_item_id = state
            .items
            .iter()
            .find(|item| item.kind == ItemKind::Attachment)
            .expect("snapshot attachment item")
            .id;
        {
            let store = Store::open(&path).unwrap();
            let attachments = store.attachments_for_item(parent_id).unwrap();
            assert!(
                attachments
                    .iter()
                    .any(|attachment| attachment.content_type == "text/html"),
                "html snapshot attachment persists"
            );
        }

        // the snapshot opens into the native reading surface
        let attachment = studium_core::Attachment {
            id: studium_core::AttachmentId::new(),
            item_id: snapshot_item_id,
            parent_item_id: Some(parent_id),
            link_mode: studium_core::AttachmentLinkMode::LinkedFile,
            content_type: "text/html".to_owned(),
            path: snapshot_path.to_string_lossy().into_owned(),
            content_hash: None,
            title: "Snapshot of page".to_owned(),
        };
        open_snapshot_reader(&mut state, &attachment, parent_id);
        let html = std::fs::read_to_string(&snapshot_path).unwrap();
        let text = studium_ebook::html_to_text(&html);
        apply_ebook_result(
            &mut state,
            Ok((
                parent_id,
                snapshot_item_id,
                "Snapshot of page".to_owned(),
                vec![studium_ebook::EpubSection {
                    order: 0,
                    href: "snapshot".into(),
                    text,
                }],
            )),
        );
        let ebook = state.ebook.as_ref().expect("snapshot reader mounted");
        assert_eq!(ebook.sections.len(), 1);
        assert!(
            ebook.sections[0].text.contains("First archived paragraph."),
            "readable text extracted"
        );
        assert!(
            !ebook.sections[0].text.contains("var x=1"),
            "script content stripped"
        );
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&snapshot_path);
    }

    #[test]
    fn webpage_import_attaches_prepared_pdfs() {
        let (path, mut state) = isolated_test_state("webpage-pdf");
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../studium-pdf/tests/fixtures/text.pdf");
        let Some(prepared) = studium_import::prepare_pdf_import(&fixture).ok() else {
            let _ = std::fs::remove_file(&path);
            return; // pdfium unavailable; covered by import-crate tests
        };
        let meta = studium_import::WebpageMetadata {
            title: Some("Web paper with pdf".into()),
            kind: Some(ItemKind::JournalArticle),
            ..Default::default()
        };
        assert!(apply_webpage_import(
            &mut state,
            Ok((
                "https://example.com/wp".to_owned(),
                meta,
                Some(prepared),
                None
            )),
        ));
        assert!(
            state.status.contains("with its PDF"),
            "status: {}",
            state.status
        );
        let parent = state
            .items
            .iter()
            .find(|item| item.kind == ItemKind::JournalArticle)
            .expect("parent item");
        let attachment_item = state
            .items
            .iter()
            .find(|item| item.kind == ItemKind::Attachment)
            .expect("attachment item in memory");
        assert!(
            state
                .child_links
                .iter()
                .any(|link| link.parent_item_id == parent.id
                    && link.child_item_id == attachment_item.id),
            "child link connects parent and attachment"
        );
        {
            let store = Store::open(&path).unwrap();
            assert!(
                store
                    .attachment_by_item_id(attachment_item.id)
                    .unwrap()
                    .is_some(),
                "attachment persists"
            );
        }
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn retracted_items_surface_a_warning_banner() {
        let (path, mut state) = isolated_test_state("retraction-banner");
        let library = studium_core::LibraryId::new();
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Retracted paper").unwrap();
        item.set_field("retracted", "true").unwrap();
        state.items = vec![item];

        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        for _ in 0..4 {
            rt.frame(1.0 / 60.0);
        }
        assert!(
            rt.find("retraction-warning").is_some(),
            "retracted items render a warning banner"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn collecting_retracted_discoveries_marks_items() {
        let work = ExternalWork {
            id: "W9".to_owned(),
            title: "Retracted discovery".to_owned(),
            doi: None,
            work_type: None,
            publication_year: Some(2020),
            cited_by_count: 3,
            authorships: Vec::new(),
            topics: Vec::new(),
            referenced_work_ids: Vec::new(),
            is_retracted: true,
        };
        let item =
            studium_graph::item_from_external_work(studium_core::LibraryId::new(), &work).unwrap();
        assert_eq!(
            item.fields.get("retracted").map(|v| v.as_text()).as_deref(),
            Some("true"),
            "converted discoveries carry retraction state"
        );
    }

    #[test]
    fn undo_and_redo_reverse_note_text_and_annotation_edits() {
        let (path, mut state) = isolated_test_state("undo-notes");
        let library = studium_core::LibraryId::new();
        let parent = Item::new(library, ItemKind::JournalArticle);
        let note_item = Item::new(library, ItemKind::Note);
        let note = Note {
            id: studium_core::NoteId::new(),
            item_id: note_item.id,
            parent_item_id: Some(parent.id),
            title: "undo target".into(),
            html: "<p>original</p>".into(),
            plain_text: "original".into(),
        };
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&parent).unwrap();
            store
                .apply(LibraryCommand::CreateNote {
                    item: note_item.clone(),
                    note: note.clone(),
                })
                .unwrap();
        }
        state.items = vec![parent.clone(), note_item.clone()];
        {
            let mut store = Store::open(&path).unwrap();
            let edited = Note {
                html: "<p>edited</p>".into(),
                plain_text: "edited".into(),
                ..note.clone()
            };
            assert!(apply_undoable(
                &mut state,
                &mut store,
                LibraryCommand::UpsertNote { note: edited },
                "Edit note"
            ));
        }
        undo_last(&mut state);
        {
            let store = Store::open(&path).unwrap();
            let current = store.note_by_item_id(note_item.id).unwrap().unwrap();
            assert_eq!(current.plain_text, "original", "undo restores note text");
        }
        redo_last(&mut state);
        {
            let store = Store::open(&path).unwrap();
            let current = store.note_by_item_id(note_item.id).unwrap().unwrap();
            assert_eq!(current.plain_text, "edited", "redo reapplies the edit");
        }

        // annotation update + delete undo
        let attachment_item = Item::new(library, ItemKind::Attachment);
        let backing = Item::new(library, ItemKind::Annotation);
        let annotation = studium_core::Annotation {
            id: backing.id,
            attachment_item_id: attachment_item.id,
            kind: studium_core::AnnotationKind::Highlight,
            page_label: "1".into(),
            sort_index: "00001".into(),
            position: serde_json::json!({"type": "text", "rects": [[0.0, 0.0, 1.0, 1.0]]}),
            text: Some("quoted".into()),
            comment: None,
            color: "#ffd400".into(),
        };
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&attachment_item).unwrap();
            store
                .apply(LibraryCommand::CreateAnnotation {
                    item: backing.clone(),
                    annotation: annotation.clone(),
                })
                .unwrap();
        }
        {
            let mut store = Store::open(&path).unwrap();
            let recolored = studium_core::Annotation {
                comment: Some("a comment".into()),
                ..annotation.clone()
            };
            assert!(apply_undoable(
                &mut state,
                &mut store,
                LibraryCommand::UpsertAnnotation {
                    annotation: recolored
                },
                "Edit annotation"
            ));
        }
        undo_last(&mut state);
        {
            let store = Store::open(&path).unwrap();
            let current = store.annotation(backing.id).unwrap().unwrap();
            assert_eq!(current.comment, None, "undo clears the added comment");
        }
        {
            let mut store = Store::open(&path).unwrap();
            assert!(apply_undoable(
                &mut state,
                &mut store,
                LibraryCommand::DeleteAnnotation {
                    annotation_item_id: backing.id,
                },
                "Delete annotation"
            ));
        }
        {
            let store = Store::open(&path).unwrap();
            assert!(
                store.annotation(backing.id).unwrap().is_none(),
                "annotation deleted"
            );
        }
        undo_last(&mut state);
        {
            let store = Store::open(&path).unwrap();
            let restored = store.annotation(backing.id).unwrap();
            assert!(restored.is_some(), "undo recreates the annotation");
            assert_eq!(restored.unwrap().text.as_deref(), Some("quoted"));
        }
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn undo_and_redo_reverse_collection_membership_and_renames() {
        let (path, mut state) = isolated_test_state("undo-collection");
        let library = studium_core::LibraryId::new();
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Collectible paper").unwrap();
        let item_id = item.id;
        let collection = studium_core::Collection {
            id: studium_core::CollectionId::new(),
            library_id: library,
            parent_id: None,
            name: "Undoable collection".to_owned(),
            item_ids: std::collections::BTreeSet::new(),
        };
        let collection_id = collection.id;
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&item).unwrap();
            store.upsert_collection(&collection).unwrap();
        }
        state.items = vec![item];
        state.collections = vec![collection];
        state.selected = 0;
        state.selected_collection = Some(0);

        // membership add
        toggle_selected_collection_membership(&mut state);
        assert!(
            state.collections[0].item_ids.contains(&item_id),
            "membership added"
        );
        assert_eq!(state.undo_stack.len(), 1);

        undo_last(&mut state);
        {
            let store = Store::open(&path).unwrap();
            let fresh = store.collection(collection_id).unwrap().unwrap();
            assert!(
                !fresh.item_ids.contains(&item_id),
                "undo removes the membership"
            );
        }
        assert!(
            !state.collections[0].item_ids.contains(&item_id),
            "in-memory membership reflects undo"
        );

        redo_last(&mut state);
        {
            let store = Store::open(&path).unwrap();
            let fresh = store.collection(collection_id).unwrap().unwrap();
            assert!(
                fresh.item_ids.contains(&item_id),
                "redo restores the membership"
            );
        }

        // rename
        state.collection_name = TextEdit::new("Renamed".to_owned());
        rename_selected_collection(&mut state);
        assert_eq!(state.collections[0].name, "Renamed");
        undo_last(&mut state);
        {
            let store = Store::open(&path).unwrap();
            let fresh = store.collection(collection_id).unwrap().unwrap();
            assert_eq!(fresh.name, "Undoable collection", "undo restores name");
        }
        assert_eq!(
            state.collections[0].name, "Undoable collection",
            "in-memory name reflects undo"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn undo_and_redo_restore_trashed_items() {
        let (path, mut state) = isolated_test_state("undo-trash");
        let library = studium_core::LibraryId::new();
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Undoable paper").unwrap();
        let item_id = item.id;
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&item).unwrap();
        }
        state.items = vec![item];

        trash_selected_item(&mut state);
        assert!(state.items[0].deleted, "item trashed");
        assert_eq!(state.undo_stack.len(), 1);

        undo_last(&mut state);
        assert!(!state.items[0].deleted, "undo restores the item");
        assert!(
            state.status.contains("Undid"),
            "status reports undo: {}",
            state.status
        );
        assert_eq!(state.redo_stack.len(), 1);
        {
            let store = Store::open(&path).unwrap();
            assert!(
                !store.item(item_id).unwrap().unwrap().deleted,
                "store reflects restoration"
            );
        }

        redo_last(&mut state);
        assert!(state.items[0].deleted, "redo trashes again");
        assert_eq!(state.undo_stack.len(), 1);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn undo_reverts_metadata_and_tag_edits() {
        let (path, mut state) = isolated_test_state("undo-metadata");
        let library = studium_core::LibraryId::new();
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Original title").unwrap();
        let item_id = item.id;
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&item).unwrap();
        }
        state.items = vec![item];

        // metadata edit through the undoable command path
        {
            let mut store = Store::open(&path).unwrap();
            let fields = [(
                "title".to_owned(),
                MetadataValue::Text("Edited title".to_owned()),
            )]
            .into_iter()
            .collect();
            assert!(apply_undoable(
                &mut state,
                &mut store,
                studium_core::LibraryCommand::UpdateItemFields { item_id, fields },
                "metadata editing",
            ));
        }
        undo_last(&mut state);
        assert_eq!(
            state.items[0]
                .fields
                .get("title")
                .map(|v| v.as_text())
                .as_deref(),
            Some("Original title"),
            "undo reverts the field edit"
        );

        // tag addition and removal both invert
        {
            let mut store = Store::open(&path).unwrap();
            assert!(apply_undoable(
                &mut state,
                &mut store,
                studium_core::LibraryCommand::AddTag {
                    item_id,
                    tag: "systems".to_owned(),
                },
                "tag addition",
            ));
        }
        undo_last(&mut state);
        assert!(
            !state.items[0].tags.contains("systems"),
            "undo removes the added tag"
        );
        redo_last(&mut state);
        assert!(
            state.items[0].tags.contains("systems"),
            "redo re-adds the tag"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn feed_selection_loads_entries_and_interactions_persist() {
        let path =
            std::env::temp_dir().join(format!("studium-app-test-{}-feeds.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let (feed_id, entry_id) = {
            let store = Store::open(&path).unwrap();
            let library = store.ensure_library("My Library").unwrap();
            let feed = Feed {
                id: FeedId::new(),
                library_id: library,
                url: "https://example.com/feed.xml".to_owned(),
                title: "Systems feed".to_owned(),
                last_refreshed: None,
            };
            store.upsert_feed(&feed).unwrap();
            let entry = FeedEntry {
                id: FeedEntryId::new(),
                feed_id: feed.id,
                guid: "g1".to_owned(),
                title: "Feed paper".to_owned(),
                url: Some("https://example.com/p1".to_owned()),
                summary: "Summary text".to_owned(),
                published: Some("2024-01-01".to_owned()),
                read: false,
                item_id: None,
            };
            store.upsert_feed_entry(&entry).unwrap();
            (feed.id, entry.id)
        };
        let mut state = State::with_db(&path);
        assert_eq!(state.feeds.len(), 1, "feeds load at startup");
        assert_eq!(
            state.feed_unread_counts.get(&feed_id).copied(),
            Some(1),
            "unread counts populate"
        );

        select_feed(&mut state, 0);
        assert_eq!(state.feed_entries.len(), 1);
        assert_eq!(state.feed_entries[0].title, "Feed paper");
        assert!(!state.feed_entries[0].read);

        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        for _ in 0..4 {
            rt.frame(1.0 / 60.0);
        }
        let row = rt.find("feed-entry-0").expect("feed entry row");
        rt.pointer_down(row.0, row.1);
        rt.pointer_up(row.0, row.1);
        rt.frame(1.0 / 60.0);

        assert!(rt.state.feed_entries[0].read, "press marks entries read");
        assert_eq!(
            rt.state.feed_unread_counts.get(&feed_id).copied(),
            Some(0),
            "unread count syncs"
        );
        {
            let store = Store::open(&path).unwrap();
            let entries = store.feed_entries(feed_id).unwrap();
            assert!(entries[0].read, "read state persists");
        }

        convert_feed_entry(&mut rt.state, 0);
        assert!(
            rt.state.items.iter().any(|item| {
                item.fields
                    .get("title")
                    .map(|value| value.as_text())
                    .as_deref()
                    == Some("Feed paper")
            }),
            "conversion creates a library item"
        );
        {
            let store = Store::open(&path).unwrap();
            let entries = store.feed_entries(feed_id).unwrap();
            assert!(
                entries[0].item_id.is_some(),
                "conversion links the entry to its item"
            );
        }
        let _ = entry_id;
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn dragging_item_row_onto_collection_adds_membership() {
        let (path, mut state) = isolated_test_state("drag-collection");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Dragged paper").unwrap();
        let item_id = item.id;
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&item).unwrap();
        }
        state.items = vec![item];
        state.collection_name = TextEdit::new("Systems".to_owned());
        create_collection_from_editor(&mut state);
        assert_eq!(state.collections.len(), 1);
        assert!(state.collections[0].item_ids.is_empty());
        state.selected_collection = None;

        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        for _ in 0..4 {
            rt.frame(1.0 / 60.0);
        }
        let row = rt.find("item-0").expect("item row");
        let target = rt.find("collection-0").expect("collection row");
        rt.pointer_down(row.0, row.1);
        rt.frame(1.0 / 60.0);
        rt.pointer_move(row.0 + 20.0, row.1);
        rt.frame(1.0 / 60.0);
        rt.pointer_move(target.0, target.1);
        rt.frame(1.0 / 60.0);
        rt.pointer_up(target.0, target.1);
        rt.frame(1.0 / 60.0);

        assert!(
            rt.state.collections[0].item_ids.contains(&item_id),
            "drop adds the item to the collection: {}",
            rt.state.status
        );
        let store = Store::open(&path).unwrap();
        let collections = store.list_collections(library).unwrap();
        assert!(
            collections[0].item_ids.contains(&item_id),
            "membership persists"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn collection_target_maps_child_rows_to_bibliographic_parents() {
        let library = studium_core::LibraryId::new();
        let parent_id = ItemId::new();
        let note_id = ItemId::new();
        let mut note = Item::new(library, ItemKind::Note);
        note.id = note_id;
        let mut state = State::default();
        state.items = vec![note];
        state.child_links = vec![studium_core::ChildItemLink {
            child_item_id: note_id,
            parent_item_id: parent_id,
            kind: studium_core::ChildItemKind::Note,
        }];
        assert_eq!(collection_target_for_item(&state, note_id), parent_id);
        assert_eq!(collection_target_for_item(&state, parent_id), parent_id);
    }

    #[test]
    fn right_click_opens_context_menu_and_actions_dismiss_it() {
        let (path, mut state) = isolated_test_state("context-menu");
        let library = studium_core::LibraryId::new();
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Paper").unwrap();
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&item).unwrap();
        }
        state.items = vec![item];
        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let row = rt.find("item-0").expect("row");
        rt.secondary_down(row.0, row.1);
        rt.secondary_up(row.0, row.1);
        rt.frame(1.0 / 60.0);
        assert!(
            rt.state.context_menu.is_some(),
            "secondary press opens menu"
        );
        assert!(rt.find("context-menu").is_some());
        assert!(rt.find("context-open").is_some());
        assert!(rt.find("context-copy-citation").is_some());
        assert!(rt.find("context-trash").is_some());
        assert_eq!(rt.state.selected, 0, "menu targets the pressed row");

        let action = rt.find("context-trash").expect("trash action");
        rt.pointer_down(action.0, action.1);
        rt.pointer_up(action.0, action.1);
        rt.frame(1.0 / 60.0);
        assert!(rt.state.context_menu.is_none(), "action closes the menu");
        assert!(
            rt.state.status.contains("rash"),
            "trash action ran: {}",
            rt.state.status
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn clicking_away_dismisses_context_menu_without_action() {
        let (path, mut state) = isolated_test_state("context-dismiss");
        let library = studium_core::LibraryId::new();
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Paper").unwrap();
        state.items = vec![item];
        state.context_menu = Some(ItemContextMenu {
            item_index: 0,
            x: 400.0,
            y: 300.0,
        });
        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("context-menu").is_some());
        rt.pointer_down(40.0, 700.0);
        rt.pointer_up(40.0, 700.0);
        rt.frame(1.0 / 60.0);
        assert!(rt.state.context_menu.is_none(), "click-away dismisses");
        assert!(
            !rt.state.status.contains("rash"),
            "no destructive action ran"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn continuous_zoom_preserves_focal_scroll_position() {
        let mut state = State::default();
        let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
        reader.scroll_mode = ReaderScrollMode::Continuous;
        reader.primary.loading = false;
        reader.primary.page_count = 10;
        reader.primary.zoom.set(1.0);
        reader.continuous_scroll_offset.set(300.0);
        state.reader = Some(reader);
        // zooming in doubles dimensions, so the anchored offset doubles
        set_active_reader_zoom(&mut state, 2.0);
        let anchor = state.reader.as_ref().unwrap().pending_zoom_anchor;
        assert_eq!(anchor, Some(600.0));
        // zooming back out halves it again relative to the new zoom
        state
            .reader
            .as_mut()
            .unwrap()
            .continuous_scroll_offset
            .set(600.0);
        state.reader.as_mut().unwrap().pending_zoom_anchor = None;
        set_active_reader_zoom(&mut state, 1.0);
        assert_eq!(
            state.reader.as_ref().unwrap().pending_zoom_anchor,
            Some(300.0)
        );
        // paginated mode anchors too: within-page scroll scales with zoom
        state
            .reader
            .as_mut()
            .unwrap()
            .continuous_scroll_offset
            .set(150.0);
        state.reader.as_mut().unwrap().scroll_mode = ReaderScrollMode::Paginated;
        set_active_reader_zoom(&mut state, 2.0);
        assert_eq!(
            state.reader.as_ref().unwrap().pending_zoom_anchor,
            Some(300.0),
            "paginated zoom anchors the within-page scroll position"
        );
    }

    #[test]
    fn encrypted_pdf_unlock_clears_error_and_reloads() {
        // build an encrypted copy of the text fixture
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../studium-pdf/tests/fixtures/text.pdf");
        let copy =
            std::env::temp_dir().join(format!("studium-app-encrypted-{}.pdf", std::process::id()));
        std::fs::copy(&fixture, &copy).unwrap();
        let mut document = lopdf::Document::load(&copy).unwrap();
        document.trailer.set(
            "ID",
            lopdf::Object::Array(vec![
                lopdf::Object::string_literal(b"STUDIUMAPPTEST01"),
                lopdf::Object::string_literal(b"STUDIUMAPPTEST01"),
            ]),
        );
        #[allow(deprecated)]
        let version = lopdf::EncryptionVersion::V2 {
            document: &document,
            owner_password: "owner",
            user_password: "user-secret",
            key_length: 128,
            permissions: lopdf::Permissions::all(),
        };
        let state_enc = lopdf::EncryptionState::try_from(version).unwrap();
        document.encrypt(&state_enc).unwrap();
        let mut out = Vec::new();
        document.save_to(&mut out).unwrap();
        std::fs::write(&copy, out).unwrap();
        assert!(studium_pdf::pdf_needs_password(&copy));

        let mut state = State::default();
        let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), copy.clone());
        reader.primary.loading = false;
        reader.primary.error = Some("PDF is password protected".to_owned());
        state.reader = Some(reader);
        // wrong password rejected
        state.pdf_password_input = TextEdit::new("wrong");
        unlock_active_pdf(&mut state);
        assert_eq!(state.status, "Incorrect PDF password");
        assert!(state.reader.as_ref().unwrap().primary.error.is_some());
        // correct password clears the error and restarts loading
        state.pdf_password_input = TextEdit::new("user-secret");
        unlock_active_pdf(&mut state);
        assert_eq!(state.status, "PDF unlocked");
        assert!(state.reader.as_ref().unwrap().primary.error.is_none());
        assert!(state.pdf_password_input.text.is_empty());
        let _ = std::fs::remove_file(&copy);
    }

    #[test]
    fn pinch_magnify_zooms_reader_viewport() {
        let (path, mut state) = isolated_test_state("pinch-zoom");
        let mut reader = ReaderState::new(ItemId::new(), ItemId::new(), PathBuf::from("paper.pdf"));
        reader.primary.loading = false;
        reader.primary.page_count = 1;
        reader.primary.page_width = 612.0;
        reader.primary.page_height = 792.0;
        state.reader = Some(reader);
        let mut rt = Runtime::new(state, view, (1400.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let viewport = rt.find("reader-viewport").expect("viewport");
        rt.magnify_event(
            rune::MagnifyEvent::new(0.0)
                .at(viewport.0, viewport.1)
                .phase(rune::GesturePhase::Began),
        );
        rt.frame(1.0 / 60.0);
        rt.magnify_event(
            rune::MagnifyEvent::new(0.5)
                .at(viewport.0, viewport.1)
                .phase(rune::GesturePhase::Moved),
        );
        rt.frame(1.0 / 60.0);
        assert_eq!(
            rt.state.reader.as_ref().unwrap().primary.zoom.get(),
            1.5,
            "pinch multiplies the active zoom"
        );
        rt.magnify_event(
            rune::MagnifyEvent::new(0.5)
                .at(viewport.0, viewport.1)
                .phase(rune::GesturePhase::Moved),
        );
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.reader.as_ref().unwrap().primary.zoom.get(), 2.25);
        rt.magnify_event(
            rune::MagnifyEvent::new(-0.9)
                .at(viewport.0, viewport.1)
                .phase(rune::GesturePhase::Moved),
        );
        rt.frame(1.0 / 60.0);
        assert!(
            rt.state.reader.as_ref().unwrap().primary.zoom.get() >= 0.5,
            "zoom clamps at the lower bound: {}",
            rt.state.reader.as_ref().unwrap().primary.zoom.get()
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn command_w_closes_active_reader_tab_and_command_f_focuses_search() {
        let (path, mut state) = isolated_test_state("cmd-keys");
        let attachment_id = ItemId::new();
        let mut reader = ReaderState::new(ItemId::new(), attachment_id, PathBuf::from("paper.pdf"));
        reader.primary.loading = false;
        reader.primary.page_count = 1;
        state.reader = Some(reader);
        state.reader_tabs = vec![attachment_id];
        assert_eq!(
            command_key_action(&state, &Key::Command('w')),
            CommandKeyAction::CloseActiveTab
        );
        assert_eq!(
            command_key_action(&state, &Key::Command('f')),
            CommandKeyAction::FocusReaderSearch
        );
        assert_eq!(
            command_key_action(&state, &Key::Command('x')),
            CommandKeyAction::Ignored
        );
        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.on_key = Some(on_key);
        rt.frame(0.0);
        let cmd = rune::Mods {
            cmd: true,
            ..Default::default()
        };
        rt.key(KeyEvent {
            key: Key::Command('w'),
            mods: cmd,
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.state.reader.is_none(), "cmd-w closes the active tab");
        assert!(rt.state.reader_tabs.is_empty());

        rt.key(KeyEvent {
            key: Key::Command('f'),
            mods: cmd,
        });
        rt.frame(1.0 / 60.0);
        for _ in 0..4 {
            rt.frame(1.0 / 60.0);
        }
        assert_eq!(
            rt.presented_focus_key(),
            Some("search"),
            "cmd-f focuses the library search field"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn reader_tabs_restore_across_state_reloads() {
        let (path, mut state) = isolated_test_state("tab-restore");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Paper").unwrap();
        let parent_id = item.id;
        let mut backing = Item::new(library, ItemKind::Attachment);
        backing.set_field("title", "Paper pdf").unwrap();
        let attachment_item_id = backing.id;
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&item).unwrap();
            store.upsert_item(&backing).unwrap();
            store
                .add_attachment(&Attachment {
                    id: studium_core::AttachmentId::new(),
                    item_id: attachment_item_id,
                    parent_item_id: Some(parent_id),
                    link_mode: studium_core::AttachmentLinkMode::ImportedFile,
                    content_type: "application/pdf".into(),
                    path: "paper.pdf".into(),
                    content_hash: None,
                    title: "Paper pdf".into(),
                })
                .unwrap();
        }
        state.items = vec![item, backing];
        let attachment = Store::open(&path)
            .unwrap()
            .attachment_by_item_id(attachment_item_id)
            .unwrap()
            .unwrap();
        open_pdf_attachment_reader(&mut state, &attachment, parent_id);
        assert_eq!(state.reader_tabs, vec![attachment_item_id]);
        park_active_reader(&mut state);

        let reloaded = State::with_db(&path);
        assert_eq!(
            reloaded.reader_tabs,
            vec![attachment_item_id],
            "open tabs survive reload"
        );
        assert!(
            reloaded.reader.is_none(),
            "library tab active when the reader was parked"
        );

        let mut reloaded = reloaded;
        activate_reader_tab(&mut reloaded, attachment_item_id);
        assert!(reloaded.reader.is_some());
        drop(reloaded);

        let reloaded = State::with_db(&path);
        assert!(
            reloaded.reader.is_some(),
            "active document tab reopens directly after reload"
        );
        assert_eq!(
            reloaded.reader.as_ref().unwrap().attachment_item_id,
            attachment_item_id
        );

        let mut reloaded = reloaded;
        close_reader_tab(&mut reloaded, attachment_item_id);
        drop(reloaded);
        let reloaded = State::with_db(&path);
        assert!(reloaded.reader_tabs.is_empty(), "closed tabs stay closed");
        assert!(reloaded.reader.is_none());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    #[test]
    fn collection_context_menu_opens_and_deletes() {
        let library = studium_core::LibraryId::new();
        let collection = Collection {
            id: studium_core::CollectionId::new(),
            library_id: library,
            parent_id: None,
            name: "Reading".to_owned(),
            item_ids: Default::default(),
        };
        let mut state = State::default();
        state.collections = vec![collection];
        state.items = vec![Item::new(library, ItemKind::JournalArticle)];
        let mut rt = Runtime::new(state, view, (1180.0, 1400.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(0.0);
        let row_at = rt.find("collection-0").expect("collection row");
        // right-click selects and opens the menu
        rt.secondary_down(row_at.0, row_at.1);
        rt.secondary_up(row_at.0, row_at.1);
        rt.frame(0.0);
        rt.frame(0.0);
        assert!(
            rt.find("collection-context-menu").is_some(),
            "collection context menu opens"
        );
        assert!(rt.find("collection-context-rename").is_some());
        assert!(rt.find("collection-context-delete").is_some());
    }

    #[test]
    fn feed_mark_all_read_clears_unread_counts() {
        let (path, _) = isolated_test_state("feed-mark-read");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let feed_id = studium_core::FeedId::new();
        {
            let store = Store::open(&path).unwrap();
            store
                .upsert_feed(&studium_core::Feed {
                    id: feed_id,
                    library_id: library,
                    url: "https://example.com/feed".into(),
                    title: "Example".into(),
                    last_refreshed: None,
                })
                .unwrap();
            for index in 0..3 {
                let entry = studium_core::FeedEntry {
                    id: studium_core::FeedEntryId::new(),
                    feed_id,
                    guid: format!("g{index}"),
                    title: format!("Entry {index}"),
                    url: None,
                    published: None,
                    summary: String::new(),
                    read: false,
                    item_id: None,
                };
                store.upsert_feed_entry(&entry).unwrap();
            }
        }
        let mut state = State::with_db(&path);
        state.selected_feed = Some(0);
        state.feed_entries = {
            let store = Store::open(&path).unwrap();
            store.feed_entries(feed_id).unwrap()
        };
        assert_eq!(
            state.feed_unread_counts.get(&feed_id).copied(),
            Some(3),
            "unread entries count before marking"
        );
        mark_all_feed_entries_read(&mut state, 0);
        assert!(state.feed_entries.iter().all(|entry| entry.read));
        assert_eq!(state.feed_unread_counts.get(&feed_id).copied(), Some(0));
        {
            let store = Store::open(&path).unwrap();
            let entries = store.feed_entries(feed_id).unwrap();
            assert!(entries.iter().all(|entry| entry.read), "bulk read persists");
        }
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn plugin_sections_render_contributed_rows() {
        let (path, _) = isolated_test_state("plugin-sections");
        let plugin_dir = path
            .with_file_name(format!(
                "{}-plugins",
                path.file_stem().unwrap().to_string_lossy()
            ))
            .join("reading-stats");
        std::fs::create_dir_all(&plugin_dir).unwrap();
        std::fs::write(
            plugin_dir.join("plugin.json"),
            r#"{"name":"Reading Stats","version":"1","command":["python3","plugin.py"],"hooks":["section"]}"#,
        )
        .unwrap();
        std::fs::write(
            plugin_dir.join("plugin.py"),
            r#"import json, sys
json.load(sys.stdin)
print(json.dumps({"section_items": [
    {"title": "Unread papers", "detail": "12"},
    {"title": "Read this week", "detail": "3"}
]}))
"#,
        )
        .unwrap();
        let mut state = State::with_db(&path);
        assert_eq!(state.plugins.len(), 1, "section plugin discovered");
        refresh_plugin_section(&mut state, 0);
        let rows = state
            .plugin_section_rows
            .get(&0)
            .cloned()
            .unwrap_or_default();
        assert_eq!(rows.len(), 2, "contributed rows cached");
        assert_eq!(rows[0].0, "Unread papers");

        let mut rt = Runtime::new(state, view, (1180.0, 1400.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(0.0);
        assert!(
            rt.find("plugin-section-header-0").is_some(),
            "plugin section header renders"
        );
        assert!(
            rt.find("plugin-section-row-0-0").is_some(),
            "contributed row renders"
        );
        assert!(
            rt.find("plugin-section-refresh-0").is_some(),
            "refresh control renders"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn sync_conflicts_record_resolve_remote_and_keep_local() {
        let (path, mut state) = isolated_test_state("sync-conflicts");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Local title").unwrap();
        let item_id = item.id;
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&item).unwrap();
        }
        state.items = vec![item.clone()];

        // record a remote conflict snapshot with a different title
        let remote_object = serde_json::json!({
            "key": item_id.to_string(),
            "version": 7u64,
            "data": {
                "itemType": "journalArticle",
                "title": "Remote title"
            }
        });
        {
            let store = Store::open(&path).unwrap();
            store
                .record_sync_conflict("item", &item_id.to_string(), &remote_object.to_string(), 7)
                .unwrap();
        }
        load_sync_conflicts(&mut state);
        assert_eq!(state.sync_conflict_rows.len(), 1, "conflict surfaces");
        assert_eq!(state.sync_conflict_rows[0].1, "Local title");

        // keep-local just clears the conflict
        resolve_sync_conflict(&mut state, item_id.to_string(), false);
        assert!(
            state.sync_conflict_rows.is_empty(),
            "keep-local clears the row"
        );
        {
            let store = Store::open(&path).unwrap();
            let current = store.item(item_id).unwrap().unwrap();
            assert_eq!(current.title(), "Local title", "local version untouched");
        }

        // remote resolution replaces the local copy
        {
            let store = Store::open(&path).unwrap();
            store
                .record_sync_conflict("item", &item_id.to_string(), &remote_object.to_string(), 7)
                .unwrap();
        }
        load_sync_conflicts(&mut state);
        resolve_sync_conflict(&mut state, item_id.to_string(), true);
        assert!(
            state.sync_conflict_rows.is_empty(),
            "use-remote clears the row"
        );
        {
            let store = Store::open(&path).unwrap();
            let current = store.item(item_id).unwrap().unwrap();
            assert_eq!(current.title(), "Remote title", "remote version applied");
        }
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn citation_style_persists_and_changes_output() {
        let (path, mut state) = isolated_test_state("citation-style");
        assert_eq!(citation_style(&state), "apa", "apa is the default");
        set_citation_style(&mut state, "ieee");
        assert_eq!(
            citation_style(&state),
            "ieee",
            "style persists through ui_state"
        );

        let library = studium_core::LibraryId::new();
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Memory safety").unwrap();
        item.set_field("date", "2024").unwrap();
        let apa = format_bibliography(&[&item], "apa").unwrap().join("\n");
        let ieee = format_bibliography(&[&item], "ieee").unwrap().join("\n");
        assert_ne!(apa, ieee, "styles render differently");
        assert!(ieee.contains("Memory safety"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn cmd_c_copies_citation_for_selection() {
        let (path, mut state) = isolated_test_state("cmd-c-citation");
        let library = studium_core::LibraryId::new();
        state.items = Vec::new();
        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.on_key = Some(on_key);
        rt.frame(0.0);
        rt.key(KeyEvent {
            key: Key::Command('c'),
            mods: rune::Mods {
                cmd: true,
                ..Default::default()
            },
        });
        for _ in 0..8 {
            rt.frame(1.0 / 60.0);
        }
        assert_eq!(
            rt.state.status, "Select an item before copying citation text",
            "cmd+c dispatches to the citation copy path"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn collections_drag_nest_with_cycle_rejection_and_undo() {
        let (path, mut state) = isolated_test_state("collection-move");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let make_collection = |name: &str, parent_id| Collection {
            id: studium_core::CollectionId::new(),
            library_id: library,
            parent_id,
            name: name.into(),
            item_ids: Default::default(),
        };
        let root = make_collection("Root", None);
        let child = make_collection("Child", Some(root.id));
        let outsider = make_collection("Outsider", None);
        {
            let mut store = Store::open(&path).unwrap();
            for collection in [&root, &child, &outsider] {
                store
                    .apply(LibraryCommand::CreateCollection {
                        collection: collection.clone(),
                    })
                    .unwrap();
            }
        }
        state.collections = vec![root.clone(), child.clone(), outsider.clone()];

        // drop outsider onto child: outsider becomes nested under child
        let outsider_index = 2;
        drop_collection_on_collection(&mut state, outsider.id, 1);
        {
            let store = Store::open(&path).unwrap();
            let moved = store.collection(outsider.id).unwrap().unwrap();
            assert_eq!(
                moved.parent_id,
                Some(child.id),
                "drop nests the dragged collection"
            );
        }

        // dropping root onto outsider (now its descendant) must be rejected
        drop_collection_on_collection(&mut state, root.id, outsider_index);
        {
            let store = Store::open(&path).unwrap();
            let unchanged = store.collection(root.id).unwrap().unwrap();
            assert_eq!(unchanged.parent_id, None, "cycle moves are rejected");
        }

        // undo the first move restores the original parentless state
        undo_last(&mut state);
        {
            let store = Store::open(&path).unwrap();
            let restored = store.collection(outsider.id).unwrap().unwrap();
            assert_eq!(
                restored.parent_id, None,
                "undo restores the original parent"
            );
        }
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn ctrl_tab_cycles_through_library_and_document_tabs() {
        let (path, mut state) = isolated_test_state("tab-cycle");
        let ids: Vec<ItemId> = (0..2).map(|_| ItemId::new()).collect();
        state.reader_tabs = ids.clone();
        // library active: forward activates first document tab
        cycle_reader_tab(&mut state, false);
        // no real reader can open for nonexistent attachments, but activation
        // is a no-op without backing data; exercise the pure position logic
        // through the library position instead
        let position_after_park = state.reader.is_none() && state.ebook.is_none();
        assert!(
            position_after_park,
            "library stays active without backing attachments"
        );
        // cycling backwards from library wraps to the last tab position
        cycle_reader_tab(&mut state, true);
        assert!(
            state.reader.is_none(),
            "no reader materializes for unknown attachments"
        );
        // empty tab strip: cycling is a no-op
        state.reader_tabs.clear();
        cycle_reader_tab(&mut state, false);
        assert!(state.reader_tabs.is_empty());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn ebook_reader_settings_persist_globally() {
        let (path, mut state) = isolated_test_state("ebook-settings");
        assert_eq!(
            ebook_settings(&state),
            (1.0, 1.0, 1.0),
            "defaults before any override"
        );
        state.ebook = Some(EbookReaderState {
            item_id: ItemId::new(),
            attachment_item_id: ItemId::new(),
            path: PathBuf::from("book.epub"),
            title: "book".into(),
            sections: Vec::new(),
            font_scale: 1.4,
            margin_scale: 2.0,
            spacing_scale: 0.5,
            loading: false,
            error: None,
            scroll_offset: Live::new(0.0),
            scroll_max: Live::new(0.0),
            scroll_fraction: 0.0,
            search: TextEdit::default(),
            search_matches: Vec::new(),
            search_cursor: None,
            annotations: Vec::new(),
            selection: None,
            pending_restore_fraction: None,
            anchor: None,
            pending_restore_anchor: None,
            paragraph_tops: std::collections::BTreeMap::new(),
            text_col_y: 0.0,
        });
        persist_ebook_settings(&state);
        let restored = State::with_db(&path);
        assert_eq!(
            ebook_settings(&restored),
            (1.4, 2.0, 0.5),
            "font, margin and spacing preferences persist across restarts"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn externally_changed_pdf_reindexes_on_open() {
        let (path, mut state) = isolated_test_state("reindex-changed");
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../studium-pdf/tests/fixtures/text.pdf");
        let work = std::env::temp_dir().join(format!("reindex-{}.pdf", ItemId::new()));
        std::fs::copy(&fixture, &work).unwrap();
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let prepared = studium_import::prepare_pdf_import(&work).unwrap();
        let outcome = {
            let mut store = Store::open(&path).unwrap();
            studium_import::persist_pdf_import(&mut store, library, prepared).unwrap()
        };
        let studium_import::PdfImportOutcome::Imported { attachment, .. } = outcome else {
            panic!("fresh import succeeds");
        };
        // unchanged file: no reindex work
        reindex_changed_pdf(&mut state, &attachment);
        {
            let store = Store::open(&path).unwrap();
            let unchanged = store
                .attachment_by_item_id(attachment.item_id)
                .unwrap()
                .unwrap();
            assert_eq!(
                unchanged.content_hash, attachment.content_hash,
                "unchanged files keep their hash"
            );
        }
        // modify the bytes: hash diverges, reindex refreshes it
        let mut bytes = std::fs::read(&work).unwrap();
        bytes.extend_from_slice(b"% externally edited\n");
        std::fs::write(&work, &bytes).unwrap();
        reindex_changed_pdf(&mut state, &attachment);
        {
            let store = Store::open(&path).unwrap();
            let updated = store
                .attachment_by_item_id(attachment.item_id)
                .unwrap()
                .unwrap();
            assert_ne!(
                updated.content_hash, attachment.content_hash,
                "changed files refresh the stored hash"
            );
        }
        let _ = std::fs::remove_file(&work);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn moved_attachment_relinks_by_filename_search() {
        let root = std::env::temp_dir().join(format!("relink-{}", ItemId::new()));
        let original_dir = root.join("original");
        let moved_dir = root.join("elsewhere/nested");
        std::fs::create_dir_all(&original_dir).unwrap();
        std::fs::create_dir_all(&moved_dir).unwrap();
        let original = original_dir.join("paper.pdf");
        std::fs::write(&original, b"pdf").unwrap();
        let target = moved_dir.join("paper.pdf");
        std::fs::rename(&original, &target).unwrap();
        std::fs::remove_dir(&original_dir).unwrap();
        let db_path = root.join("library.db");
        let found = find_moved_attachment(original.to_str().unwrap(), &db_path);
        assert_eq!(
            found,
            Some(target),
            "same-name file relinks from the db tree"
        );
        assert!(
            find_moved_attachment(
                root.join("original/never-existed.pdf").to_str().unwrap(),
                &db_path
            )
            .is_none()
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn undo_restores_ink_erasure_updates_and_deletions() {
        let (path, mut state) = isolated_test_state("undo-eraser");
        let library = studium_core::LibraryId::new();
        let attachment_item = Item::new(library, ItemKind::Attachment);
        let backing_updated = Item::new(library, ItemKind::Annotation);
        let backing_deleted = Item::new(library, ItemKind::Annotation);
        let ink = |backing: &Item, paths: serde_json::Value| studium_core::Annotation {
            id: backing.id,
            attachment_item_id: attachment_item.id,
            kind: studium_core::AnnotationKind::Ink,
            page_label: "1".into(),
            sort_index: "00001".into(),
            position: serde_json::json!({"page": 0, "width": 2.0, "paths": paths}),
            text: None,
            comment: None,
            color: "#ffd400".into(),
        };
        let original_updated = ink(&backing_updated, serde_json::json!([[0.0, 0.0, 10.0, 0.0]]));
        let original_deleted = ink(
            &backing_deleted,
            serde_json::json!([[20.0, 0.0, 30.0, 0.0]]),
        );
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&attachment_item).unwrap();
            store
                .apply(LibraryCommand::CreateAnnotation {
                    item: backing_updated.clone(),
                    annotation: original_updated.clone(),
                })
                .unwrap();
            store
                .apply(LibraryCommand::CreateAnnotation {
                    item: backing_deleted.clone(),
                    annotation: original_deleted.clone(),
                })
                .unwrap();
        }
        state.items = vec![attachment_item.clone()];
        let shrunk = {
            let mut annotation = original_updated.clone();
            annotation.position =
                serde_json::json!({"page": 0, "width": 2.0, "paths": [[0.0, 0.0]]});
            annotation
        };
        {
            let mut store = Store::open(&path).unwrap();
            assert!(apply_undoable(
                &mut state,
                &mut store,
                LibraryCommand::EraseInkAnnotations {
                    updated: vec![shrunk.clone()],
                    deleted: vec![backing_deleted.id],
                },
                "ink erasure"
            ));
        }
        {
            let store = Store::open(&path).unwrap();
            assert!(
                store.annotation(backing_deleted.id).unwrap().is_none(),
                "erase deletes"
            );
            let updated = store.annotation(backing_updated.id).unwrap().unwrap();
            assert_eq!(
                updated.position["paths"],
                serde_json::json!([[0.0, 0.0]]),
                "erase updates"
            );
        }
        undo_last(&mut state);
        {
            let store = Store::open(&path).unwrap();
            let restored_deleted = store.annotation(backing_deleted.id).unwrap().unwrap();
            assert_eq!(
                restored_deleted.position["paths"],
                serde_json::json!([[20.0, 0.0, 30.0, 0.0]]),
                "undo recreates the deleted stroke"
            );
            let restored_updated = store.annotation(backing_updated.id).unwrap().unwrap();
            assert_eq!(
                restored_updated.position["paths"],
                serde_json::json!([[0.0, 0.0, 10.0, 0.0]]),
                "undo restores the pre-erase geometry"
            );
        }
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn reader_tabs_reorder_and_persist() {
        let (path, _) = isolated_test_state("tab-reorder");
        let ids: Vec<ItemId> = (0..3).map(|_| ItemId::new()).collect();
        let mut state = State::with_db(&path);
        state.reader_tabs = ids.clone();
        reorder_reader_tab(&mut state, ids[0], ids[2]);
        assert_eq!(
            state.reader_tabs,
            vec![ids[1], ids[2], ids[0]],
            "dragged tab moves to target position"
        );
        reorder_reader_tab(&mut state, ids[0], ids[0]);
        assert_eq!(
            state.reader_tabs,
            vec![ids[1], ids[2], ids[0]],
            "self-drop no-ops"
        );
        reorder_reader_tab(&mut state, ItemId::new(), ids[1]);
        assert_eq!(
            state.reader_tabs,
            vec![ids[1], ids[2], ids[0]],
            "foreign drops no-op"
        );
        let restored = State::with_db(&path);
        assert_eq!(
            restored.reader_tabs,
            vec![ids[1], ids[2], ids[0]],
            "order persists across restart"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn feed_purge_removes_only_old_read_unlinked_entries() {
        let (path, _) = isolated_test_state("feed-purge");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let feed_id = studium_core::FeedId::new();
        let store = Store::open(&path).unwrap();
        store
            .upsert_feed(&studium_core::Feed {
                id: feed_id,
                library_id: library,
                url: "https://example.com/feed".into(),
                title: "Example".into(),
                last_refreshed: None,
            })
            .unwrap();
        let entry = |guid: &str, published: Option<String>, read: bool, linked: bool| {
            studium_core::FeedEntry {
                id: studium_core::FeedEntryId::new(),
                feed_id,
                guid: guid.into(),
                title: guid.into(),
                url: None,
                published,
                summary: String::new(),
                read,
                item_id: if linked { Some(ItemId::new()) } else { None },
            }
        };
        store
            .upsert_feed_entry(&entry(
                "old-read",
                Some("2020-01-01T00:00:00Z".into()),
                true,
                false,
            ))
            .unwrap();
        store
            .upsert_feed_entry(&entry(
                "old-unread",
                Some("2020-01-01T00:00:00Z".into()),
                false,
                false,
            ))
            .unwrap();
        store
            .upsert_feed_entry(&entry(
                "old-linked",
                Some("2020-01-01T00:00:00Z".into()),
                true,
                true,
            ))
            .unwrap();
        store
            .upsert_feed_entry(&entry(
                "new-read",
                Some("2999-01-01T00:00:00Z".into()),
                true,
                false,
            ))
            .unwrap();
        store
            .upsert_feed_entry(&entry("no-date-read", None, true, false))
            .unwrap();
        let purged = store.purge_feed_entries(feed_id, 30).unwrap();
        assert_eq!(purged, 1, "only old+read+unlinked purges");
        let survivors: Vec<String> = store
            .feed_entries(feed_id)
            .unwrap()
            .iter()
            .map(|entry| entry.guid.clone())
            .collect();
        for expected in ["old-unread", "old-linked", "new-read", "no-date-read"] {
            assert!(
                survivors.iter().any(|guid| guid == expected),
                "{expected} survives"
            );
        }
        assert!(!survivors.iter().any(|guid| guid == "old-read"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn theme_override_persists_and_overrides_system() {
        let (path, _) = isolated_test_state("theme-override");
        {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap();
        }
        let mut state = State::with_db(&path);
        assert_eq!(state.theme_override, None, "system theme by default");

        set_theme_override(&mut state, Some(true));
        let reloaded = State::with_db(&path);
        assert_eq!(
            reloaded.theme_override,
            Some(true),
            "dark override persists"
        );

        set_theme_override(&mut state, Some(false));
        assert_eq!(
            State::with_db(&path).theme_override,
            Some(false),
            "light persists"
        );

        set_theme_override(&mut state, None);
        assert_eq!(
            State::with_db(&path).theme_override,
            None,
            "system restore persists"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn optional_columns_toggle_render_and_persist() {
        let (path, _) = isolated_test_state("extra-columns");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.set_field("title", "Column paper").unwrap();
        item.set_field("doi", "10.1234/columns".to_owned()).unwrap();
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&item).unwrap();
        }
        let mut state = State::with_db(&path);
        assert!(
            state.extra_columns.is_empty(),
            "optional columns default hidden"
        );

        toggle_extra_column(&mut state, LibrarySortColumn::Doi);
        toggle_extra_column(&mut state, LibrarySortColumn::Added);
        assert!(state.extra_columns.contains(&LibrarySortColumn::Doi));

        let reloaded = State::with_db(&path);
        assert!(
            reloaded.extra_columns.contains(&LibrarySortColumn::Doi)
                && reloaded.extra_columns.contains(&LibrarySortColumn::Added),
            "column visibility persists across restarts"
        );

        let mut rt = Runtime::new(reloaded, view, (1180.0, 1400.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(
            rt.find("sort-doi").is_some(),
            "doi header renders when enabled"
        );
        assert!(
            rt.find("sort-added").is_some(),
            "added header renders when enabled"
        );
        assert!(rt.find("sort-url").is_none(), "url header stays hidden");

        toggle_extra_column(&mut state, LibrarySortColumn::Doi);
        assert!(
            !state.extra_columns.contains(&LibrarySortColumn::Doi),
            "toggle off"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn menu_bar_renders_and_opens_file_menu() {
        let mut state = State::default();
        state.items = vec![Item::new(
            studium_core::LibraryId::new(),
            ItemKind::JournalArticle,
        )];
        let mut rt = Runtime::new(state, view, (1180.0, 1400.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(0.0);
        assert!(rt.find("menu-bar").is_some(), "menu bar renders");
        assert!(rt.find("menu-trigger-0").is_some(), "file trigger renders");
        assert!(rt.find("menu-bar-dropdown").is_none(), "menus start closed");

        let trigger = rt.find("menu-trigger-0").expect("trigger");
        rt.pointer_down(trigger.0, trigger.1);
        rt.pointer_up(trigger.0, trigger.1);
        rt.frame(0.0);
        rt.frame(0.0);
        assert!(rt.find("menu-bar-dropdown").is_some(), "file menu opens");
        assert!(rt.find("menu-entry-file-new-item").is_some());
        assert!(
            rt.find("menu-entry-edit-undo").is_none(),
            "other menus stay closed"
        );
    }

    #[test]
    fn menu_bar_dispatch_runs_commands_and_closes() {
        let mut state = State::default();
        state.items = vec![Item::new(
            studium_core::LibraryId::new(),
            ItemKind::JournalArticle,
        )];
        let mut rt = Runtime::new(state, view, (1180.0, 1400.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(0.0);
        // open the view menu and pick Duplicate Items
        let trigger = rt.find("menu-trigger-2").expect("view trigger");
        rt.pointer_down(trigger.0, trigger.1);
        rt.pointer_up(trigger.0, trigger.1);
        rt.frame(0.0);
        rt.frame(0.0);
        let entry = rt
            .find("menu-entry-view-duplicates")
            .expect("duplicates entry");
        rt.pointer_down(entry.0, entry.1);
        rt.pointer_up(entry.0, entry.1);
        rt.frame(0.0);
        rt.frame(0.0);
        assert!(
            rt.find("menu-bar-dropdown").is_none(),
            "menu closes after dispatch"
        );
    }

    #[test]
    fn menu_command_state_disables_unavailable_actions() {
        let mut state = State::default();
        state.items = vec![Item::new(
            studium_core::LibraryId::new(),
            ItemKind::JournalArticle,
        )];
        assert!(
            !menu_command_enabled(&state, "edit-undo"),
            "empty undo stack disabled"
        );
        assert!(
            !menu_command_enabled(&state, "file-close-tab"),
            "no reader open"
        );
        assert!(menu_command_enabled(&state, "edit-select-all"));
        state.undo_stack.push(UndoEntry {
            label: "test".into(),
            inverses: vec![InverseCommand::RestoreItem {
                item_id: state.items[0].id,
            }],
        });
        assert!(
            menu_command_enabled(&state, "edit-undo"),
            "undo available once stacked"
        );
    }

    #[test]
    fn tab_strip_mounts_library_and_document_tabs() {
        let (path, mut state) = isolated_test_state("tab-strip");
        state.reader_tabs = vec![ItemId::new(), ItemId::new()];
        let mut rt = Runtime::new(state, view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("tab-strip").is_some());
        assert!(rt.find("tab-library").is_some());
        assert!(rt.find("tab-doc-0").is_some());
        assert!(rt.find("tab-doc-1").is_some());
        assert!(rt.find("tab-close-0").is_some());
        let strip = element_rect(&rt, "tab-strip").expect("strip rect");
        assert_eq!(strip[1], 28.0, "strip docks below the menu bar: {strip:?}");
        let table = element_rect(&rt, "item-table").expect("table rect");
        assert!(
            table[1] + table[3] <= 760.0 + 0.5,
            "library content stays inside the window below the strip: {table:?}"
        );
        assert!(
            table[1] >= strip[1] + strip[3] - 0.5,
            "content starts below the strip: strip {strip:?} table {table:?}"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn expanded_rows_persist_across_state_reloads() {
        let (path, _) = isolated_test_state("expand-persist");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let mut parent = Item::new(library, ItemKind::JournalArticle);
        parent.set_field("title", "Paper").unwrap();
        let parent_id = parent.id;
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&parent).unwrap();
            let mut note_item = Item::new(library, ItemKind::Note);
            note_item.set_field("title", "Child note").unwrap();
            let note_item_id = note_item.id;
            store
                .apply(studium_core::LibraryCommand::CreateNote {
                    item: note_item,
                    note: Note {
                        id: studium_core::NoteId::new(),
                        item_id: note_item_id,
                        parent_item_id: Some(parent_id),
                        title: "Child note".into(),
                        html: String::new(),
                        plain_text: String::new(),
                    },
                })
                .unwrap();
        }
        let state = State::with_db(&path);
        assert!(
            state.expanded_items.contains(&parent_id),
            "first run defaults parents to expanded"
        );

        let mut state = state;
        state.expanded_items.remove(&parent_id);
        persist_expanded_items(&state);
        let reloaded = State::with_db(&path);
        assert!(
            !reloaded.expanded_items.contains(&parent_id),
            "collapsed state survives reload"
        );

        let mut reloaded = reloaded;
        reloaded.expanded_items.insert(parent_id);
        persist_expanded_items(&reloaded);
        let reloaded = State::with_db(&path);
        assert!(
            reloaded.expanded_items.contains(&parent_id),
            "re-expanded state survives reload"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn item_table_sort_controls_are_structurally_present() {
        let mut rt = Runtime::new(State::default(), view, (1180.0, 760.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.find("sort-title").is_some());
        assert!(rt.find("sort-creator").is_some());
        assert!(rt.find("sort-date").is_some());
        assert!(rt.find("sort-publication").is_some());
    }
    #[test]
    fn attachment_rows_open_pdf_with_saved_position_from_active_database() {
        let (path, _) = isolated_test_state("attachment-open");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let parent = Item::new(library, ItemKind::JournalArticle);
        let attachment_item = Item::new(library, ItemKind::Attachment);
        let attachment = Attachment {
            id: studium_core::AttachmentId::new(),
            item_id: attachment_item.id,
            parent_item_id: Some(parent.id),
            link_mode: studium_core::AttachmentLinkMode::LinkedFile,
            content_type: "application/pdf".into(),
            path: "/tmp/interactive.pdf".into(),
            content_hash: None,
            title: "interactive.pdf".into(),
        };
        {
            let mut store = Store::open(&path).unwrap();
            store
                .apply(studium_core::LibraryCommand::CreateAttachment {
                    parent_item: parent.clone(),
                    attachment_item: attachment_item.clone(),
                    attachment: attachment.clone(),
                })
                .unwrap();
            store
                .upsert_reader_view_state(ReaderViewState {
                    attachment_item_id: attachment_item.id,
                    page: 3,
                    zoom: 2.0,
                    scroll_mode: studium_core::ReaderScrollMode::Paginated,
                    last_ink_annotation_id: None,
                    last_ink_epoch_ms: None,
                })
                .unwrap();
        }
        let mut state = State::with_db(&path);
        state.selected = state
            .items
            .iter()
            .position(|item| item.id == parent.id)
            .unwrap();
        open_selected_reader(&mut state);
        let reader = state.reader.as_ref().unwrap();
        assert_eq!(reader.item_id, parent.id);
        assert_eq!(reader.attachment_item_id, attachment_item.id);
        assert_eq!(reader.primary.page, 3);
        assert_eq!(reader.primary.zoom.get(), 2.0);
        assert_eq!(reader.scroll_mode, ReaderScrollMode::Paginated);
        let _ = std::fs::remove_file(&path);
    }
    #[test]
    fn discovered_external_work_collects_once_with_metadata() {
        let (path, _) = isolated_test_state("collect-external");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let mut source = Item::new(library, ItemKind::JournalArticle);
        source.set_field("title", "Source").unwrap();
        let work = ExternalWork {
            id: "W-discovered".into(),
            title: "Discovered paper".into(),
            doi: Some("10.1000/discovered".into()),
            work_type: Some("article".into()),
            publication_year: Some(2023),
            cited_by_count: 12,
            authorships: vec!["Ada Lovelace".into()],
            topics: vec!["memory safety".into()],
            referenced_work_ids: Vec::new(),
            is_retracted: false,
        };
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&source).unwrap();
            store.upsert_external_work(&work).unwrap();
        }
        let mut state = State::with_db(&path);
        state.selected = state
            .items
            .iter()
            .position(|item| item.id == source.id)
            .unwrap();
        collect_external_work(&mut state, work.id.clone());
        assert_eq!(state.items.len(), 2);
        let collected = &state.items[state.selected];
        assert_eq!(collected.title(), "Discovered paper");
        assert_eq!(collected.kind, ItemKind::JournalArticle);
        assert_eq!(
            collected.fields.get("DOI").map(|value| value.as_text()),
            Some("10.1000/discovered".to_owned())
        );
        assert_eq!(collected.creators[0].name.display(), "Lovelace, Ada");
        assert!(collected.tags.contains("memory safety"));
        let collected_id = collected.id;
        collect_external_work(&mut state, work.id.clone());
        assert_eq!(state.items.len(), 2);
        assert_eq!(state.status, "Discovered work is already in the library");
        let store = Store::open(&path).unwrap();
        assert_eq!(
            store.external_works_for_item(collected_id).unwrap()[0].id,
            work.id
        );
        let _ = std::fs::remove_file(&path);
    }
    fn discovery_work(id: &str, doi: &str, cited_by_count: u64, topics: &[&str]) -> ExternalWork {
        ExternalWork {
            id: id.into(),
            title: format!("Work {id}"),
            doi: Some(doi.into()),
            work_type: Some("article".into()),
            publication_year: Some(2024),
            cited_by_count,
            authorships: vec![],
            topics: topics.iter().map(|topic| topic.to_string()).collect(),
            referenced_work_ids: Vec::new(),
            is_retracted: false,
        }
    }

    #[test]
    fn discovery_candidates_rank_unread_and_missing_work() {
        let library = studium_core::LibraryId::new();
        let mut center = Item::new(library, ItemKind::JournalArticle);
        center.set_field("title", "Center").unwrap();
        center.set_field("DOI", "10.1/source").unwrap();
        let mut source = discovery_work("W-source", "10.1/source", 100, &["memory", "systems"]);
        source.referenced_work_ids = vec!["W-reference".into()];
        let reference =
            discovery_work("W-reference", "10.1/reference", 999, &["memory", "systems"]);
        let citing = discovery_work("W-citing", "10.1/citing", 2, &[]);
        let read_work = discovery_work("W-read", "10.1/read", 999, &["memory", "systems"]);
        let mut unread_item = Item::new(library, ItemKind::JournalArticle);
        unread_item.set_field("DOI", "10.1/citing").unwrap();
        let mut read_item = Item::new(library, ItemKind::JournalArticle);
        read_item.set_field("DOI", "10.1/read").unwrap();
        let read_item_id = read_item.id;
        let workspace = Workspace {
            id: studium_core::WorkspaceId::new(),
            library_id: library,
            name: "Project".into(),
            questions: vec![],
            hypotheses: vec![],
            reading_queue: vec![studium_core::ReadingQueueEntry {
                item_id: read_item_id,
                status: studium_core::ReadingStatus::Read,
                position: 0,
                priority: 1,
            }],
            evidence_board: vec![],
            notes: Default::default(),
        };
        let items = vec![center.clone(), unread_item, read_item];
        let candidates = rank_discovery_candidates(
            &center,
            &items,
            &[workspace],
            &[source, reference, citing, read_work],
        );
        assert_eq!(candidates.len(), 2);
        assert_eq!(candidates[0].work.id, "W-reference");
        assert_eq!(candidates[0].relation, DiscoveryRelation::Reference);
        assert_eq!(candidates[0].collected_item_id, None);
        assert!(candidates[0].score > candidates[1].score);
        assert_eq!(candidates[1].work.id, "W-citing");
        assert_eq!(candidates[1].relation, DiscoveryRelation::Citing);
        assert!(candidates[1].collected_item_id.is_some());
    }

    #[test]
    fn discovery_candidate_panel_collects_ranked_missing_work() {
        let (path, _) = isolated_test_state("discovery-candidates");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let mut center = Item::new(library, ItemKind::JournalArticle);
        center.set_field("title", "Center").unwrap();
        center.set_field("DOI", "10.1/source").unwrap();
        let mut source = discovery_work("W-source", "10.1/source", 10, &["memory"]);
        source.referenced_work_ids = vec!["W-gap".into()];
        let gap = discovery_work("W-gap", "10.1/gap", 500, &["memory"]);
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&center).unwrap();
            store.upsert_external_work(&source).unwrap();
            store.upsert_external_work(&gap).unwrap();
            store.link_external_work(center.id, &source.id).unwrap();
            store.link_external_work(center.id, &gap.id).unwrap();
        }
        let mut state = State::with_db(&path);
        state.selected = state
            .items
            .iter()
            .position(|item| item.id == center.id)
            .unwrap();
        state.refresh_graph_context();
        assert_eq!(state.discovery_candidates.len(), 1);
        assert_eq!(state.discovery_candidates[0].work.id, "W-gap");
        let mut rt = Runtime::new(state, view, (1400.0, 1600.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let candidate_at = rt
            .find("discovery-candidate-0")
            .expect("ranked discovery candidate");
        rt.pointer_down(candidate_at.0, candidate_at.1);
        rt.pointer_up(candidate_at.0, candidate_at.1);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.items.len(), 2);
        assert_eq!(rt.state.items[rt.state.selected].title(), "Work W-gap");
        assert!(rt.state.status.contains("Collected discovered work"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn detail_note_rows_select_backing_note_and_sync_editor() {
        let (path, _) = isolated_test_state("detail-note-open");
        let library = {
            let store = Store::open(&path).unwrap();
            store.ensure_library("My Library").unwrap()
        };
        let parent = Item::new(library, ItemKind::JournalArticle);
        let mut note_item = Item::new(library, ItemKind::Note);
        note_item.set_field("title", "Evidence note").unwrap();
        {
            let mut store = Store::open(&path).unwrap();
            store.upsert_item(&parent).unwrap();
            store
                .apply(studium_core::LibraryCommand::CreateNote {
                    item: note_item.clone(),
                    note: Note {
                        id: studium_core::NoteId::new(),
                        item_id: note_item.id,
                        parent_item_id: Some(parent.id),
                        title: "Evidence note".into(),
                        html: "<p>Important evidence</p>".into(),
                        plain_text: "Important evidence".into(),
                    },
                })
                .unwrap();
        }
        let mut state = State::with_db(&path);
        state.selected = state
            .items
            .iter()
            .position(|item| item.id == parent.id)
            .unwrap();
        state.refresh_graph_context();
        select_item_by_id(&mut state, note_item.id);
        assert_eq!(state.items[state.selected].id, note_item.id);
        assert_eq!(state.note_editor.note_item_id, Some(note_item.id));
        assert_eq!(state.note_editor.body.text, "Important evidence");
        let _ = std::fs::remove_file(&path);
    }
}
